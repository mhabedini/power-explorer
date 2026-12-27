//! OBJ: a text with the corners and the faces, and a second one beside it with the colours and pictures.

use super::{Builder, Files, Known, Made, Paint, Same, Solid, WHITE, byte, number, numbers, said, word};
use crate::viewer::Result;
use std::borrow::Cow;
use std::collections::HashMap;

/// The names of the second files. They may have blanks in them.
fn lists(bytes: &[u8]) -> Vec<String> {
    let mut all = Vec::new();
    for at in memchr::memmem::find_iter(bytes, b"mtllib") {
        if at > 0 && !matches!(bytes[at - 1], b'\n' | b'\r' | b' ' | b'\t') {
            continue;
        }
        let rest = &bytes[at + 6..];
        let line = said(&rest[..rest.iter().position(|b| matches!(b, b'\n' | b'\r')).unwrap_or(rest.len())]);
        if !line.is_empty() && !all.contains(&line) && all.len() < 50 {
            all.push(line);
        }
    }
    all
}

struct Look {
    paint: Paint,
    picture: Option<String>,
}

/// `own` is the name of the list, as its pictures are named from the folder that it is in.
fn looks(text: &[u8], own: &str) -> HashMap<String, Look> {
    let own = own.replace('\\', "/");
    let folder = own.rfind('/').map_or("", |n| &own[..=n]);
    let mut all = HashMap::new();
    let mut now: Option<(String, Look)> = None;
    for mut line in text.split(|b| matches!(b, b'\n' | b'\r')) {
        let Some(first) = word(&mut line).map(<[u8]>::to_ascii_lowercase) else { continue };
        if first == b"newmtl" {
            all.extend(now.take());
            now = Some((said(line), Look { paint: Paint { color: [0.8, 0.8, 0.8, 1.0], ..Default::default() }, picture: None }));
            continue;
        }
        let Some((_, look)) = &mut now else { continue };
        match &first[..] {
            b"kd" => if let Some(color) = numbers::<3>(&mut line) {
                (0..3).for_each(|n| look.paint.color[n] = color[n].clamp(0.0, 1.0) as f32);
            },
            b"d" | b"tr" => if let Some(n) = numbers::<1>(&mut line) {
                let n = if first == b"d" { n[0] } else { 1.0 - n[0] };
                // Some write that all is clear, and do not mean it.
                if n > 0.0 && n < 1.0 {
                    (look.paint.color[3], look.paint.solid) = (n as f32, Solid::Clear);
                }
            },
            b"map_kd" => {
                // Before the name there may be words that begin with a line, each with some numbers.
                let mut rest = line;
                while let Some(one) = word(&mut line) {
                    if one.starts_with(b"-") && one.len() > 1 {
                        let mut next = line;
                        while word(&mut next).is_some_and(|w| number(w).is_some() || w == b"on" || w == b"off") {
                            line = next;
                        }
                        rest = line;
                    } else {
                        break;
                    }
                }
                let name = said(rest).replace("\\\\", "/").replace('\\', "/");
                look.picture = (!name.is_empty()).then(|| if name.starts_with('/') || name.contains(':') { name } else { format!("{folder}{name}") });
            }
            _ => {}
        }
    }
    all.extend(now);
    all
}

pub fn needs(bytes: &[u8], files: &Files) -> Vec<String> {
    let mut all = lists(bytes);
    let pictures: Vec<String> = all.iter().filter_map(|l| Some((l, files.get(l)?))).flat_map(|(l, text)| looks(text, l).into_values().filter_map(|l| l.picture)).collect();
    all.extend(pictures);
    all
}

pub fn read(bytes: &[u8], files: &Files) -> Result<Made> {
    let mut builder = Builder::default();
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut looks: HashMap<String, Look> = lists(bytes).iter().filter_map(|l| Some((l, files.get(l)?))).flat_map(|(l, t)| self::looks(t, l)).collect();
    let count = looks.values().filter(|l| l.picture.is_some()).count();
    let mut pictures: HashMap<String, Option<u32>> = HashMap::new();
    let plain = builder.paint(Paint::default());
    let mut paint = plain;

    let (mut at, mut colors, mut uvs, mut faces): (Vec<[f64; 3]>, Vec<[u8; 4]>, Vec<[f32; 2]>, Vec<[f32; 3]>) = Default::default();
    let mut same = Same::default();
    let mut all: Vec<u32> = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let end = memchr::memchr2(b'\n', b'\r', rest).unwrap_or(rest.len());
        let mut line: Cow<[u8]> = Cow::Borrowed(&rest[..end]);
        rest = &rest[(end + 1).min(rest.len())..];
        // A long line goes on in the next one.
        while line.last() == Some(&b'\\') {
            rest = rest.strip_prefix(b"\n").unwrap_or(rest);
            let end = memchr::memchr2(b'\n', b'\r', rest).unwrap_or(rest.len());
            let whole = line.to_mut();
            whole.pop();
            whole.push(b' ');
            whole.extend(&rest[..end]);
            rest = &rest[(end + 1).min(rest.len())..];
        }
        let mut line = &line[..];
        match word(&mut line) {
            Some(b"v") => {
                at.push(numbers(&mut line).unwrap_or([f64::NAN; 3]));
                // Not part of the format, but many write colours here.
                let color = numbers::<3>(&mut line).map(|c| [byte(c[0]), byte(c[1]), byte(c[2]), 255]);
                if color.is_some() || !colors.is_empty() {
                    colors.resize(at.len() - 1, WHITE);
                    colors.push(color.unwrap_or(WHITE));
                }
            }
            Some(b"vt") => {
                let u = word(&mut line).and_then(number).unwrap_or(0.0);
                uvs.push([u as f32, 1.0 - word(&mut line).and_then(number).unwrap_or(0.0) as f32]);
            }
            Some(b"vn") => faces.push(numbers(&mut line).unwrap_or_default().map(|n: f64| n as f32)),
            Some(kind @ (b"f" | b"fo" | b"l")) => {
                all.clear();
                while let Some(one) = word(&mut line) {
                    let mut key = [0u32; 4];
                    for (n, (part, count)) in one.split(|b| *b == b'/').zip([at.len(), uvs.len(), faces.len()]).enumerate() {
                        // They count from 1, and from the last one when they are less than nothing.
                        let which: Option<i64> = std::str::from_utf8(part).ok().and_then(|p| p.parse().ok());
                        key[n] = match which {
                            Some(n) if n > 0 && n as u64 <= count as u64 => n as u32,
                            Some(n) if n < 0 && n.unsigned_abs() <= count as u64 => (count as i64 + n + 1) as u32,
                            _ => 0,
                        };
                    }
                    let [v, t, n, _] = key.map(|n| (n as usize).checked_sub(1));
                    let Some(v) = v else { continue };
                    all.push(match same.get(&key) {
                        Some(n) => *n,
                        None => {
                            let new = builder.corner(at[v], n.map(|n| faces[n]), colors.get(v).copied().unwrap_or(WHITE), t.map(|t| uvs[t]).unwrap_or_default())?;
                            same.insert(key, new);
                            new
                        }
                    });
                }
                if kind == b"l" {
                    all.windows(2).for_each(|w| builder.line(w[0], w[1]));
                } else {
                    builder.face(paint, &all)?;
                }
            }
            Some(b"usemtl") => {
                let name = said(line);
                paint = match known.get(&name) {
                    Some(n) => *n,
                    None => {
                        let new = match looks.remove(&name) {
                            Some(look) => {
                                let mut own = look.paint;
                                if let Some(name) = look.picture {
                                    own.picture = *pictures.entry(name.clone()).or_insert_with(|| files.get(&name).cloned().and_then(|b| builder.picture(b, &name, count)));
                                    // Then the colour is mostly left at black, or says the same twice.
                                    if own.picture.is_some() && own.color[..3].iter().all(|c| *c == 0.0) {
                                        own.color[..3].fill(1.0);
                                    }
                                }
                                builder.paint(own)
                            }
                            None => plain,
                        };
                        known.insert(name, new);
                        new
                    }
                };
            }
            _ => {}
        }
    }
    // Only points, as some scanners write them.
    if builder.corners.is_empty() {
        for (n, at) in at.iter().enumerate() {
            builder.corner(*at, None, colors.get(n).copied().unwrap_or(WHITE), [0.0; 2])?;
        }
    }
    builder.finish(Known { format: "OBJ".into(), ..Default::default() })
}
