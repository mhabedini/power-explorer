//! PLY: a head that says which numbers follow, and then these, as text or not. Scanners write it, often without faces.

use super::{Builder, Files, Known, Made, Paint, WHITE, byte, number, said, word};
use crate::viewer::{Result, Trouble};

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Text,
    Small,
    Big,
}

#[derive(Clone, Copy)]
enum Size {
    I8, U8, I16, U16, I32, U32, F32, F64,
}

struct Field {
    name: String,
    size: Size,
    /// Of a list, what its length is written in.
    many: Option<Size>,
}

struct Element {
    name: String,
    count: usize,
    fields: Vec<Field>,
}

struct Head {
    form: Form,
    elements: Vec<Element>,
    picture: Option<String>,
    long: usize,
}

fn size(word: &[u8]) -> Option<Size> {
    Some(match word {
        b"char" | b"int8" => Size::I8,
        b"uchar" | b"uint8" => Size::U8,
        b"short" | b"int16" => Size::I16,
        b"ushort" | b"uint16" => Size::U16,
        b"int" | b"int32" => Size::I32,
        b"uint" | b"uint32" => Size::U32,
        b"float" | b"float32" => Size::F32,
        b"double" | b"float64" => Size::F64,
        _ => return None,
    })
}

fn head(bytes: &[u8]) -> Option<Head> {
    let mut head = Head { form: Form::Text, elements: Vec::new(), picture: None, long: 0 };
    loop {
        let rest = bytes.get(head.long..).filter(|r| !r.is_empty() && head.long < 1 << 20)?;
        let end = memchr::memchr2(b'\n', b'\r', rest)?;
        let mut line = &rest[..end];
        head.long += end + 1;
        if rest[end..].starts_with(b"\r\n") {
            head.long += 1;
        }
        match word(&mut line) {
            Some(b"format") => head.form = match word(&mut line)? { b"ascii" => Form::Text, b"binary_little_endian" => Form::Small, b"binary_big_endian" => Form::Big, _ => return None },
            Some(b"element") => head.elements.push(Element { name: said(word(&mut line)?), count: said(word(&mut line)?).parse().ok()?, fields: Vec::new() }),
            Some(b"property") => {
                let first = word(&mut line)?;
                let (many, size) = if first == b"list" { (Some(size(word(&mut line)?)?), size(word(&mut line)?)?) } else { (None, size(first)?) };
                head.elements.last_mut()?.fields.push(Field { name: said(word(&mut line)?), size, many });
            }
            Some(b"comment") if word(&mut line).is_some_and(|w| w.eq_ignore_ascii_case(b"texturefile")) => head.picture = Some(said(line)),
            Some(b"end_header") => return Some(head),
            _ => {}
        }
    }
}

pub fn needs(bytes: &[u8]) -> Vec<String> {
    head(bytes).and_then(|h| h.picture).into_iter().collect()
}

/// The numbers behind the head, one after the other.
struct Numbers<'a> {
    rest: &'a [u8],
    form: Form,
}

impl Numbers<'_> {
    fn next(&mut self, size: Size) -> Option<f64> {
        if self.form == Form::Text {
            return number(word(&mut self.rest)?);
        }
        macro_rules! read {
            ($kind:ty) => {{
                let (some, rest) = self.rest.split_first_chunk::<{ size_of::<$kind>() }>()?;
                self.rest = rest;
                (if self.form == Form::Big { <$kind>::from_be_bytes(*some) } else { <$kind>::from_le_bytes(*some) }) as f64
            }};
        }
        Some(match size {
            Size::I8 => read!(i8),
            Size::U8 => read!(u8),
            Size::I16 => read!(i16),
            Size::U16 => read!(u16),
            Size::I32 => read!(i32),
            Size::U32 => read!(u32),
            Size::F32 => read!(f32),
            Size::F64 => read!(f64),
        })
    }
}

pub fn read(bytes: &[u8], files: &Files) -> Result<Made> {
    let head = head(bytes).ok_or(Trouble::Damaged)?;
    let mut builder = Builder::default();
    let picture = head.picture.as_ref().and_then(|name| builder.picture(files.get(name)?.clone(), name, 1));
    let paint = builder.paint(Paint { picture, ..Default::default() });
    let mut all = Numbers { rest: &bytes[head.long..], form: head.form };
    let mut list: Vec<f64> = Vec::new();
    // What is missing at the end is only missing.
    'all: for element in &head.elements {
        let find = |names: &[&str]| element.fields.iter().position(|f| f.many.is_none() && names.contains(&f.name.as_str()));
        let place = ["x", "y", "z"].map(|n| find(&[n]));
        let face = ["nx", "ny", "nz"].map(|n| find(&[n]));
        let color = [["red", "r", "diffuse_red"], ["green", "g", "diffuse_green"], ["blue", "b", "diffuse_blue"], ["alpha", "a", "diffuse_alpha"]].map(|n| find(&n));
        // Clouds that are made of many small spots of light keep their colours like this.
        let light = ["f_dc_0", "f_dc_1", "f_dc_2"].map(|n| find(&[n]));
        let uv = [["u", "s", "texture_u"], ["v", "t", "texture_v"]].map(|n| find(&n));
        let mut values = vec![0.0; element.fields.len()];
        for _ in 0..element.count {
            let mut corners: Vec<u32> = Vec::new();
            let mut strip: Vec<i64> = Vec::new();
            for (n, field) in element.fields.iter().enumerate() {
                let Some(many) = field.many else {
                    let Some(value) = all.next(field.size) else { break 'all };
                    values[n] = value;
                    continue;
                };
                let Some(count) = all.next(many) else { break 'all };
                list.clear();
                for _ in 0..count.max(0.0) as usize {
                    let Some(value) = all.next(field.size) else { break 'all };
                    list.push(value);
                }
                match (element.name.as_str(), field.name.as_str()) {
                    ("face", "vertex_indices" | "vertex_index") => corners = list.iter().map(|n| *n as u32).collect(),
                    ("tristrips", "vertex_indices" | "vertex_index") => strip = list.iter().map(|n| *n as i64).collect(),
                    _ => {}
                }
            }
            if element.name == "vertex" {
                let [Some(x), Some(y), Some(z)] = place else { return Err(Trouble::Damaged) };
                let of = |all: [Option<usize>; 3]| if let [Some(a), Some(b), Some(c)] = all { Some([values[a], values[b], values[c]]) } else { None };
                let part = |n: usize| match element.fields[n].size {
                    Size::F32 | Size::F64 => byte(values[n]),
                    Size::U16 => (values[n] / 257.0) as u8,
                    _ => values[n] as u8,
                };
                let color = match (color, of(light)) {
                    ([Some(r), Some(g), Some(b), a], _) => [part(r), part(g), part(b), a.map_or(255, part)],
                    (_, Some(light)) => { let [r, g, b] = light.map(|n| byte(0.5 + 0.282_094_8 * n)); [r, g, b, 255] }
                    _ => WHITE,
                };
                let uv = if let [Some(u), Some(v)] = uv { [values[u] as f32, 1.0 - values[v] as f32] } else { [0.0; 2] };
                builder.corner([values[x], values[y], values[z]], of(face).map(|n| n.map(|n| n as f32)).filter(|n| *n != [0.0; 3]), color, uv)?;
            }
            if !corners.is_empty() {
                builder.face(paint, &corners)?;
            }
            for (n, three) in strip.windows(3).enumerate() {
                if three.iter().all(|n| *n >= 0) {
                    let [a, b, c] = [three[0], three[1], three[2]].map(|n| n as u32);
                    // Each second one is the other way round, counted from where the strip begins.
                    let from = strip[..n].iter().rposition(|n| *n < 0).map_or(0, |n| n + 1);
                    builder.triangle(paint, if (n - from) % 2 == 0 { [a, b, c] } else { [b, a, c] }, 0)?;
                }
            }
        }
    }
    builder.finish(Known { format: "PLY".into(), stands: true, ..Default::default() })
}
