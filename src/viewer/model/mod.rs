//! Models in three dimensions: STL, OBJ, PLY, glTF and 3MF. All of them become the same here: corners, triangles between
//! them, and what these are painted with. The window draws that, see `pages::viewer::shape`.

pub mod cover;
mod gltf;
mod obj;
mod pack;
mod ply;
mod stl;

use super::{Result, Trouble, kind, picture};
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

/// The buffers of a graphics card hold no more.
const MOST_CORNERS: usize = 9_000_000;
const MOST_TRIANGLES: usize = 15_000_000;
/// With more, the lines between them would be all that is seen.
const MOST_EDGED: usize = 3_000_000;
/// The pictures on it, all together.
const MOST_POINTS: usize = 100 << 20;
/// Other files that belong to it.
const MOST_FILES: usize = 300;
/// What comes with the answer, all together.
pub const MOST_RAW: u64 = 1 << 30;

/// Where two or more triangles meet.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Corner {
    pub at: [f32; 3],
    /// The way that the surface looks there. Without the last number it is flat between the corners.
    pub face: [i8; 4],
    pub color: [u8; 4],
    pub uv: [f32; 2],
}

/// What shines through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Solid {
    #[default]
    Full,
    /// All that is less than this is a hole.
    Cut(f32),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub color: [f32; 4],
    pub picture: Option<u32>,
    pub solid: Solid,
}

impl Default for Paint {
    fn default() -> Self {
        Self { color: [1.0; 4], picture: None, solid: Solid::Full }
    }
}

/// Triangles that are painted in the same way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub paint: Paint,
    pub first: u32,
    pub count: u32,
}

/// What is known of a model.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub format: String,
    pub title: String,
    pub author: String,
    pub triangles: u32,
    /// Of a cloud, which has nothing between them.
    pub points: u32,
    pub low: [f32; 3],
    pub high: [f32; 3],
    /// Such as "mm". Most files do not say it.
    pub unit: Option<String>,
    /// The third number says how high something is, and not the second.
    pub stands: bool,
    /// Files that belong to it and are not there.
    pub missing: Vec<String>,
    /// Some of it is written in a way that is not known here.
    pub packed: bool,
    pub moves: bool,
    pub can_edge: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub known: Known,
    pub corners: u32,
    /// How many numbers of corners the triangles have, and the lines.
    pub triangles: u32,
    pub lines: u32,
    pub parts: Vec<Part>,
    pub pictures: Vec<[u32; 2]>,
    /// Corners, triangles, lines and pictures, one after the other. They come behind the answer.
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

impl Shape {
    pub fn long(&self) -> u64 {
        let pictures: u64 = self.pictures.iter().map(|[w, h]| u64::from(*w) * u64::from(*h) * 4).sum();
        u64::from(self.corners) * size_of::<Corner>() as u64 + (u64::from(self.triangles) + u64::from(self.lines)) * 4 + pictures
    }

    /// Whoever reads files may have been taken over, so nothing is believed.
    pub fn is_sound(&self) -> bool {
        let inside = |p: &Part| p.count % 3 == 0 && u64::from(p.first) + u64::from(p.count) <= u64::from(self.triangles) && p.paint.picture.is_none_or(|n| (n as usize) < self.pictures.len());
        let numbers = self.corners as usize * size_of::<Corner>();
        self.bytes.len() as u64 == self.long()
            && self.corners as usize <= MOST_CORNERS
            && self.triangles as usize <= MOST_TRIANGLES * 3
            && self.lines % 2 == 0
            && self.parts.len() <= 100_000
            && self.parts.iter().all(inside)
            && self.pictures.iter().flatten().all(|s| (1..=8192).contains(s))
            && self.known.low.iter().chain(&self.known.high).all(|n| n.is_finite())
            && self.bytes[numbers..][..(self.triangles + self.lines) as usize * 4].chunks_exact(4).all(|n| u32::from_ne_bytes([n[0], n[1], n[2], n[3]]) < self.corners)
    }
}

/// The same while it is put together.
#[derive(Default)]
pub struct Made {
    pub corners: Vec<Corner>,
    pub triangles: Vec<u32>,
    /// Of each triangle, those of its sides that are none of the model: larger faces are cut into triangles.
    inner: Vec<u8>,
    pub lines: Vec<u32>,
    pub parts: Vec<Part>,
    pub pictures: Vec<([u32; 2], Vec<u8>)>,
    pub known: Known,
}

impl Made {
    /// All sides of its triangles, each only once. A corner with several colours or looks is there several times, so their
    /// place counts.
    fn edges(&self) -> Vec<u32> {
        let mut known: HashMap<[u32; 3], u32, BuildHasherDefault<Quick>> = HashMap::default();
        let same: Vec<u32> = self.corners.iter().zip(0..).map(|(c, n)| *known.entry(c.at.map(f32::to_bits)).or_insert(n)).collect();
        drop(known);
        let mut all: Vec<u64> = Vec::with_capacity(self.triangles.len() / 2);
        for (three, inner) in self.triangles.chunks_exact(3).zip(&self.inner) {
            for n in 0..3 {
                let (a, b) = (same[three[n] as usize], same[three[(n + 1) % 3] as usize]);
                if inner >> n & 1 == 0 && a != b {
                    all.push(u64::from(a.min(b)) << 32 | u64::from(a.max(b)));
                }
            }
        }
        all.sort_unstable();
        all.dedup();
        all.into_iter().flat_map(|e| [(e >> 32) as u32, e as u32]).collect()
    }

    fn pack(&self) -> Shape {
        let mut shape = Shape {
            known: self.known.clone(),
            corners: self.corners.len() as u32,
            triangles: self.triangles.len() as u32,
            lines: self.lines.len() as u32,
            parts: self.parts.clone(),
            pictures: self.pictures.iter().map(|p| p.0).collect(),
            bytes: Vec::new(),
        };
        let mut bytes = Vec::with_capacity(shape.long() as usize);
        bytes.extend_from_slice(bytemuck::cast_slice(&self.corners));
        bytes.extend_from_slice(bytemuck::cast_slice(&self.triangles));
        bytes.extend_from_slice(bytemuck::cast_slice(&self.lines));
        self.pictures.iter().for_each(|p| bytes.extend_from_slice(&p.1));
        shape.bytes = bytes;
        shape
    }
}

/// Much faster than the one of the library, which guards against people who choose the keys.
#[derive(Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for some in bytes.chunks(8) {
            let mut eight = [0; 8];
            eight[..some.len()].copy_from_slice(some);
            self.write_u64(u64::from_le_bytes(eight));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(26) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
}

/// The corners that are there already, so that each is kept only once.
type Same = HashMap<[u32; 4], u32, BuildHasherDefault<Quick>>;

#[derive(Default)]
struct Builder {
    corners: Vec<Corner>,
    /// Far from the middle of the world the numbers would not be fine enough, so they count from here.
    origin: Option<[f64; 3]>,
    paints: Vec<Paint>,
    /// By their paint: the triangles, and which of their sides are none.
    faces: Vec<(Vec<u32>, Vec<u8>)>,
    count: usize,
    lines: Vec<u32>,
    pictures: Vec<([u32; 2], Vec<u8>)>,
    points: usize,
}

const WHITE: [u8; 4] = [255; 4];
/// Of what has no colour of its own.
const PLAIN: [f32; 4] = [0.68, 0.73, 0.80, 1.0];

fn byte(n: f64) -> u8 {
    (n.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Some files count light, and not how bright it looks.
fn from_light(n: f64) -> f64 {
    if n <= 0.003_130_8 { n * 12.92 } else { 1.055 * n.powf(1.0 / 2.4) - 0.055 }
}

fn direction(n: [f32; 3]) -> [i8; 4] {
    let long = n.iter().map(|n| n * n).sum::<f32>().sqrt();
    if long.is_finite() && long > 1e-20 { [n[0], n[1], n[2], long].map(|n| (n / long * 127.0).round() as i8) } else { [0; 4] }
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Builder {
    fn paint(&mut self, paint: Paint) -> usize {
        self.paints.push(paint);
        self.faces.push(Default::default());
        self.paints.len() - 1
    }

    fn corner(&mut self, at: [f64; 3], face: Option<[f32; 3]>, color: [u8; 4], uv: [f32; 2]) -> Result<u32> {
        if self.corners.len() >= MOST_CORNERS {
            return Err(Trouble::TooLarge);
        }
        let origin = *self.origin.get_or_insert_with(|| if at.iter().all(|n| n.is_finite()) && at.iter().any(|n| n.abs() > 10_000.0) { at.map(f64::round) } else { [0.0; 3] });
        // Nothing and less than nothing would be two different corners.
        let at = [0, 1, 2].map(|n| (at[n] - origin[n]) as f32 + 0.0);
        self.corners.push(Corner { at, face: face.map(direction).unwrap_or_default(), color, uv: uv.map(|n| if n.is_finite() { n } else { 0.0 }) });
        Ok(self.corners.len() as u32 - 1)
    }

    fn is_there(&self, n: u32) -> bool {
        self.corners.get(n as usize).is_some_and(|c| c.at.iter().all(|n| n.abs() < 1e30))
    }

    fn triangle(&mut self, paint: usize, three: [u32; 3], inner: u8) -> Result<()> {
        if !three.iter().all(|n| self.is_there(*n)) || three[0] == three[1] || three[1] == three[2] || three[0] == three[2] {
            return Ok(());
        }
        self.count += 1;
        if self.count > MOST_TRIANGLES {
            return Err(Trouble::TooLarge);
        }
        if let Some((triangles, sides)) = self.faces.get_mut(paint) {
            triangles.extend(three);
            sides.push(inner);
        }
        Ok(())
    }

    fn line(&mut self, a: u32, b: u32) {
        if self.is_there(a) && self.is_there(b) && self.lines.len() < MOST_CORNERS {
            self.lines.extend([a, b]);
        }
    }

    /// A face with any number of corners, cut into triangles.
    fn face(&mut self, paint: usize, all: &[u32]) -> Result<()> {
        let count = all.len();
        if count < 4 {
            return if let [a, b, c] = all { self.triangle(paint, [*a, *b, *c], 0) } else { Ok(()) };
        }
        if !all.iter().all(|n| self.is_there(*n)) {
            return Ok(());
        }
        let sides = |three: [usize; 3]| (0..3).fold(0u8, |inner, n| {
            let (a, b) = (three[n], three[(n + 1) % 3]);
            inner | u8::from((a + 1) % count != b && (b + 1) % count != a) << n
        });
        let at: Vec<[f32; 3]> = all.iter().map(|n| self.corners[*n as usize].at).collect();
        // Seen from the side to which it looks, it is a figure on paper.
        let up = (0..count).fold([0.0; 3], |sum: [f32; 3], n| {
            let c = cross(minus(at[n], at[0]), minus(at[(n + 1) % count], at[0]));
            [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]]
        });
        let main = (0..3).max_by(|a, b| up[*a].abs().total_cmp(&up[*b].abs())).unwrap_or(2);
        let (x, y) = ((main + 1) % 3, (main + 2) % 3);
        let sign = if up[main] < 0.0 { -1.0 } else { 1.0 };
        let turn = |a: usize, b: usize, c: usize| {
            let (p, q, r) = (at[a], at[b], at[c]);
            ((q[x] - p[x]) * (r[y] - p[y]) - (q[y] - p[y]) * (r[x] - p[x])) * sign
        };
        let mut left: Vec<usize> = (0..count).collect();
        let bent = (0..count).any(|n| turn(n, (n + 1) % count, (n + 2) % count) < 0.0);
        while bent && count <= 1000 && left.len() > 3 {
            let many = left.len();
            // One that sticks out, with none of the others in it.
            let ear = (0..many).find(|n| {
                let (a, b, c) = (left[(n + many - 1) % many], left[*n], left[(n + 1) % many]);
                turn(a, b, c) > 0.0 && left.iter().all(|p| [a, b, c].contains(p) || turn(a, b, *p) < 0.0 || turn(b, c, *p) < 0.0 || turn(c, a, *p) < 0.0)
            });
            let Some(ear) = ear else { break };
            let three = [left[(ear + many - 1) % many], left[ear], left[(ear + 1) % many]];
            self.triangle(paint, three.map(|n| all[n]), sides(three))?;
            left.remove(ear);
        }
        for n in 1..left.len() - 1 {
            let three = [left[0], left[n], left[n + 1]];
            self.triangle(paint, three.map(|n| all[n]), sides(three))?;
        }
        Ok(())
    }

    /// Reads one that is painted on it. `count` is how many there are.
    fn picture(&mut self, bytes: Vec<u8>, name: &str, count: usize) -> Option<u32> {
        let most = match count { 0..=8 => 2048, 9..=40 => 1024, _ => 512 };
        let read = picture::read(&Arc::new(bytes), name, None, most).ok()?;
        let size = read.head.size;
        self.points += read.pixels.len() / 4;
        if self.points > MOST_POINTS || size.iter().any(|s| *s > 8192) {
            return None;
        }
        let mut pixels = read.pixels;
        if !read.head.opaque {
            for p in pixels.chunks_exact_mut(4).filter(|p| p[3] > 0 && p[3] < 255) {
                (0..3).for_each(|n| p[n] = (u32::from(p[n]) * 255 / u32::from(p[3])).min(255) as u8);
            }
        }
        self.pictures.push((size, pixels));
        Some(self.pictures.len() as u32 - 1)
    }

    /// The surface looks round where its triangles meet almost flat, and has an edge where they do not.
    fn round(&mut self) {
        const EDGE: f32 = 0.77;
        let mut sum = vec![[0.0f32; 3]; self.corners.len()];
        let face = |c: &[Corner], t: &[u32]| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|n| c[n as usize].at);
            cross(minus(b, a), minus(c, a))
        };
        for three in self.faces.iter().flat_map(|f| f.0.chunks_exact(3)) {
            let n = face(&self.corners, three);
            three.iter().for_each(|c| (0..3).for_each(|i| sum[*c as usize][i] += n[i]));
        }
        let mut sharp = vec![false; self.corners.len()];
        let long = |n: [f32; 3]| dot(n, n).sqrt();
        for three in self.faces.iter().flat_map(|f| f.0.chunks_exact(3)) {
            let n = face(&self.corners, three);
            let size = long(n);
            for c in three.iter().map(|c| *c as usize) {
                sharp[c] |= size > 0.0 && dot(n, sum[c]) < EDGE * size * long(sum[c]);
            }
        }
        for ((corner, sum), sharp) in self.corners.iter_mut().zip(sum).zip(sharp) {
            if corner.face[3] == 0 && !sharp {
                corner.face = direction(sum);
            }
        }
    }

    fn finish(mut self, mut known: Known) -> Result<Made> {
        self.round();
        // Nothing says how it is painted. White would not be seen on white.
        let is_plain = |p: &Paint| p.picture.is_none() && p.solid == Solid::Full && p.color == [1.0; 4];
        if self.paints.iter().zip(&self.faces).all(|(p, f)| f.0.is_empty() || is_plain(p)) && self.corners.iter().all(|c| c.color == WHITE) {
            self.paints.iter_mut().for_each(|p| p.color = PLAIN);
        }
        let mut made = Made::default();
        // What shines through comes last, as one sees what is behind it.
        let mut order: Vec<usize> = (0..self.paints.len()).filter(|n| !self.faces[*n].0.is_empty()).collect();
        order.sort_by_key(|n| self.paints[*n].solid == Solid::Clear);
        for n in order {
            let (triangles, inner) = std::mem::take(&mut self.faces[n]);
            made.parts.push(Part { paint: self.paints[n], first: made.triangles.len() as u32, count: triangles.len() as u32 });
            made.triangles.extend(triangles);
            made.inner.extend(inner);
        }
        let is_cloud = made.triangles.is_empty() && self.lines.is_empty();
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        let mut see = |c: &Corner| (0..3).for_each(|n| (low[n], high[n]) = (low[n].min(c.at[n]), high[n].max(c.at[n])));
        if is_cloud {
            self.corners.retain(|c| c.at.iter().all(|n| n.abs() < 1e30));
            self.corners.iter().for_each(&mut see);
            known.points = self.corners.len() as u32;
        } else {
            made.triangles.iter().chain(&self.lines).for_each(|n| see(&self.corners[*n as usize]));
        }
        if self.corners.is_empty() {
            return Err(if known.packed { Trouble::Packed } else { Trouble::Unknown });
        }
        known.triangles = (made.triangles.len() / 3) as u32;
        known.can_edge = (1..=MOST_EDGED).contains(&(made.triangles.len() / 3));
        (known.low, known.high) = (low, high);
        (made.corners, made.lines, made.pictures, made.known) = (self.corners, self.lines, self.pictures, known);
        Ok(made)
    }
}

/// How a model is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Stl,
    Obj,
    Ply,
    Gltf,
    Pack,
}

impl Format {
    /// Some have names that other files have, too: compilers write other OBJ files, and television other STL files.
    pub fn of(head: &[u8], long: u64, name: &str) -> Option<Self> {
        let end = kind::ending(name);
        match end.as_str() {
            _ if head.starts_with(b"glTF") => Some(Self::Gltf),
            _ if head.starts_with(b"ply\n") || head.starts_with(b"ply\r") => Some(Self::Ply),
            "gltf" if head.contains(&b'{') => Some(Self::Gltf),
            "3mf" if head.starts_with(b"PK") => Some(Self::Pack),
            "stl" if stl::is_one(head, long) => Some(Self::Stl),
            "obj" if !head.contains(&0) => Some(Self::Obj),
            _ => None,
        }
    }

    /// It can also be looked at as lines of text.
    pub fn is_text(self, head: &[u8], long: u64) -> bool {
        match self {
            Self::Obj => true,
            Self::Gltf => !head.starts_with(b"glTF"),
            Self::Ply => !head.contains(&0) && memchr::memmem::find(head, b"format ascii").is_some(),
            Self::Stl => !stl::is_packed(head, long),
            Self::Pack => false,
        }
    }
}

/// Files that lie beside it, by the names that it has for them. Those that are not there are nothing.
#[derive(Default)]
pub struct Files(HashMap<String, Option<Vec<u8>>>);

impl Files {
    fn get(&self, name: &str) -> Option<&Vec<u8>> {
        self.0.get(name)?.as_ref()
    }
}

fn build(format: Format, bytes: Vec<u8>, files: &Files) -> Result<Made> {
    match format {
        Format::Stl => stl::read(&bytes),
        Format::Obj => obj::read(&bytes, files),
        Format::Ply => ply::read(&bytes, files),
        Format::Gltf => gltf::read(&bytes, files),
        Format::Pack => pack::read(bytes),
    }
}

/// An open one.
pub struct Model {
    format: Format,
    bytes: Vec<u8>,
    files: Files,
    /// What was asked for last, in its order.
    asked: Vec<String>,
    rounds: u32,
    made: Option<Made>,
}

pub enum Step {
    Needs(Vec<String>),
    Shape(Shape),
}

impl Model {
    pub fn new(format: Format, bytes: Vec<u8>) -> Self {
        Self { format, bytes, files: Files::default(), asked: Vec::new(), rounds: 0, made: None }
    }

    pub fn shape(&mut self) -> Result<Step> {
        if let Some(made) = &self.made {
            return Ok(Step::Shape(made.pack()));
        }
        let mut needs = match self.format {
            Format::Obj => obj::needs(&self.bytes, &self.files),
            Format::Ply => ply::needs(&self.bytes),
            Format::Gltf => gltf::needs(&self.bytes),
            Format::Stl | Format::Pack => Vec::new(),
        };
        needs.retain(|n| !self.files.0.contains_key(n));
        needs.sort();
        needs.dedup();
        needs.truncate(MOST_FILES.saturating_sub(self.files.0.len()));
        // A list of colours is one, and the pictures that it names are another.
        if !needs.is_empty() && self.rounds < 3 {
            self.rounds += 1;
            self.asked = needs.clone();
            return Ok(Step::Needs(needs));
        }
        let mut missing: Vec<String> = self.files.0.iter().filter(|f| f.1.is_none()).map(|f| f.0.clone()).collect();
        missing.sort();
        let is_whole = missing.is_empty() || self.format != Format::Gltf;
        let mut made = build(self.format, std::mem::take(&mut self.bytes), &self.files).map_err(|why| if why == Trouble::Unknown && !is_whole { Trouble::Parts } else { why })?;
        made.known.missing = missing;
        self.files = Files::default();
        let shape = made.pack();
        // Only the sides of the triangles may still be asked for.
        made.pictures = Vec::new();
        if !made.known.can_edge {
            (made.corners, made.triangles) = (Vec::new(), Vec::new());
        }
        self.made = Some(made);
        Ok(Step::Shape(shape))
    }

    /// The files that were asked for, in the same order.
    pub fn given(&mut self, files: Vec<Option<Vec<u8>>>) {
        let mut files = files.into_iter();
        for name in std::mem::take(&mut self.asked) {
            self.files.0.insert(name, files.next().flatten());
        }
    }

    pub fn edges(&self) -> Result<Vec<u8>> {
        let made = self.made.as_ref().filter(|m| m.known.can_edge).ok_or(Trouble::TooLarge)?;
        Ok(bytemuck::cast_slice(&made.edges()).to_vec())
    }
}

/// Which files a model may bring in: pictures, colours and numbers.
pub fn may_be_part(name: &str) -> bool {
    matches!(kind::ending(name).as_str(), "mtl" | "bin") || kind::is_picture(name)
}

/// The next word of a line.
fn word<'a>(line: &mut &'a [u8]) -> Option<&'a [u8]> {
    let from = line.iter().position(|b| !b.is_ascii_whitespace())?;
    let rest = &line[from..];
    let long = rest.iter().position(u8::is_ascii_whitespace).unwrap_or(rest.len());
    *line = &rest[long..];
    Some(&rest[..long])
}

fn number(word: &[u8]) -> Option<f64> {
    std::str::from_utf8(word).ok()?.parse().ok()
}

fn numbers<const N: usize>(line: &mut &[u8]) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    for n in &mut out {
        *n = number(word(line)?)?;
    }
    Some(out)
}

fn said(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

#[cfg(test)]
pub mod tests;
