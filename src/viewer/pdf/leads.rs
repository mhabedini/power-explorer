//! The chapters of a PDF, its links, and to which page they lead.

use super::{Chapter, Lead, Link, Reader, size, upright};
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as Bytes};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo;
use std::collections::{HashMap, HashSet};

const MOST_CHAPTERS: usize = 20_000;
const MOST_LINKS: usize = 5_000;
const MOST_NAMES: usize = 200_000;
const DEEPEST: u8 = 24;
/// Longer than any address that somebody would follow.
const LONGEST: usize = 4_096;

impl<'a> Reader<'a> {
    pub(super) fn chapters(&self) -> Vec<Chapter> {
        let mut all = Vec::new();
        // A file may lead round in a circle, so each is taken once.
        let mut seen: HashSet<ObjectIdentifier> = HashSet::new();
        let mut one_of = |of: &Dict<'a>, name: &[u8]| {
            let new = of.get_ref(name).is_none_or(|id| seen.insert(id.into()));
            if new { of.get::<Dict>(name) } else { None }
        };
        let first = self.catalog().and_then(|c| c.get::<Dict>(b"Outlines")).and_then(|o| one_of(&o, b"First"));
        // Those that are still to be looked at.
        let mut next: Vec<(Dict<'a>, u8)> = first.into_iter().map(|f| (f, 0)).collect();
        while let Some((one, deep)) = next.pop() {
            if all.len() >= MOST_CHAPTERS {
                break;
            }
            let name = one.get::<Bytes>(b"Title").map(|t| text(t.as_bytes())).unwrap_or_default();
            all.push(Chapter { name, deep, to: self.lead(&one, None) });
            next.extend(one_of(&one, b"Next").map(|d| (d, deep)));
            if deep < DEEPEST {
                next.extend(one_of(&one, b"First").map(|d| (d, deep + 1)));
            }
        }
        all
    }

    pub(super) fn links(&self, page: &Page<'a>, n: u32) -> Vec<Link> {
        let Some(notes) = page.raw().get::<Array>(b"Annots") else { return Vec::new() };
        let ([wide, high], place) = (size(page), upright(page));
        let one = |note: Dict<'a>| {
            const HIDDEN: i32 = 2;
            if note.get::<Name>(b"Subtype")?.as_str() != "Link" || note.get::<i32>(b"F").unwrap_or(0) & HIDDEN != 0 {
                return None;
            }
            let at = note.get::<Rect>(b"Rect")?;
            let at = place.transform_rect_bbox(kurbo::Rect::new(at.x0, at.y0, at.x1, at.y1));
            let at = [at.x0 as f32 / wide, at.y0 as f32 / high, at.x1 as f32 / wide, at.y1 as f32 / high].map(|n| n.clamp(0.0, 1.0));
            (at[2] > at[0] && at[3] > at[1]).then_some(Link { at, to: self.lead(&note, Some(n))? })
        };
        notes.filter_iter::<Dict>().take(MOST_LINKS).filter_map(one).collect()
    }

    /// Where a chapter or a link leads. `here` is the page that it is on.
    fn lead(&self, of: &Dict<'a>, here: Option<u32>) -> Option<Lead> {
        if let Some(to) = of.get::<Object>(b"Dest") {
            return self.place(to);
        }
        let does = of.get::<Dict>(b"A")?;
        match does.get::<Name>(b"S")?.as_str() {
            "GoTo" => self.place(does.get::<Object>(b"D")?),
            "URI" => {
                let address = does.get::<Bytes>(b"URI")?;
                let address = std::string::String::from_utf8_lossy(address.as_bytes()).trim().to_owned();
                (address.len() <= LONGEST && !address.is_empty()).then_some(Lead::Web(address))
            }
            "Named" => {
                let last = self.pdf.pages().len().saturating_sub(1) as u32;
                let here = here?;
                let page = match does.get::<Name>(b"N")?.as_str() {
                    "NextPage" => (here + 1).min(last),
                    "PrevPage" => here.saturating_sub(1),
                    "FirstPage" => 0,
                    "LastPage" => last,
                    _ => return None,
                };
                Some(Lead::Page(page, 0.0))
            }
            _ => Some(Lead::Outside),
        }
    }

    fn place(&self, to: Object<'a>) -> Option<Lead> {
        match to {
            Object::Array(to) => self.spot(&to),
            Object::Dict(to) => self.spot(&to.get::<Array>(b"D")?),
            Object::Name(name) => self.named().get(name.as_str().as_bytes()).cloned(),
            Object::String(name) => self.named().get(name.as_bytes()).cloned(),
            _ => None,
        }
    }

    /// A page and a place on it: `[page /XYZ left top zoom]` and its like.
    fn spot(&self, to: &Array<'a>) -> Option<Lead> {
        let page = match to.raw_iter().next()? {
            MaybeRef::Ref(id) => *self.places.get(&id.into())?,
            // By its number, as in files that lead into others.
            MaybeRef::NotRef(n) => u32::try_from(n.into_i32()?).ok()?,
        };
        let of = self.pdf.pages().get(page as usize)?;
        let rest: Vec<Object> = to.iter::<Object>().skip(1).take(5).collect();
        let how = match rest.first() {
            Some(Object::Name(how)) => how.as_str().to_owned(),
            _ => String::new(),
        };
        let number = |n: usize| rest.get(n).cloned().and_then(Object::into_f32).map(f64::from);
        let corner = match how.as_str() {
            "XYZ" => number(2).map(|top| (number(1).unwrap_or(0.0), top)),
            "FitH" | "FitBH" => number(1).map(|top| (0.0, top)),
            "FitR" => number(4).map(|top| (number(1).unwrap_or(0.0), top)),
            _ => None,
        };
        let down = corner.map_or(0.0, |at| (upright(of) * kurbo::Point::from(at)).y as f32 / size(of)[1]);
        Some(Lead::Page(page, if down.is_finite() { down.clamp(0.0, 1.0) } else { 0.0 }))
    }

    /// The places that have a name.
    fn named(&self) -> &HashMap<Vec<u8>, Lead> {
        self.named.get_or_init(|| {
            let mut all = HashMap::new();
            let Some(catalog) = self.catalog() else { return all };
            let spot = |to: Object<'a>| match to {
                Object::Array(to) => self.spot(&to),
                Object::Dict(to) => self.spot(&to.get::<Array>(b"D")?),
                _ => None,
            };
            if let Some(old) = catalog.get::<Dict>(b"Dests") {
                let names: Vec<Name> = old.keys().take(MOST_NAMES).collect();
                all.extend(names.into_iter().filter_map(|n| Some((n.as_str().as_bytes().to_vec(), spot(old.get::<Object>(&*n)?)?))));
            }
            let tree = catalog.get::<Dict>(b"Names").and_then(|n| n.get::<Dict>(b"Dests"));
            let mut next: Vec<(Dict<'a>, u8)> = tree.into_iter().map(|t| (t, 0)).collect();
            let mut looked = 0;
            while let Some((part, deep)) = next.pop() {
                looked += 1;
                if all.len() >= MOST_NAMES || looked > MOST_NAMES {
                    break;
                }
                if deep > DEEPEST {
                    continue;
                }
                if let Some(pairs) = part.get::<Array>(b"Names") {
                    let mut pairs = pairs.iter::<Object>();
                    while let (Some(name), Some(to)) = (pairs.next(), pairs.next()) {
                        if let (Object::String(name), Some(to)) = (name, spot(to)) {
                            all.insert(name.as_bytes().to_vec(), to);
                        }
                    }
                }
                next.extend(part.get::<Array>(b"Kids").into_iter().flat_map(|k| k.filter_iter::<Dict<'a>>().take(MOST_NAMES).collect::<Vec<_>>()).map(|k| (k, deep + 1)));
            }
            all
        })
    }
}

/// The words of a title: UTF-16 or UTF-8 when it says so, and else one byte for each letter.
pub(super) fn text(bytes: &[u8]) -> String {
    /// From 0x80 on. The rest is as in Latin 1.
    const SIGNS: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', ' ', '€',
    ];
    let wide = |rest: &[u8], of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    let all = match bytes {
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|b| if (0x80..=0xA0).contains(b) { SIGNS[usize::from(b - 0x80)] } else { char::from(*b) }).collect(),
    };
    // One line, whatever was in it.
    let all: String = all.chars().map(|c| if c.is_control() || c.is_whitespace() { ' ' } else { c }).filter(|c| *c != '\0').take(500).collect();
    all.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}
