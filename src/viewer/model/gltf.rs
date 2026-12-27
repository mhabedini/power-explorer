//! glTF: a scene as games and the web have it. A text says what is where, and the numbers lie behind it or in other files.

use super::{Builder, Files, Known, Made, Paint, Solid, WHITE, byte, from_light};
use crate::viewer::{Result, Trouble, web};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;

type Matrix = [f64; 16];

const SAME: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
/// The same thing may stand in many places, but not without end.
const PLACES: usize = 200_000;
const DEEPEST: usize = 200;

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|n| (0..4).map(|k| a[k * 4 + n % 4] * b[n / 4 * 4 + k]).sum())
}

fn moved(m: &Matrix, p: [f64; 3], whole: f64) -> [f64; 3] {
    std::array::from_fn(|n| m[n] * p[0] + m[4 + n] * p[1] + m[8 + n] * p[2] + m[12 + n] * whole)
}

/// How the way that a surface looks changes with it, which is not the same when it is stretched.
fn turned(m: &Matrix, p: [f64; 3]) -> [f32; 3] {
    let c = |a: usize, b: usize| {
        let (a1, a2, b1, b2) = ((a + 1) % 3, (a + 2) % 3, (b + 1) % 3, (b + 2) % 3);
        m[b1 * 4 + a1] * m[b2 * 4 + a2] - m[b1 * 4 + a2] * m[b2 * 4 + a1]
    };
    let whole = (0..3).map(|n| m[n] * c(n, 0)).sum::<f64>().signum();
    std::array::from_fn(|n| ((c(n, 0) * p[0] + c(n, 1) * p[1] + c(n, 2) * p[2]) * whole) as f32)
}

/// The text of a file, and the numbers behind it when both are in one.
fn cut(bytes: &[u8]) -> Result<(Value, &[u8])> {
    let bad = |_| Trouble::Damaged;
    if !bytes.starts_with(b"glTF") {
        return Ok((serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)).map_err(bad)?, &[]));
    }
    let four = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if four(4) != Some(2) {
        return Err(Trouble::Unknown);
    }
    let (mut text, mut behind) = (&[][..], &[][..]);
    let mut at = 12;
    while let (Some(long), Some(kind)) = (four(at), four(at + 4)) {
        let end = (at + 8).saturating_add(long as usize).min(bytes.len());
        match kind {
            0x4E4F_534A if text.is_empty() => text = &bytes[at + 8..end],
            0x004E_4942 if behind.is_empty() => behind = &bytes[at + 8..end],
            _ => {}
        }
        at = end;
    }
    Ok((serde_json::from_slice(text).map_err(bad)?, behind))
}

fn list<'v>(value: &'v Value, name: &str) -> &'v [Value] {
    value[name].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn index(value: &Value) -> Option<usize> {
    value.as_u64().and_then(|n| usize::try_from(n).ok())
}

fn floats<const N: usize>(value: &Value) -> Option<[f64; N]> {
    let all = value.as_array().filter(|a| a.len() == N)?;
    let mut out = [0.0; N];
    for (o, v) in out.iter_mut().zip(all) {
        *o = v.as_f64().filter(|n| n.is_finite())?;
    }
    Some(out)
}

/// The names of other files that it needs.
pub fn needs(bytes: &[u8]) -> Vec<String> {
    let Ok((all, _)) = cut(bytes) else { return Vec::new() };
    let names = ["buffers", "images"].iter().flat_map(|k| list(&all, k)).filter_map(|v| v["uri"].as_str());
    names.filter(|u| !u.starts_with("data:")).map(str::to_owned).collect()
}

struct Reader<'a> {
    all: &'a Value,
    buffers: Vec<Cow<'a, [u8]>>,
    files: &'a Files,
    builder: Builder,
    paints: HashMap<Option<usize>, usize>,
    pictures: HashMap<usize, Option<u32>>,
    nodes: HashMap<usize, Matrix>,
    places: usize,
    packed: bool,
}

fn data(uri: &str) -> Option<Vec<u8>> {
    web::data(uri).map(|d| d.1)
}

pub fn read(bytes: &[u8], files: &Files) -> Result<Made> {
    let (all, behind) = cut(bytes)?;
    let buffers = list(&all, "buffers").iter().enumerate().map(|(n, b)| match b["uri"].as_str() {
        Some(uri) if uri.starts_with("data:") => Cow::Owned(data(uri).unwrap_or_default()),
        Some(uri) => Cow::Borrowed(files.get(uri).map(Vec::as_slice).unwrap_or_default()),
        None if n == 0 => Cow::Borrowed(behind),
        None => Cow::Borrowed(&[][..]),
    }).collect();
    let mut reader = Reader { all: &all, buffers, files, builder: Builder::default(), paints: HashMap::new(), pictures: HashMap::new(), nodes: HashMap::new(), places: 0, packed: false };
    let nodes = list(&all, "nodes");
    let scene = list(&all, "scenes").get(index(&all["scene"]).unwrap_or(0));
    let roots: Vec<usize> = match scene {
        Some(scene) => list(scene, "nodes").iter().filter_map(index).collect(),
        None => {
            let below: Vec<usize> = nodes.iter().flat_map(|n| list(n, "children")).filter_map(index).collect();
            (0..nodes.len()).filter(|n| !below.contains(n)).collect()
        }
    };
    // Where all of them are comes first, as bones move what hangs on them.
    let mut order = Vec::new();
    for root in roots {
        reader.place(root, &SAME, 0, &mut order);
    }
    for (node, matrix) in order {
        if let Some(mesh) = index(&nodes[node]["mesh"]).and_then(|n| list(&all, "meshes").get(n)) {
            let skin = index(&nodes[node]["skin"]).and_then(|n| list(&all, "skins").get(n));
            for part in list(mesh, "primitives") {
                reader.part(part, &matrix, skin)?;
            }
        }
    }
    if nodes.is_empty() {
        for part in list(&all, "meshes").iter().flat_map(|m| list(m, "primitives")) {
            reader.part(part, &SAME, None)?;
        }
    }
    let known = Known {
        format: if bytes.starts_with(b"glTF") { "GLB" } else { "glTF" }.into(),
        title: scene.and_then(|s| s["name"].as_str()).filter(|n| !["Scene", "scene", "Root Scene"].contains(n)).unwrap_or_default().into(),
        author: all["asset"]["copyright"].as_str().unwrap_or_default().into(),
        unit: Some("m".into()),
        packed: reader.packed,
        moves: !list(&all, "animations").is_empty(),
        ..Default::default()
    };
    reader.builder.finish(known)
}

/// The numbers of a corner that hang on something.
type Four = Vec<[f64; 4]>;

impl Reader<'_> {
    fn place(&mut self, node: usize, above: &Matrix, deep: usize, order: &mut Vec<(usize, Matrix)>) {
        self.places += 1;
        let Some(value) = list(self.all, "nodes").get(node).filter(|_| deep < DEEPEST && self.places < PLACES) else { return };
        let own = floats::<16>(&value["matrix"]).unwrap_or_else(|| {
            let [x, y, z] = floats(&value["translation"]).unwrap_or_default();
            let [a, b, c] = floats(&value["scale"]).unwrap_or([1.0; 3]);
            let [i, j, k, w] = floats(&value["rotation"]).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            [
                (1.0 - 2.0 * (j * j + k * k)) * a, 2.0 * (i * j + k * w) * a, 2.0 * (i * k - j * w) * a, 0.0,
                2.0 * (i * j - k * w) * b, (1.0 - 2.0 * (i * i + k * k)) * b, 2.0 * (j * k + i * w) * b, 0.0,
                2.0 * (i * k + j * w) * c, 2.0 * (j * k - i * w) * c, (1.0 - 2.0 * (i * i + j * j)) * c, 0.0,
                x, y, z, 1.0,
            ]
        });
        let matrix = times(above, &own);
        self.nodes.insert(node, matrix);
        order.push((node, matrix));
        for below in list(value, "children").iter().filter_map(index) {
            self.place(below, &matrix, deep + 1, order);
        }
    }

    fn view(&self, n: usize) -> Option<(&[u8], usize)> {
        let view = list(self.all, "bufferViews").get(n)?;
        let buffer = self.buffers.get(index(&view["buffer"])?)?;
        let from = index(&view["byteOffset"]).unwrap_or(0);
        Some((buffer.get(from..from.checked_add(index(&view["byteLength"])?)?)?, index(&view["byteStride"]).unwrap_or(0)))
    }

    /// So many numbers for each corner. Whole numbers may stand for parts of one.
    fn numbers<const N: usize>(&self, n: usize) -> Option<Vec<[f64; N]>> {
        let about = list(self.all, "accessors").get(n)?;
        let count = index(&about["count"]).filter(|c| *c <= 60_000_000)?;
        let kind = about["componentType"].as_u64()?;
        let has = match about["type"].as_str()? { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, "MAT4" => 16, _ => return None };
        let is_part = about["normalized"] == true;
        let size = match kind { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return None };
        let one = |b: &[u8]| -> f64 {
            let (value, most) = match kind {
                5120 => (f64::from(b[0] as i8), 127.0),
                5121 => (f64::from(b[0]), 255.0),
                5122 => (f64::from(i16::from_le_bytes([b[0], b[1]])), 32767.0),
                5123 => (f64::from(u16::from_le_bytes([b[0], b[1]])), 65535.0),
                5125 => (f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])), f64::from(u32::MAX)),
                _ => return f32::from_le_bytes([b[0], b[1], b[2], b[3]]).into(),
            };
            if is_part { (value / most).max(-1.0) } else { value }
        };
        let read = |b: &[u8]| -> [f64; N] { std::array::from_fn(|n| if n < has { one(&b[n * size..]) } else { 1.0 }) };
        let mut out = match index(&about["bufferView"]) {
            Some(view) => {
                let (bytes, step) = self.view(view)?;
                let step = if step == 0 { has * size } else { step };
                let bytes = bytes.get(index(&about["byteOffset"]).unwrap_or(0)..)?;
                if count > 0 && bytes.len() < step.checked_mul(count - 1)? + has * size {
                    return None;
                }
                (0..count).map(|n| read(&bytes[n * step..])).collect()
            }
            None => vec![[0.0; N]; count],
        };
        // Some of them are others.
        let few = &about["sparse"];
        if let Some(count) = index(&few["count"]) {
            let which = self.view(index(&few["indices"]["bufferView"])?)?.0.get(index(&few["indices"]["byteOffset"]).unwrap_or(0)..)?;
            let values = self.view(index(&few["values"]["bufferView"])?)?.0.get(index(&few["values"]["byteOffset"]).unwrap_or(0)..)?;
            let long = match few["indices"]["componentType"].as_u64()? { 5121 => 1, 5123 => 2, 5125 => 4, _ => return None };
            for (which, value) in which.chunks_exact(long).zip(values.chunks_exact(has * size)).take(count) {
                let n = which.iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b));
                *out.get_mut(n)? = read(value);
            }
        }
        Some(out)
    }

    fn picture(&mut self, n: usize) -> Option<u32> {
        if let Some(known) = self.pictures.get(&n) {
            return *known;
        }
        let images = list(self.all, "images");
        let image = images.get(n)?;
        let bytes = match image["uri"].as_str() {
            Some(uri) if uri.starts_with("data:") => data(uri),
            Some(uri) => self.files.get(uri).cloned(),
            None => index(&image["bufferView"]).and_then(|v| self.view(v)).map(|v| v.0.to_vec()),
        };
        // What it is shows in the first bytes.
        let made = bytes.and_then(|b| self.builder.picture(b, "", images.len()));
        self.packed |= made.is_none() && image["mimeType"].as_str().is_some_and(|m| m.contains("ktx"));
        self.pictures.insert(n, made);
        made
    }

    fn paint(&mut self, n: Option<usize>) -> usize {
        if let Some(known) = self.paints.get(&n) {
            return *known;
        }
        let mut paint = Paint::default();
        if let Some(about) = n.and_then(|n| list(self.all, "materials").get(n)) {
            let (usual, older) = (&about["pbrMetallicRoughness"], &about["extensions"]["KHR_materials_pbrSpecularGlossiness"]);
            let (color, picture) = if older.is_object() { (&older["diffuseFactor"], &older["diffuseTexture"]) } else { (&usual["baseColorFactor"], &usual["baseColorTexture"]) };
            if let Some([r, g, b, a]) = floats::<4>(color) {
                paint.color = [from_light(r), from_light(g), from_light(b), a].map(|n| n.clamp(0.0, 1.0) as f32);
            }
            if let Some(texture) = index(&picture["index"]).and_then(|n| list(self.all, "textures").get(n)) {
                let from = [&texture["extensions"]["EXT_texture_webp"]["source"], &texture["source"], &texture["extensions"]["KHR_texture_basisu"]["source"]];
                paint.picture = from.into_iter().find_map(index).and_then(|n| self.picture(n));
            }
            paint.solid = match about["alphaMode"].as_str() {
                Some("BLEND") => Solid::Clear,
                Some("MASK") => Solid::Cut(about["alphaCutoff"].as_f64().unwrap_or(0.5) as f32),
                _ => Solid::Full,
            };
        }
        let made = self.builder.paint(paint);
        self.paints.insert(n, made);
        made
    }

    fn part(&mut self, part: &Value, matrix: &Matrix, skin: Option<&Value>) -> Result<()> {
        if ["KHR_draco_mesh_compression"].iter().any(|e| part["extensions"][e].is_object()) || self.is_squeezed(part) {
            self.packed = true;
            return Ok(());
        }
        let has = &part["attributes"];
        let Some(at) = index(&has["POSITION"]).and_then(|n| self.numbers::<3>(n)) else { return Ok(()) };
        let faces = index(&has["NORMAL"]).and_then(|n| self.numbers::<3>(n));
        let colors = index(&has["COLOR_0"]).and_then(|n| self.numbers::<4>(n));
        let which = index(&part["material"]);
        let paint = self.paint(which);
        let about = which.and_then(|n| list(self.all, "materials").get(n)).map(|m| {
            let older = &m["extensions"]["KHR_materials_pbrSpecularGlossiness"]["diffuseTexture"];
            if older.is_object() { older } else { &m["pbrMetallicRoughness"]["baseColorTexture"] }
        }).unwrap_or(&Value::Null);
        let change = &about["extensions"]["KHR_texture_transform"];
        let set = index(&change["texCoord"]).or_else(|| index(&about["texCoord"])).unwrap_or(0);
        let uvs = index(&has[format!("TEXCOORD_{set}")]).and_then(|n| self.numbers::<2>(n));
        let ([a, b], [w, h], turn) = (floats(&change["offset"]).unwrap_or_default(), floats(&change["scale"]).unwrap_or([1.0; 2]), change["rotation"].as_f64().unwrap_or(0.0));
        let (sin, cos) = turn.sin_cos();

        // Each corner of a body hangs on up to four bones.
        let bones: Option<(Vec<Matrix>, Four, Four)> = skin.and_then(|skin| {
            let back = index(&skin["inverseBindMatrices"]).and_then(|n| self.numbers::<16>(n));
            let all = list(skin, "joints").iter().enumerate().map(|(n, joint)| {
                let now = index(joint).and_then(|j| self.nodes.get(&j)).copied().unwrap_or(SAME);
                back.as_ref().and_then(|b| b.get(n)).map_or(now, |b| times(&now, b))
            }).collect();
            Some((all, self.numbers(index(&has["JOINTS_0"])?)?, self.numbers(index(&has["WEIGHTS_0"])?)?))
        });

        let first = self.builder.corners.len() as u32;
        for (n, p) in at.iter().enumerate() {
            let mut matrix = Cow::Borrowed(matrix);
            if let Some((bones, joints, weights)) = &bones
                && let (Some(joints), Some(weights)) = (joints.get(n), weights.get(n))
            {
                let (mut sum, mut whole) = ([0.0; 16], 0.0);
                for (joint, weight) in joints.iter().zip(weights).filter(|p| *p.1 > 0.0) {
                    if let Some(bone) = bones.get(*joint as usize) {
                        whole += weight;
                        (0..16).for_each(|n| sum[n] += bone[n] * weight);
                    }
                }
                if whole > 0.0 {
                    matrix = Cow::Owned(sum.map(|n| n / whole));
                }
            }
            let face = faces.as_ref().and_then(|f| f.get(n)).map(|f| turned(&matrix, *f));
            let color = colors.as_ref().and_then(|c| c.get(n)).map_or(WHITE, |c| [byte(from_light(c[0])), byte(from_light(c[1])), byte(from_light(c[2])), byte(c[3])]);
            let uv = uvs.as_ref().and_then(|u| u.get(n)).map_or([0.0; 2], |[u, v]| {
                let (u, v) = (u * w, v * h);
                [(u * cos + v * sin + a) as f32, (v * cos - u * sin + b) as f32]
            });
            self.builder.corner(moved(&matrix, *p, 1.0), face, color, uv)?;
        }
        let many = at.len() as u32;
        let all: Vec<u32> = match index(&part["indices"]) {
            Some(n) => match self.numbers::<1>(n) {
                Some(all) => all.into_iter().map(|[n]| if n < f64::from(many) { first + n as u32 } else { u32::MAX }).collect(),
                None => return Ok(()),
            },
            None => (first..first + many).collect(),
        };
        match part["mode"].as_u64().unwrap_or(4) {
            0 => {}
            1 => all.chunks_exact(2).for_each(|w| self.builder.line(w[0], w[1])),
            mode @ (2 | 3) => {
                all.windows(2).for_each(|w| self.builder.line(w[0], w[1]));
                if let (2, Some(a), Some(b)) = (mode, all.last(), all.first()) {
                    self.builder.line(*a, *b);
                }
            }
            4 => for w in all.chunks_exact(3) {
                self.builder.triangle(paint, [w[0], w[1], w[2]], 0)?;
            },
            5 => for (n, w) in all.windows(3).enumerate() {
                self.builder.triangle(paint, if n % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] }, 0)?;
            },
            6 => for w in all.get(1..).unwrap_or_default().windows(2) {
                self.builder.triangle(paint, [all[0], w[0], w[1]], 0)?;
            },
            _ => {}
        }
        Ok(())
    }

    /// The numbers themselves are packed, which needs a reader of its own.
    fn is_squeezed(&self, part: &Value) -> bool {
        let at = index(&part["attributes"]["POSITION"]).and_then(|n| list(self.all, "accessors").get(n));
        let view = at.and_then(|a| index(&a["bufferView"])).and_then(|n| list(self.all, "bufferViews").get(n));
        view.is_some_and(|v| ["EXT_meshopt_compression", "KHR_meshopt_compression"].iter().any(|e| v["extensions"][e].is_object()))
    }
}
