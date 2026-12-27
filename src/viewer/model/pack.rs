//! 3MF: a ZIP with what is to be printed. The things in it are made of triangles or of other things, and one list says which
//! of them stand where.

use super::{Builder, Known, Made, Paint, WHITE};
use crate::viewer::office::pack::{Pack, color};
use crate::viewer::{Result, Trouble};
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;

type Matrix = [f64; 12];

const SAME: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
const DEEPEST: usize = 20;
const PLACES: usize = 100_000;

/// First with `a`, and then with `b`.
fn both(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|n| {
        let (row, column) = (n / 3, n % 3);
        (0..3).map(|k| a[row * 3 + k] * b[k * 3 + column]).sum::<f64>() + if row == 3 { b[9 + column] } else { 0.0 }
    })
}

#[derive(Clone)]
struct Used {
    id: u32,
    part: Option<String>,
    matrix: Matrix,
}

/// A triangle, and the colours of its corners, if it has some.
struct Three {
    corners: [u32; 3],
    colors: Option<(u32, [u32; 3])>,
}

#[derive(Default)]
struct Thing {
    /// All of it, unless a triangle says something else.
    color: Option<(u32, u32)>,
    corners: Vec<[f64; 3]>,
    triangles: Vec<Three>,
    others: Vec<Used>,
}

#[derive(Default)]
struct Sheet {
    unit: String,
    title: String,
    author: String,
    things: HashMap<u32, Thing>,
    colors: HashMap<u32, Vec<[u8; 4]>>,
    stand: Vec<Used>,
}

/// What an element says under a name, whatever stands before that.
fn said(e: &BytesStart, name: &str) -> Option<String> {
    let one = e.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name)?;
    Some(one.value.into_owned())
}

fn number<T: std::str::FromStr>(e: &BytesStart, name: &str) -> Option<T> {
    said(e, name)?.trim().parse().ok()
}

fn numbers<T: std::str::FromStr + Default + Copy, const N: usize>(e: &BytesStart, names: [&str; N]) -> [Option<T>; N] {
    let mut out = [None; N];
    for one in e.attributes().with_checks(false).flatten() {
        if let Some(n) = names.iter().position(|n| *n == one.key.as_ref()) {
            out[n] = one.value.trim().parse().ok();
        }
    }
    out
}

fn used(e: &BytesStart) -> Option<Used> {
    let mut matrix = SAME;
    if let Some(text) = said(e, "transform") {
        let all: Vec<f64> = text.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        matrix = all.try_into().unwrap_or(SAME);
    }
    Some(Used { id: number(e, "objectid")?, part: said(e, "path"), matrix })
}

fn sheet(bytes: &[u8]) -> Result<Sheet> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut sheet = Sheet { unit: "mm".into(), ..Default::default() };
    let (mut thing, mut colors, mut fact) = (None::<(u32, Thing)>, 0u32, String::new());
    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            // What was read before is there.
            Err(_) if !sheet.things.is_empty() => break,
            Err(_) => return Err(Trouble::Damaged),
        };
        match event {
            Event::Start(e) | Event::Empty(e) => match (e.local_name().as_ref(), &mut thing) {
                ("vertex", Some((_, thing))) => {
                    let [x, y, z] = numbers::<f64, 3>(&e, ["x", "y", "z"]);
                    thing.corners.push([x, y, z].map(|n| n.unwrap_or(f64::NAN)));
                }
                ("triangle", Some((_, thing))) => {
                    let [a, b, c, p1, p2, p3, pid] = numbers::<u32, 7>(&e, ["v1", "v2", "v3", "p1", "p2", "p3", "pid"]);
                    if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                        let whole = thing.color;
                        let colors = p1.and_then(|p1| Some((pid.or(whole.map(|w| w.0))?, [p1, p2.unwrap_or(p1), p3.unwrap_or(p1)])));
                        thing.triangles.push(Three { corners: [a, b, c], colors: colors.or(whole.map(|(id, n)| (id, [n; 3]))) });
                    }
                }
                ("component", Some((_, thing))) => thing.others.extend(used(&e)),
                ("object", _) => {
                    let color = number(&e, "pid").map(|id| (id, number(&e, "pindex").unwrap_or(0)));
                    thing = number(&e, "id").map(|id| (id, Thing { color, ..Default::default() }));
                }
                ("item", _) => sheet.stand.extend(used(&e)),
                ("model", _) => sheet.unit = match said(&e, "unit").as_deref() { Some("micron") => "µm", Some("centimeter") => "cm", Some("meter") => "m", Some("inch") => "in", Some("foot") => "ft", _ => "mm" }.into(),
                ("basematerials" | "colorgroup", _) => colors = number(&e, "id").unwrap_or(0),
                ("base" | "color", _) => {
                    let text = said(&e, "displaycolor").or_else(|| said(&e, "color")).unwrap_or_default();
                    let [r, g, b] = text.get(..7).and_then(|t| color(t.trim_start_matches('#'))).unwrap_or([255; 3]);
                    let a = text.get(7..9).and_then(|a| u8::from_str_radix(a, 16).ok()).unwrap_or(255);
                    sheet.colors.entry(colors).or_default().push([r, g, b, a]);
                }
                ("metadata", _) => fact = said(&e, "name").unwrap_or_default(),
                _ => {}
            },
            Event::Text(text) if matches!(fact.as_str(), "Title" | "Designer") => {
                if fact == "Title" { sheet.title += &text } else { sheet.author += &text }
            }
            Event::GeneralRef(sign) if matches!(fact.as_str(), "Title" | "Designer") => {
                let text = crate::viewer::web::unescaped(&format!("&{};", &*sign));
                if fact == "Title" { sheet.title += &text } else { sheet.author += &text }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "object" => sheet.things.extend(thing.take()),
                "metadata" => fact.clear(),
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    // The file may end in the middle of one.
    sheet.things.extend(thing);
    Ok(sheet)
}

struct Reader {
    pack: Pack,
    sheets: HashMap<String, Option<Sheet>>,
    builder: Builder,
    paint: usize,
    places: usize,
}

pub fn read(bytes: Vec<u8>) -> Result<Made> {
    let mut pack = Pack::open(bytes)?;
    let usual = "3D/3dmodel.model".to_owned();
    let main = [pack.main().to_owned(), usual].into_iter().find(|n| n.to_lowercase().ends_with(".model") && pack.has(n)).or_else(|| pack.names("model").into_iter().next()).ok_or(Trouble::Damaged)?;
    let first = sheet(&pack.part(&main)?.ok_or(Trouble::Damaged)?)?;
    let known = Known { format: "3MF".into(), title: first.title.clone(), author: first.author.clone(), unit: Some(first.unit.clone()), stands: true, ..Default::default() };
    let mut stand = first.stand.clone();
    if stand.is_empty() {
        stand = first.things.keys().map(|id| Used { id: *id, part: None, matrix: SAME }).collect();
        stand.sort_by_key(|u| u.id);
    }
    let mut builder = Builder::default();
    let paint = builder.paint(Paint::default());
    let mut reader = Reader { pack, sheets: HashMap::from([(main.clone(), Some(first))]), builder, paint, places: 0 };
    for one in stand {
        reader.put(&main, &one, &SAME, 0)?;
    }
    reader.builder.finish(known)
}

impl Reader {
    fn put(&mut self, from: &str, one: &Used, above: &Matrix, deep: usize) -> Result<()> {
        self.places += 1;
        if deep > DEEPEST || self.places > PLACES {
            return Ok(());
        }
        let part = one.part.as_ref().map_or(from.to_owned(), |p| p.trim_start_matches('/').to_owned());
        if !self.sheets.contains_key(&part) {
            let read = self.pack.part(&part).ok().flatten().and_then(|b| sheet(&b).ok());
            self.sheets.insert(part.clone(), read);
        }
        let matrix = both(&one.matrix, above);
        let Some(sheet) = self.sheets.get(&part).and_then(Option::as_ref) else { return Ok(()) };
        let Some(thing) = sheet.things.get(&one.id) else { return Ok(()) };
        let m = &matrix;
        let at: Vec<[f64; 3]> = thing.corners.iter().map(|p| std::array::from_fn(|n| p[0] * m[n] + p[1] * m[3 + n] + p[2] * m[6 + n] + m[9 + n])).collect();
        // A corner between two colours is there twice.
        let mut same: HashMap<(u32, [u8; 4]), u32> = HashMap::new();
        for three in &thing.triangles {
            let colors = three.colors.and_then(|(id, which)| sheet.colors.get(&id).map(|all| which.map(|n| all.get(n as usize).copied().unwrap_or(WHITE)))).unwrap_or([WHITE; 3]);
            let mut all = [u32::MAX; 3];
            for n in 0..3 {
                let Some(place) = at.get(three.corners[n] as usize) else { continue };
                let key = (three.corners[n], colors[n]);
                all[n] = match same.get(&key) {
                    Some(known) => *known,
                    None => {
                        let new = self.builder.corner(*place, None, colors[n], [0.0; 2])?;
                        same.insert(key, new);
                        new
                    }
                };
            }
            self.builder.triangle(self.paint, all, 0)?;
        }
        for other in thing.others.clone() {
            self.put(&part, &other, &matrix, deep + 1)?;
        }
        Ok(())
    }
}
