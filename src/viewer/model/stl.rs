//! STL: nothing but triangles, as they are printed in plastic. Most are numbers, and some are text.

use super::{Builder, Known, Made, Paint, Same, WHITE, number, word};
use crate::viewer::{Result, Trouble};

const HEAD: usize = 84;
const EACH: usize = 50;

fn count(head: &[u8]) -> Option<u64> {
    Some(u32::from_le_bytes(head.get(80..HEAD)?.try_into().ok()?).into())
}

/// Some programs begin those with numbers like a text, so that the length is what counts.
pub fn is_packed(head: &[u8], long: u64) -> bool {
    let whole = |n: u64| HEAD as u64 + n * EACH as u64;
    match count(head) {
        Some(n) if whole(n) == long => true,
        // The end may be missing, or something may stand behind it.
        Some(n) => n > 0 && !is_words(head) && (whole(n) < long && long < whole(n) + 4096 || whole(n) > long && long > whole(n / 2)),
        None => false,
    }
}

fn is_words(head: &[u8]) -> bool {
    let start = head.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    head[start..].len() >= 5 && head[start..][..5].eq_ignore_ascii_case(b"solid")
}

pub fn is_one(head: &[u8], long: u64) -> bool {
    is_packed(head, long) || is_words(head) && !head.contains(&0)
}

pub fn read(bytes: &[u8]) -> Result<Made> {
    let mut builder = Builder::default();
    let paint = builder.paint(Paint::default());
    let mut same = Same::default();
    let mut put = |builder: &mut Builder, three: [[f64; 3]; 3], color: [u8; 4]| -> Result<()> {
        let mut all = [0; 3];
        for (n, at) in three.into_iter().enumerate() {
            let [x, y, z] = at.map(|n| (n as f32 + 0.0).to_bits());
            let key = [x, y, z, u32::from_le_bytes(color)];
            all[n] = match same.get(&key) {
                Some(n) => *n,
                None => {
                    let new = builder.corner(at, None, color, [0.0; 2])?;
                    same.insert(key, new);
                    new
                }
            };
        }
        builder.triangle(paint, all, 0)
    };
    if is_packed(&bytes[..bytes.len().min(HEAD)], bytes.len() as u64) {
        let count = count(bytes).unwrap_or(0) as usize;
        let all = || bytes[HEAD..].chunks_exact(EACH).take(count);
        // Two programs found room for colours, and each has its own way.
        let whole = memchr::memmem::find(&bytes[..80], b"COLOR=").and_then(|at| bytes[..80].get(at + 6..at + 10)).map(|c| [c[0], c[1], c[2], 255]);
        let own = whole.is_none() && all().all(|t| t[49] & 0x80 != 0);
        for one in all() {
            let number = |n: usize| f64::from(f32::from_le_bytes([one[n], one[n + 1], one[n + 2], one[n + 3]]));
            let three = [12, 24, 36].map(|at| [number(at), number(at + 4), number(at + 8)]);
            let bits = u16::from_le_bytes([one[48], one[49]]);
            let five = |n: u32| (u32::from(bits >> n & 31) * 255 / 31) as u8;
            let color = match whole {
                Some(_) if bits & 0x8000 == 0 => [five(0), five(5), five(10), 255],
                Some(whole) => whole,
                None if own => [five(10), five(5), five(0), 255],
                None => WHITE,
            };
            put(&mut builder, three, color)?;
        }
    } else {
        let (mut three, mut had) = ([[0.0; 3]; 3], 0);
        for mut line in bytes.split(|b| matches!(b, b'\n' | b'\r')) {
            // All of it may also stand in one line.
            while let Some(one) = word(&mut line) {
                if one.eq_ignore_ascii_case(b"facet") {
                    had = 0;
                }
                if !one.eq_ignore_ascii_case(b"vertex") {
                    continue;
                }
                let mut at = [0.0; 3];
                for n in &mut at {
                    *n = word(&mut line).and_then(number).ok_or(Trouble::Damaged)?;
                }
                three[had] = at;
                had += 1;
                if had == 3 {
                    put(&mut builder, three, WHITE)?;
                    had = 0;
                }
            }
        }
    }
    builder.finish(Known { format: "STL".into(), stands: true, ..Default::default() })
}
