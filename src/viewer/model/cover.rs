//! A model as one small picture, for lists. It is drawn without the graphics card, by the process that reads the file.

use super::{Files, Format, Made, Solid, build, cross, dot, minus};
use crate::viewer::{Result, Trouble};

/// Larger ones would hold up the pictures of all others.
const MOST: usize = 96 << 20;
const SIDE: usize = 384;
/// So many points for each one that is seen, both ways.
const FINE: usize = 2;

/// Seen from a corner, a little from above: which way is right, up, and towards the one who looks.
fn seen_from(stands: bool) -> [[f32; 3]; 3] {
    let (turn, down) = (0.6f32, 0.45f32);
    let (ts, tc, ds, dc) = (turn.sin(), turn.cos(), down.sin(), down.cos());
    let all = [[tc, 0.0, -ts], [-ts * ds, dc, -tc * ds], [ts * dc, ds, tc * dc]];
    if stands { all.map(|[x, y, z]| [x, -z, y]) } else { all }
}

fn light(n: [f32; 3]) -> f32 {
    let n = if n[2] < 0.0 { n.map(|n| -n) } else { n };
    0.28 + 0.62 * dot(n, [-0.38, 0.58, 0.72]).max(0.0) + 0.22 * dot(n, [0.75, -0.1, 0.65]).max(0.0)
}

/// Red, green, blue and alpha, and how many points each side has.
pub fn draw(made: &Made, side: usize) -> Vec<u8> {
    let wide = side * FINE;
    let view = seen_from(made.known.stands);
    let at: Vec<[f32; 3]> = made.corners.iter().map(|c| view.map(|v| dot(v, c.at))).collect();
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    let is_cloud = made.triangles.is_empty() && made.lines.is_empty();
    let used: Box<dyn Iterator<Item = usize>> = if is_cloud { Box::new(0..at.len()) } else { Box::new(made.triangles.iter().chain(&made.lines).map(|n| *n as usize)) };
    for p in used.map(|n| at[n]) {
        (0..2).for_each(|n| (low[n], high[n]) = (low[n].min(p[n]), high[n].max(p[n])));
    }
    let scale = wide as f32 * 0.9 / (high[0] - low[0]).max(high[1] - low[1]).max(1e-20);
    let middle = [0, 1].map(|n| low[n] / 2.0 + high[n] / 2.0);
    let on = |p: [f32; 3]| [(p[0] - middle[0]) * scale + wide as f32 / 2.0, wide as f32 / 2.0 - (p[1] - middle[1]) * scale, p[2] * scale];
    let mut deep = vec![f32::MIN; wide * wide];
    let mut out = vec![[0.0f32; 4]; wide * wide];
    let lin = |c: f32| c.powf(2.2);
    let mut put = |x: usize, y: usize, z: f32, color: [f32; 4], solid: Solid| {
        let n = y * wide + x;
        if z <= deep[n] || matches!(solid, Solid::Cut(least) if color[3] < least) {
            return;
        }
        if solid == Solid::Clear {
            let a = color[3];
            let under = out[n];
            out[n] = [0, 1, 2, 3].map(|i| if i < 3 { color[i] * a + under[i] * (1.0 - a) } else { a + under[3] * (1.0 - a) });
        } else {
            deep[n] = z;
            out[n] = [color[0], color[1], color[2], 1.0];
        }
    };
    for part in &made.parts {
        let paint = part.paint;
        let picture = paint.picture.and_then(|n| made.pictures.get(n as usize));
        for three in made.triangles[part.first as usize..][..part.count as usize].chunks_exact(3) {
            let c = [three[0], three[1], three[2]].map(|n| made.corners[n as usize]);
            let v = [three[0], three[1], three[2]].map(|n| at[n as usize]);
            let [p, q, r] = v.map(on);
            let whole = (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
            if whole == 0.0 || !whole.is_finite() {
                continue;
            }
            let flat = cross(minus(v[1], v[0]), minus(v[2], v[0]));
            let long = dot(flat, flat).sqrt().max(1e-30);
            let flat = flat.map(|n| n / long);
            let round = c.iter().all(|c| c.face[3] != 0);
            let bound = |n: usize| {
                let (a, b) = (p[n].min(q[n]).min(r[n]), p[n].max(q[n]).max(r[n]));
                (a.floor().max(0.0) as usize, (b.ceil().max(0.0) as usize).min(wide))
            };
            let ((left, right), (top, bottom)) = (bound(0), bound(1));
            for y in top..bottom {
                for x in left..right {
                    let (h, k) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b = ((h - p[0]) * (r[1] - p[1]) - (k - p[1]) * (r[0] - p[0])) / whole;
                    let g = ((q[0] - p[0]) * (k - p[1]) - (q[1] - p[1]) * (h - p[0])) / whole;
                    let a = 1.0 - b - g;
                    if a < 0.0 || b < 0.0 || g < 0.0 {
                        continue;
                    }
                    let mix = |of: [f32; 3]| of[0] * a + of[1] * b + of[2] * g;
                    let normal = if round {
                        let n = [0, 1, 2].map(|i| mix(c.map(|c| f32::from(c.face[i]))));
                        let n = view.map(|v| dot(v, n));
                        let long = dot(n, n).sqrt().max(1e-6);
                        n.map(|n| n / long)
                    } else {
                        flat
                    };
                    let mut color: [f32; 4] = [0, 1, 2, 3].map(|i| mix(c.map(|c| f32::from(c.color[i]) / 255.0)) * paint.color[i]);
                    if let Some(([w, h], pixels)) = picture {
                        let uv = [0, 1].map(|i| mix(c.map(|c| c.uv[i])).rem_euclid(1.0));
                        let (x, y) = (((uv[0] * *w as f32) as usize).min(*w as usize - 1), ((uv[1] * *h as f32) as usize).min(*h as usize - 1));
                        let from = &pixels[(y * *w as usize + x) * 4..][..4];
                        (0..4).for_each(|i| color[i] *= f32::from(from[i]) / 255.0);
                    }
                    let shine = light(normal);
                    (0..3).for_each(|i| color[i] = (lin(color[i]) * shine).min(1.0).powf(1.0 / 2.2));
                    put(x, y, mix([p[2], q[2], r[2]]), color, paint.solid);
                }
            }
        }
    }
    let mut spot = |p: [f32; 3], color: [u8; 4]| {
        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (x, y) = (p[0] + dx, p[1] + dy);
            if x >= 0.0 && y >= 0.0 && x < wide as f32 && y < wide as f32 {
                let c = color.map(|c| f32::from(c) / 255.0);
                put(x as usize, y as usize, p[2] + 1.0, [c[0], c[1], c[2], 1.0], Solid::Full);
            }
        }
    };
    if is_cloud {
        at.iter().zip(&made.corners).for_each(|(p, c)| spot(on(*p), if c.color == super::WHITE { [120, 130, 150, 255] } else { c.color }));
    }
    for two in made.lines.chunks_exact(2).take(200_000) {
        let [p, q] = [two[0], two[1]].map(|n| on(at[n as usize]));
        let steps = (q[0] - p[0]).abs().max((q[1] - p[1]).abs()).clamp(1.0, 4000.0) as usize;
        (0..=steps).for_each(|n| {
            let t = n as f32 / steps as f32;
            spot([0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * t), [120, 130, 150, 255]);
        });
    }
    // Several points become one, so that the sides are smooth.
    let mut small = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0.0; 4];
            for n in 0..FINE * FINE {
                let one = out[(y * FINE + n / FINE) * wide + x * FINE + n % FINE];
                (0..3).for_each(|i| sum[i] += one[i] * one[3]);
                sum[3] += one[3];
            }
            let a = sum[3] / (FINE * FINE) as f32;
            small.extend([0, 1, 2].map(|i| (if sum[3] > 0.0 { sum[i] / sum[3] } else { 0.0 } * 255.0).round() as u8));
            small.push((a * 255.0).round() as u8);
        }
    }
    small
}

/// As the bytes of a PNG. Files beside it are not known here.
pub fn cover(bytes: Vec<u8>, name: &str) -> Result<Vec<u8>> {
    if bytes.len() > MOST {
        return Err(Trouble::TooLarge);
    }
    let head = &bytes[..bytes.len().min(4096)];
    let format = Format::of(head, bytes.len() as u64, name).ok_or(Trouble::Unknown)?;
    let made = build(format, bytes, &Files::default())?;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, SIDE as u32, SIDE as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().and_then(|mut w| w.write_image_data(&draw(&made, SIDE))).map_err(|_| Trouble::Crashed)?;
    Ok(out)
}
