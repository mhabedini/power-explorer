//! Paints what egui lays out into plain memory, for a window that is shown without the graphics
//! card. Edges are smooth already, as egui softens them with see-through triangles.

use eframe::egui::epaint::{ClippedPrimitive, ImageData, Mesh, Primitive, Vertex, textures::TexturesDelta};
use eframe::egui::{Color32, ColorImage, Rect, TextureId};
use std::collections::HashMap;

/// Red, green, blue and how solid, with the colours already multiplied by it.
#[derive(Default)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// The place on the stage that its upper left corner shows, in pixels.
    pub origin: [i32; 2],
    /// As Windows wants it: blue in the lowest byte.
    pub pixels: Vec<u32>,
}

impl Canvas {
    /// Makes it empty and see-through.
    pub fn clear(&mut self, origin: [i32; 2], width: usize, height: usize) {
        (self.origin, self.width, self.height) = (origin, width, height);
        self.pixels.clear();
        self.pixels.resize(width * height, 0);
    }

    pub fn image(&self) -> ColorImage {
        let one = |v: &u32| Color32::from_rgba_premultiplied((v >> 16) as u8, (v >> 8) as u8, *v as u8, (v >> 24) as u8);
        ColorImage::new([self.width, self.height], self.pixels.iter().map(one).collect())
    }
}

/// The font and the pictures that egui made.
#[derive(Default)]
pub struct Textures(HashMap<TextureId, ColorImage>);

impl Textures {
    pub fn take(&mut self, changes: &TexturesDelta) {
        for (id, parts) in &changes.set {
            for part in parts {
                let ImageData::Color(image) = &part.image;
                match part.pos {
                    None => {
                        self.0.insert(*id, ColorImage::new(image.resolution(), image.pixels().to_vec()));
                    }
                    Some([x, y]) => {
                        let Some(whole) = self.0.get_mut(id) else { continue };
                        let ([w, h], across) = (image.resolution(), whole.width());
                        for row in 0..h {
                            let to = (y + row) * across + x;
                            whole.pixels_mut()[to..to + w].copy_from_slice(&image.pixels()[row * w..(row + 1) * w]);
                        }
                    }
                }
            }
        }
    }

    /// To be called after painting.
    pub fn forget(&mut self, changes: &TexturesDelta) {
        for id in &changes.free {
            self.0.remove(id);
        }
    }
}

pub fn paint(canvas: &mut Canvas, textures: &Textures, all: &[ClippedPrimitive], scale: f32) {
    for one in all {
        let Primitive::Mesh(mesh) = &one.primitive else { continue };
        let Some(texture) = textures.0.get(&mesh.texture_id) else { continue };
        let clip = Clip::new(canvas, one.clip_rect, scale);
        for corners in mesh.indices.chunks_exact(3) {
            triangle(canvas, texture, clip, corner(mesh, corners[0]), corner(mesh, corners[1]), corner(mesh, corners[2]), scale);
        }
    }
}

fn corner(mesh: &Mesh, at: u32) -> &Vertex {
    &mesh.vertices[at as usize]
}

/// Whole pixels, the ends not included.
#[derive(Clone, Copy)]
struct Clip {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Clip {
    fn new(canvas: &Canvas, rect: Rect, scale: f32) -> Self {
        let [x, y] = canvas.origin.map(i64::from);
        // A clip may be endless.
        let within = |v: f32, from: i64, most: usize| ((v * scale).round().clamp(-1e6, 1e6) as i64 - from).clamp(0, most as i64);
        Self {
            left: within(rect.left(), x, canvas.width),
            top: within(rect.top(), y, canvas.height),
            right: within(rect.right(), x, canvas.width),
            bottom: within(rect.bottom(), y, canvas.height),
        }
    }
}

/// Parts of a pixel that corners can lie on.
const FINE: i64 = 256;

/// One side of a triangle: which pixels of a row lie on its inner side. In whole numbers, so that two
/// triangles that share a side never paint a pixel twice, nor leave one out.
struct Side {
    a: i64,
    b: i64,
    c: i64,
}

impl Side {
    fn new(p: [i64; 2], q: [i64; 2]) -> Self {
        let (a, b) = (p[1] - q[1], q[0] - p[0]);
        // A pixel right on the line belongs to the triangle below or to the right of it.
        let own = a > 0 || a == 0 && b > 0;
        Self { a, b, c: -(a * p[0] + b * p[1]) - if own { 0 } else { 1 } }
    }

    /// Makes `from..to` smaller, for the row whose middle is at `y`.
    fn cut(&self, y: i64, from: &mut i64, to: &mut i64) {
        // The middle of pixel x lies at x * FINE + FINE / 2.
        let rest = self.b * y + self.c + self.a * (FINE / 2);
        let step = self.a * FINE;
        if step > 0 {
            *from = (*from).max((-rest).div_euclid(step) + ((-rest).rem_euclid(step) != 0) as i64);
        } else if step < 0 {
            *to = (*to).min(rest.div_euclid(-step) + 1);
        } else if rest < 0 {
            *to = *from;
        }
    }
}

fn triangle(canvas: &mut Canvas, texture: &ColorImage, clip: Clip, a: &Vertex, b: &Vertex, c: &Vertex, scale: f32) {
    if a.color == Color32::TRANSPARENT && b.color == a.color && c.color == a.color {
        return;
    }
    let [left, top] = canvas.origin.map(|v| v as i64 * FINE);
    let place = |v: &Vertex| [(v.pos.x * scale * FINE as f32).round() as i64 - left, (v.pos.y * scale * FINE as f32).round() as i64 - top];
    let (pa, mut pb, mut pc) = (place(a), place(b), place(c));
    let mut area = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pc[0] - pa[0]) * (pb[1] - pa[1]);
    if area == 0 {
        return;
    }
    let (mut b, mut c) = (b, c);
    if area < 0 {
        std::mem::swap(&mut b, &mut c);
        std::mem::swap(&mut pb, &mut pc);
        area = -area;
    }
    let sides = [Side::new(pa, pb), Side::new(pb, pc), Side::new(pc, pa)];
    let top = pa[1].min(pb[1]).min(pc[1]).div_euclid(FINE).max(clip.top);
    let bottom = (pa[1].max(pb[1]).max(pc[1]).div_euclid(FINE) + 1).min(clip.bottom);

    let plain = a.uv == b.uv && b.uv == c.uv;
    let same = a.color == b.color && b.color == c.color;
    let flat = (plain && same).then(|| times(a.color, look_up(texture, a.uv.x, a.uv.y)));
    // How far a pixel is towards b and c, and how that changes along a row.
    let area = area as f32;
    let share = |p: [i64; 2], q: [i64; 2], x: f32, y: f32| {
        ((q[0] - p[0]) as f32 * (y - p[1] as f32) - (q[1] - p[1]) as f32 * (x - p[0] as f32)) / area
    };
    let to_b = -((pa[1] - pc[1]) as f32) * FINE as f32 / area;
    let to_c = -((pb[1] - pa[1]) as f32) * FINE as f32 / area;
    let fixed = plain.then(|| look_up(texture, a.uv.x, a.uv.y));
    for y in top..bottom {
        let middle = y * FINE + FINE / 2;
        let (mut from, mut to) = (clip.left, clip.right);
        for side in &sides {
            side.cut(middle, &mut from, &mut to);
        }
        if from >= to {
            continue;
        }
        let start = y as usize * canvas.width;
        let row = &mut canvas.pixels[start + from as usize..start + to as usize];
        if let Some(color) = flat {
            fill(row, color);
            continue;
        }
        let x = (from * FINE + FINE / 2) as f32;
        let mut wb = share(pc, pa, x, middle as f32);
        let mut wc = share(pa, pb, x, middle as f32);
        if same && !plain {
            let place = |wb: f32, wc: f32| {
                [a.uv.x + (b.uv.x - a.uv.x) * wb + (c.uv.x - a.uv.x) * wc, a.uv.y + (b.uv.y - a.uv.y) * wb + (c.uv.y - a.uv.y) * wc]
            };
            let ([u, v], [u2, v2]) = (place(wb, wc), place(wb + to_b * 1000.0, wc + to_c * 1000.0));
            picture_row(row, texture, a.color, [u, v], [(u2 - u) / 1000.0, (v2 - v) / 1000.0]);
            continue;
        }
        let mix = |a: u8, b: u8, c: u8, wb: f32, wc: f32| {
            (a as f32 + (b as f32 - a as f32) * wb + (c as f32 - a as f32) * wc + 0.5).clamp(0.0, 255.0) as u8
        };
        for pixel in row {
            let color = if same {
                a.color
            } else {
                Color32::from_rgba_premultiplied(
                    mix(a.color.r(), b.color.r(), c.color.r(), wb, wc),
                    mix(a.color.g(), b.color.g(), c.color.g(), wb, wc),
                    mix(a.color.b(), b.color.b(), c.color.b(), wb, wc),
                    mix(a.color.a(), b.color.a(), c.color.a(), wb, wc),
                )
            };
            let ink = fixed.unwrap_or_else(|| {
                let u = a.uv.x + (b.uv.x - a.uv.x) * wb + (c.uv.x - a.uv.x) * wc;
                let v = a.uv.y + (b.uv.y - a.uv.y) * wb + (c.uv.y - a.uv.y) * wc;
                look_up(texture, u, v)
            });
            *pixel = over(*pixel, times(color, ink));
            wb += to_b;
            wc += to_c;
        }
    }
}

/// A row of a picture in one tint, from a place in it on, with a step for each pixel.
fn picture_row(row: &mut [u32], image: &ColorImage, tint: Color32, [u, v]: [f32; 2], [du, dv]: [f32; 2]) {
    let [w, h] = image.resolution();
    // In parts of 65536 of a pixel of the picture, on its nearest 256th.
    let fine = |at: f32, side: usize| ((at * side as f32 - 0.5) * 256.0).round() as i64 * 256;
    let (mut x, mut y) = (fine(u, w), fine(v, h));
    let (dx, dy) = ((du * w as f32 * 65_536.0).round() as i64, (dv * h as f32 * 65_536.0).round() as i64);
    let (pixels, ends) = (image.pixels(), [(w as i64 - 1) << 16, (h as i64 - 1) << 16]);
    // Pixel on pixel: nothing lies between two of them.
    if (dx.abs() - 65_536).abs() < 16 && dy.abs() < 16 && x & 0xFFFF == 0 && y & 0xFFFF == 0 {
        let line = (y.clamp(0, ends[1]) >> 16) as usize * w;
        let (mut at, step) = (x >> 16, dx.signum());
        for pixel in row {
            let color = pixels[line + at.clamp(0, w as i64 - 1) as usize];
            if color != Color32::TRANSPARENT {
                *pixel = over(*pixel, times(tint, color));
            }
            at += step;
        }
        return;
    }
    for pixel in row {
        let (cx, cy) = (x.clamp(0, ends[0]), y.clamp(0, ends[1]));
        *pixel = over(*pixel, times(tint, between(image, cx as usize >> 8, cy as usize >> 8)));
        x += dx;
        y += dy;
    }
}

fn fill(row: &mut [u32], color: Color32) {
    match color.a() {
        255 => row.fill(packed(color)),
        0 if color == Color32::TRANSPARENT => {}
        _ => row.iter_mut().for_each(|p| *p = over(*p, color)),
    }
}

fn packed(c: Color32) -> u32 {
    u32::from_le_bytes([c.b(), c.g(), c.r(), c.a()])
}

/// Two shares of 255 multiplied, rounded as a division would.
fn part(a: u32, b: u32) -> u32 {
    let v = a * b + 128;
    (v + (v >> 8)) >> 8
}

fn times(a: Color32, b: Color32) -> Color32 {
    if b == Color32::WHITE {
        return a;
    }
    let one = |a: u8, b: u8| part(a as u32, b as u32) as u8;
    Color32::from_rgba_premultiplied(one(a.r(), b.r()), one(a.g(), b.g()), one(a.b(), b.b()), one(a.a(), b.a()))
}

fn over(below: u32, color: Color32) -> u32 {
    match color.a() {
        255 => return packed(color),
        0 if color == Color32::TRANSPARENT => return below,
        _ => {}
    }
    let rest = 255 - color.a() as u32;
    let one = |shift: u32, c: u8| (part((below >> shift) & 255, rest) + c as u32).min(255) << shift;
    one(0, color.b()) | one(8, color.g()) | one(16, color.r()) | one(24, color.a())
}

/// The colour of a picture at a place from 0 to 1, between its four nearest pixels.
fn look_up(image: &ColorImage, u: f32, v: f32) -> Color32 {
    let [w, h] = image.resolution();
    let fine = |at: f32, side: usize| ((at * side as f32 - 0.5) * 256.0 + 0.5).max(0.0) as usize;
    between(image, fine(u, w), fine(v, h))
}

/// The same, with the place in parts of 256 of its pixels.
fn between(image: &ColorImage, x: usize, y: usize) -> Color32 {
    let [w, h] = image.resolution();
    let (left, top) = ((x >> 8).min(w - 1), (y >> 8).min(h - 1));
    let (right, bottom) = ((left + 1).min(w - 1), (top + 1).min(h - 1));
    let (fx, fy) = ((x & 255) as u32, (y & 255) as u32);
    let at = |x: usize, y: usize| image.pixels()[y * w + x];
    let a = at(left, top);
    if fx == 0 && fy == 0 {
        return a;
    }
    let (b, c, d) = (at(right, top), at(left, bottom), at(right, bottom));
    if a == b && c == d && a == c {
        return a;
    }
    let one = |a: u8, b: u8, c: u8, d: u8| {
        let up = a as u32 * (256 - fx) + b as u32 * fx;
        let down = c as u32 * (256 - fx) + d as u32 * fx;
        ((up * (256 - fy) + down * fy + 32_768) >> 16) as u8
    };
    Color32::from_rgba_premultiplied(
        one(a.r(), b.r(), c.r(), d.r()),
        one(a.g(), b.g(), c.g(), d.g()),
        one(a.b(), b.b(), c.b(), d.b()),
        one(a.a(), b.a(), c.a(), d.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, pos2};

    fn white() -> ColorImage {
        ColorImage::filled([1, 1], Color32::WHITE)
    }

    fn at(x: f32, y: f32, color: Color32) -> Vertex {
        Vertex { pos: pos2(x, y), uv: Pos2::ZERO, color }
    }

    fn draw(corners: &[[Vertex; 3]], side: usize) -> Canvas {
        let mut canvas = Canvas::default();
        canvas.clear([0, 0], side, side);
        let clip = Clip { left: 0, top: 0, right: side as i64, bottom: side as i64 };
        for [a, b, c] in corners {
            triangle(&mut canvas, &white(), clip, a, b, c, 1.0);
        }
        canvas
    }

    /// Triangles round one point, half see-through: every pixel must be painted just once.
    #[test]
    fn neighbours_neither_overlap_nor_leave_gaps() {
        let half = Color32::from_rgba_premultiplied(100, 0, 0, 128);
        let middle = pos2(20.3, 19.7);
        let ring: Vec<Pos2> = (0..13)
            .map(|i| {
                let (s, c) = (i as f32 / 13.0 * std::f32::consts::TAU).sin_cos();
                pos2(20.0 + 60.0 * c, 20.0 + 60.0 * s)
            })
            .collect();
        let all: Vec<[Vertex; 3]> = (0..13)
            .map(|i| {
                let (p, q) = (ring[i], ring[(i + 1) % 13]);
                // Every second one the other way round.
                let (p, q) = if i % 2 == 0 { (p, q) } else { (q, p) };
                [at(middle.x, middle.y, half), at(p.x, p.y, half), at(q.x, q.y, half)]
            })
            .collect();
        let canvas = draw(&all, 40);
        assert!(canvas.pixels.iter().all(|p| *p == packed(half)), "{:08x?}", canvas.pixels.iter().find(|p| **p != packed(half)));
    }

    #[test]
    fn colours_run_from_corner_to_corner() {
        let canvas = draw(
            &[
                [at(0.0, 0.0, Color32::BLACK), at(64.0, 0.0, Color32::WHITE), at(0.0, 64.0, Color32::BLACK)],
                [at(64.0, 0.0, Color32::WHITE), at(64.0, 64.0, Color32::WHITE), at(0.0, 64.0, Color32::BLACK)],
            ],
            64,
        );
        for y in [0, 20, 63] {
            let row: Vec<u32> = (0..64).map(|x| canvas.pixels[y * 64 + x] & 255).collect();
            assert!(row.windows(2).all(|w| w[0] <= w[1]) && row[0] < 6 && row[63] > 249, "{row:?}");
        }
    }

    #[test]
    fn colours_lie_over_each_other() {
        let red = packed(Color32::RED);
        assert_eq!(over(red, Color32::TRANSPARENT), red);
        assert_eq!(over(red, Color32::GREEN), packed(Color32::GREEN));
        assert_eq!(over(0, Color32::from_rgba_premultiplied(10, 20, 30, 40)), 0x280a141e);
        assert_eq!(over(red, Color32::from_black_alpha(128)) >> 24, 255);
    }

    #[test]
    fn pictures_are_read_between_their_pixels() {
        let image = ColorImage::new([2, 1], vec![Color32::BLACK, Color32::WHITE]);
        assert_eq!(look_up(&image, 0.25, 0.5), Color32::BLACK);
        assert_eq!(look_up(&image, 0.75, 0.5), Color32::WHITE);
        assert!((120..136).contains(&look_up(&image, 0.5, 0.5).r()));
        assert_eq!(look_up(&image, 9.0, 9.0), Color32::WHITE);
    }

    /// A row of a picture, in its own size and in others, is the same as each of its places alone.
    #[test]
    fn rows_of_pictures_are_right() {
        let image = ColorImage::new([40, 3], (0..120).map(|i| Color32::from_rgb((i * 2) as u8, (255 - i) as u8, (i * 7 % 256) as u8)).collect());
        for (step, start) in [(1.0 / 40.0, 0.5 / 40.0), (-1.0 / 40.0, 39.5 / 40.0), (0.4 / 40.0, 0.0), (2.3 / 40.0, 0.1)] {
            let mut row = vec![0; 40];
            picture_row(&mut row, &image, Color32::WHITE, [start, 0.5], [step, 0.0]);
            for (i, got) in row.iter().enumerate() {
                let want = look_up(&image, start + step * i as f32, 0.5);
                let far = |shift: u32, c: u8| (((got >> shift) & 255) as i32 - c as i32).abs();
                assert!(far(16, want.r()) < 4 && far(8, want.g()) < 4 && far(0, want.b()) < 8, "{i} at {step}: {got:08x}, {want:?}");
            }
        }
    }
}
