//! Fonts: what they are called, all signs that they have, and any text written with them. They are only looked at. Nothing
//! here makes one known to Windows, and the window itself never sees more of them than pictures.

use super::office::{About, Sort};
use super::{Result, Trouble, kind};
use harfrust::{Buffer, Direction, ShapeOptions, ShaperFont, shape};
use resvg::tiny_skia::{FillRule, Mask, PathBuilder, Transform};
use serde::{Deserialize, Serialize};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::fmt::Write;

/// Unpacked. The largest of Windows have a tenth of it.
const MOST: usize = 256 << 20;
/// So many fonts in one file.
const FONTS: u32 = 64;

/// What is known of one, beside its name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Letters {
    /// Such as Bold.
    pub style: String,
    pub version: String,
    /// What it may be used for.
    pub license: String,
    /// How many letters and signs can be written with it.
    pub signs: u32,
    /// What it can be changed in without another file, such as how strong it is.
    pub axes: Vec<String>,
    /// It has all letters for these: Latin ones, Farsi, Arabic.
    pub knows: [bool; 3],
    /// Some of its own signs, when it has none of these letters.
    pub some: String,
}

/// Some of its signs or a text, as how strong each point is, from 0 to 255.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    pub size: [u32; 2],
    /// Each letter is one byte, as the answers are texts.
    pub points: String,
    /// Which signs these are.
    pub codes: Vec<u32>,
    /// It is read from the right.
    pub rtl: bool,
}

pub struct Font {
    bytes: Vec<u8>,
    which: u32,
    shaped: harfrust::Font,
    signs: Vec<(u32, GlyphId)>,
}

/// By its first four bytes.
pub fn is_one(head: &[u8], name: &str) -> bool {
    let known = [&b"OTTO"[..], b"ttcf", b"wOFF", b"wOF2"].iter().any(|k| head.starts_with(k));
    known || kind::is_font(name)
}

fn format(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes.get(..4)? {
        b"OTTO" => "OpenType",
        b"ttcf" => "Font collection",
        b"wOFF" => "WOFF",
        b"wOF2" => "WOFF2",
        [0, 1, 0, 0] | b"true" => "TrueType",
        _ => return None,
    })
}

/// Those of web pages are packed. The others are given back as they are.
fn unpacked(bytes: Vec<u8>) -> Result<Vec<u8>> {
    match bytes.get(..4) {
        Some(b"wOFF") => first(&bytes).ok_or(Trouble::Damaged),
        Some(b"wOF2") => {
            // The file says how long it is without its packing.
            let long = bytes.get(16..20).map(|b| u32::from_be_bytes(b.try_into().expect("four bytes"))).ok_or(Trouble::Damaged)?;
            if long as usize > MOST {
                return Err(Trouble::TooLarge);
            }
            woff2_patched::convert_woff2_to_ttf(&mut &bytes[..]).map_err(|_| Trouble::Damaged)
        }
        _ => Ok(bytes),
    }
}

/// WOFF: the parts of a font, each of them packed.
fn first(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().expect("four bytes")) as usize);
    let count = u16_at(12)?;
    let power = 1u16 << (15 - count.max(1).leading_zeros()).min(12);
    let mut out = bytes.get(4..8)?.to_vec();
    for n in [count, power * 16, power.trailing_zeros() as u16, count.wrapping_sub(power).wrapping_mul(16)] {
        out.extend(n.to_be_bytes());
    }
    let mut body = Vec::new();
    let begins = 12 + 16 * usize::from(count);
    for n in 0..usize::from(count) {
        let at = 44 + n * 20;
        let (from, packed, long) = (u32_at(at + 4)?, u32_at(at + 8)?, u32_at(at + 12)?);
        let part = bytes.get(from..from.checked_add(packed)?)?;
        if body.len() + long > MOST {
            return None;
        }
        let place = begins + body.len();
        if packed < long {
            let before = body.len();
            flate2::read::ZlibDecoder::new(part).take(long as u64).read_to_end(&mut body).ok()?;
            if body.len() - before != long {
                return None;
            }
        } else {
            body.extend_from_slice(part);
        }
        body.resize(body.len().next_multiple_of(4), 0);
        out.extend_from_slice(bytes.get(at..at + 4)?);
        out.extend_from_slice(bytes.get(at + 16..at + 20)?);
        out.extend((place as u32).to_be_bytes());
        out.extend((long as u32).to_be_bytes());
    }
    out.extend(body);
    Some(out)
}

/// A way to draw, with its places on the picture.
struct Pen<'a> {
    to: &'a mut PathBuilder,
    at: [f32; 2],
    scale: f32,
}

impl Pen<'_> {
    fn on(&self, x: f32, y: f32) -> (f32, f32) {
        (self.at[0] + x * self.scale, self.at[1] - y * self.scale)
    }
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.on(x, y);
        self.to.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.on(x, y);
        self.to.line_to(x, y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let ((a, b), (x, y)) = (self.on(a, b), self.on(x, y));
        self.to.quad_to(a, b, x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let ((a, b), (c, d), (x, y)) = (self.on(a, b), self.on(c, d), self.on(x, y));
        self.to.cubic_to(a, b, c, d, x, y);
    }
    fn close(&mut self) {
        self.to.close();
    }
}

/// How far a font goes above and below its line, and how large its square is.
#[derive(Clone, Copy)]
struct Room {
    above: f32,
    below: f32,
    square: f32,
}

fn said(font: &FontRef, id: StringId) -> String {
    let text: String = font.localized_strings(id).english_or_first().map(|s| s.chars().take(2000).collect()).unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn name_of(font: &FontRef) -> (String, String) {
    let or = |a: StringId, b: StringId| Some(said(font, a)).filter(|t| !t.is_empty()).unwrap_or_else(|| said(font, b));
    (or(StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME), or(StringId::TYPOGRAPHIC_SUBFAMILY_NAME, StringId::SUBFAMILY_NAME))
}

pub fn open(bytes: Vec<u8>, name: &str, which: Option<u32>) -> Result<(Font, About)> {
    let format = format(&bytes).ok_or(Trouble::Damaged)?;
    let bytes = unpacked(bytes)?;
    let which = which.unwrap_or(0);
    let count = skrifa::raw::FileRef::new(&bytes).map_err(|_| Trouble::Damaged)?.fonts().count().min(FONTS as usize) as u32;
    let sheets = if count > 1 {
        (0..count).map(|n| FontRef::from_index(&bytes, n).map_or_else(|_| format!("{}", n + 1), |f| {
            let (family, style) = name_of(&f);
            if style.is_empty() || style == "Regular" { family } else { format!("{family} {style}") }
        })).collect()
    } else {
        Vec::new()
    };
    let font = FontRef::from_index(&bytes, which).map_err(|_| Trouble::Damaged)?;
    let shaped = harfrust::Font::new(bytes.clone(), which).ok_or(Trouble::Damaged)?;
    let mut signs: Vec<(u32, GlyphId)> = font.charmap().mappings().filter(|m| m.1 != GlyphId::NOTDEF).take(200_000).collect();
    signs.sort_unstable_by_key(|s| s.0);
    signs.dedup_by_key(|s| s.0);
    // Those that show nothing are of no use in a list. The signs of old fonts stand at places without a meaning.
    signs.retain(|s| char::from_u32(s.0).is_some_and(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}')));
    if signs.is_empty() && font.outline_glyphs().iter().next().is_none() {
        return Err(Trouble::Damaged);
    }
    let has = |text: &str| text.chars().all(|c| signs.binary_search_by_key(&(c as u32), |s| s.0).is_ok());
    let (family, style) = name_of(&font);
    let full = Some(said(&font, StringId::FULL_NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| family.clone());
    let letters = Letters {
        style,
        version: said(&font, StringId::VERSION_STRING).trim_start_matches("Version ").chars().take(80).collect(),
        license: said(&font, StringId::LICENSE_DESCRIPTION).chars().take(400).collect(),
        signs: signs.len() as u32,
        axes: font.axes().iter().take(12).map(|a| {
            let name = said(&font, a.name_id());
            format!("{} {}–{}", if name.is_empty() { a.tag().to_string() } else { name }, a.min_value(), a.max_value())
        }).collect(),
        knows: [has("abcxyzABCXYZ"), has("ابتچپژگکیه"), has("ابتثجحخكيه")],
        some: signs.iter().take(400).step_by((signs.len() / 24).clamp(1, 16)).take(24).filter_map(|s| char::from_u32(s.0)).collect(),
    };
    let title = if full.is_empty() { name.rsplit_once('.').map_or(name, |n| n.0).to_owned() } else { full };
    let author = Some(said(&font, StringId::DESIGNER)).filter(|d| !d.is_empty()).unwrap_or_else(|| said(&font, StringId::MANUFACTURER)).chars().take(200).collect();
    let about = About { sort: Sort::Font, format: format.into(), title, author, sheets, sheet: which, letters: Some(letters), ..Default::default() };
    Ok((Font { bytes, which, shaped, signs }, about))
}

impl Font {
    fn font(&self) -> Result<FontRef<'_>> {
        FontRef::from_index(&self.bytes, self.which).map_err(|_| Trouble::Damaged)
    }

    fn room(font: &FontRef) -> Room {
        let all = font.metrics(Size::unscaled(), LocationRef::default());
        let square = f32::from(all.units_per_em).max(1.0);
        // Some say nothing, or something that cannot be.
        let fits = |n: f32, usual: f32| if n > 0.1 * square && n < 4.0 * square { n } else { usual * square };
        Room { above: fits(all.ascent, 0.9), below: fits(-all.descent, 0.25), square }
    }

    /// Puts a glyph where it belongs. Nothing for one without a shape.
    fn put(font: &FontRef, glyph: GlyphId, at: [f32; 2], scale: f32, to: &mut PathBuilder) {
        if let Some(outline) = font.outline_glyphs().get(glyph) {
            let _ = outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut Pen { to, at, scale });
        }
    }

    fn painted(size: [u32; 2], path: PathBuilder) -> Result<String> {
        let mut mask = Mask::new(size[0], size[1]).ok_or(Trouble::TooLarge)?;
        if let Some(path) = path.finish() {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        Ok(mask.data().iter().map(|b| *b as char).collect())
    }

    /// Glyphs and where they stand beside each other, in the units of the font, from the left. Also whether it is read from the right.
    fn set(&self, text: &str) -> (Vec<(GlyphId, f32, f32)>, f32, bool) {
        let info = unicode_bidi::BidiInfo::new(text, None);
        let shaper = ShaperFont::new(&self.shaped);
        let (mut out, mut x, mut rtl) = (Vec::new(), 0.0f32, false);
        for paragraph in info.paragraphs.iter().take(1) {
            rtl = paragraph.level.is_rtl();
            let (levels, runs) = info.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                let mut buffer = Buffer::new();
                buffer.push_str(&text[run.clone()]);
                buffer.set_direction(if levels[run.start].is_rtl() { Direction::RightToLeft } else { Direction::LeftToRight });
                buffer.guess_segment_properties();
                if shape(&shaper, &mut buffer, ShapeOptions::default()).is_err() {
                    continue;
                }
                for (info, place) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
                    out.push((GlyphId::new(info.glyph_id), x + place.x_offset as f32, place.y_offset as f32));
                    x += place.x_advance as f32;
                }
            }
        }
        (out, x, rtl)
    }

    /// One line of a text, with letters of a size in points. What does not fit is cut off.
    pub fn text(&self, text: &str, size: u32, wide: u32) -> Result<Drawn> {
        const LONG: usize = 1000;
        let size = size.clamp(4, 400) as f32;
        let wide = wide.clamp(1, 8000);
        let font = self.font()?;
        let room = Self::room(&font);
        let scale = size / room.square;
        let text: String = text.chars().take(LONG).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let (glyphs, long, rtl) = self.set(&text);
        let high = ((room.above + room.below) * scale).ceil().max(1.0) as u32 + 4;
        let line = room.above * scale + 2.0;
        // Some letters reach out a little before the first point.
        let pad = size * 0.12;
        let from = if rtl { wide as f32 - pad - long * scale } else { pad };
        let mut path = PathBuilder::new();
        for (glyph, x, y) in glyphs {
            let x = from + x * scale;
            if x > -4.0 * size && x < wide as f32 + 2.0 * size {
                Self::put(&font, glyph, [x, line - y * scale], scale, &mut path);
            }
        }
        Ok(Drawn { size: [wide, high], points: Self::painted([wide, high], path)?, codes: Vec::new(), rtl })
    }

    /// Some of all signs, each in the middle of a field, in rows of so many.
    pub fn signs(&self, from: u32, count: u32, columns: u32, field: u32) -> Result<Drawn> {
        let (count, columns, field) = (count.min(2000), columns.clamp(1, 200), field.clamp(8, 400));
        let some: Vec<(u32, GlyphId)> = self.signs.iter().skip(from as usize).take(count as usize).copied().collect();
        let rows = (some.len() as u32).div_ceil(columns).max(1);
        let size = [columns * field, rows * field];
        let font = self.font()?;
        let room = Self::room(&font);
        let own = field as f32;
        let scale = own * 0.62 / (room.above + room.below).max(room.square);
        let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
        let mut path = PathBuilder::new();
        for (n, (_, glyph)) in some.iter().enumerate() {
            let (column, row) = (n as u32 % columns, n as u32 / columns);
            let wide = metrics.advance_width(*glyph).unwrap_or(0.0);
            // Marks stand on the letter before them, and have no room of their own.
            let bounds = metrics.bounds(*glyph);
            let middle = match bounds { Some(b) if wide < room.square * 0.05 => (b.x_min + b.x_max) / 2.0, _ => wide / 2.0 };
            // Very wide ones become smaller.
            let scale = scale.min(own * 0.86 / bounds.map_or(wide, |b| b.x_max - b.x_min).max(1.0));
            let x = (column as f32 + 0.5) * own - middle * scale;
            let y = (row as f32 + 0.5) * own + (room.above - room.below) / 2.0 * scale;
            Self::put(&font, *glyph, [x, y], scale, &mut path);
        }
        Ok(Drawn { size, points: Self::painted(size, path)?, codes: some.iter().map(|s| s.0).collect(), rtl: false })
    }
}

/// Some of its letters as a drawing, for lists.
pub fn cover(bytes: Vec<u8>, name: &str) -> Result<Vec<u8>> {
    const SIDE: f32 = 256.0;
    let (font, about) = open(bytes, name, None)?;
    let known = about.letters.unwrap_or_default();
    let text = match known.knows {
        [_, true, _] | [_, _, true] => "ابج".to_owned(),
        [true, ..] => "Abg".into(),
        _ => known.some.chars().take(3).collect(),
    };
    let (glyphs, long, _) = font.set(&text);
    let own = font.font()?;
    let room = Font::room(&own);
    let scale = (SIDE * 0.8 / long.max(1.0)).min(SIDE * 0.72 / (room.above + room.below));
    let mut path = PathBuilder::new();
    for (glyph, x, y) in glyphs {
        Font::put(&own, glyph, [(SIDE - long * scale) / 2.0 + x * scale, SIDE / 2.0 + (room.above - room.below) / 2.0 * scale - y * scale], scale, &mut path);
    }
    let path = path.finish().ok_or(Trouble::Unknown)?;
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{SIDE}\" height=\"{SIDE}\"><rect width=\"{SIDE}\" height=\"{SIDE}\" fill=\"#fff\"/><path fill=\"#1f1f1f\" d=\"");
    use resvg::tiny_skia::PathSegment;
    for part in path.segments() {
        let _ = match part {
            PathSegment::MoveTo(p) => write!(out, "M{:.1} {:.1}", p.x, p.y),
            PathSegment::LineTo(p) => write!(out, "L{:.1} {:.1}", p.x, p.y),
            PathSegment::QuadTo(a, p) => write!(out, "Q{:.1} {:.1} {:.1} {:.1}", a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => write!(out, "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => write!(out, "Z"),
        };
    }
    out.push_str("\"/></svg>");
    Ok(out.into_bytes())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::viewer::reader::{Answer, How, Reader, Want, Wish};
    use crate::viewer::text::Store;

    pub const OWN: &[u8] = crate::ui::VAZIRMATN;

    /// As a web page brings it: each part of the font packed by itself.
    pub fn packed(font: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let count = u16::from_be_bytes([font[4], font[5]]) as usize;
        let mut head = [&b"wOFF"[..], &font[..4], &[0; 4], &font[4..6], &[0; 30]].concat();
        let mut body: Vec<u8> = Vec::new();
        for n in 0..count {
            let one = &font[12 + n * 16..28 + n * 16];
            let at = |n: usize| u32::from_be_bytes(one[n..n + 4].try_into().unwrap()) as usize;
            let part = &font[at(8)..at(8) + at(12)];
            let mut small = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            small.write_all(part).unwrap();
            let small = Some(small.finish().unwrap()).filter(|s| s.len() < part.len()).unwrap_or_else(|| part.to_vec());
            head.extend(&one[..4]);
            for number in [44 + count * 20 + body.len(), small.len(), part.len()] {
                head.extend((number as u32).to_be_bytes());
            }
            head.extend(&one[4..8]);
            body.extend(small);
            body.resize(body.len().next_multiple_of(4), 0);
        }
        head.extend(body);
        head
    }

    fn ink(drawn: &Drawn, x: std::ops::Range<u32>) -> usize {
        let wide = drawn.size[0];
        drawn.points.chars().enumerate().filter(|(n, c)| x.contains(&(*n as u32 % wide)) && *c as u32 > 128).count()
    }

    #[test]
    fn a_font_tells_its_name_and_writes() {
        let (font, about) = open(OWN.to_vec(), "a.ttf", None).unwrap();
        let letters = about.letters.unwrap();
        assert!(about.title.starts_with("Vazirmatn") && about.format == "TrueType" && about.sheets.is_empty(), "{} {}", about.title, about.format);
        assert!(letters.knows == [true, true, true] && letters.signs > 300 && letters.license.contains("Open Font License"));
        let latin = font.text("Hi", 40, 600).unwrap();
        let farsi = font.text("سلام", 40, 600).unwrap();
        assert!(!latin.rtl && ink(&latin, 0..200) > 100 && ink(&latin, 300..600) == 0);
        assert!(farsi.rtl && ink(&farsi, 400..600) > 100 && ink(&farsi, 0..300) == 0);
        // Joined letters are not the same as those beside each other.
        let apart = font.text("س\u{200C}ل\u{200C}ا\u{200C}م", 40, 600).unwrap();
        assert_ne!(farsi.points, apart.points);
        assert_eq!(latin.points.chars().count() as u32, latin.size[0] * latin.size[1]);
        // Nothing of it is too much.
        assert!(font.text(&"x".repeat(5000), 9999, 99999).is_ok() && font.text("", 0, 0).is_ok() && font.text("a\nb\u{0}", 20, 50).is_ok());
    }

    #[test]
    fn all_signs_are_drawn_in_fields() {
        let (font, about) = open(OWN.to_vec(), "a.ttf", None).unwrap();
        let count = about.letters.unwrap().signs;
        let some = font.signs(0, 40, 10, 48).unwrap();
        assert_eq!((some.size, some.codes.len()), ([480, 192], 40));
        let a = some.codes.iter().position(|c| *c == u32::from(b'A')).unwrap() as u32;
        assert!(ink(&some, a % 10 * 48..a % 10 * 48 + 48) > 50);
        let last = font.signs(count - 3, 40, 10, 48).unwrap();
        assert_eq!((last.size, last.codes.len()), ([480, 48], 3));
        assert!(font.signs(u32::MAX, u32::MAX, u32::MAX, u32::MAX).is_ok());
    }

    #[test]
    fn packed_ones_are_the_same() {
        let (plain, one) = open(OWN.to_vec(), "a.ttf", None).unwrap();
        let (web, two) = open(packed(OWN), "a.woff", None).unwrap();
        assert_eq!((two.format.as_str(), two.title, two.letters), ("WOFF", one.title, one.letters));
        assert_eq!(plain.text("a سلام", 30, 300).unwrap(), web.text("a سلام", 30, 300).unwrap());
        assert!(String::from_utf8(cover(OWN.to_vec(), "a.ttf").unwrap()).unwrap().starts_with("<svg"));
    }

    /// Those that every Windows has: several in one file, with other outlines, and one of signs alone.
    #[test]
    fn those_of_windows_are_read() {
        for (name, fonts, title) in [("cambria.ttc", 2, "Cambria"), ("arial.ttf", 1, "Arial"), ("wingding.ttf", 1, "Wingdings"), ("segoeui.ttf", 1, "Segoe UI")] {
            let Ok(bytes) = std::fs::read(format!(r"C:\Windows\Fonts\{name}")) else { panic!("{name} is not there") };
            let (mut reader, facts) = Reader::open(Store::Bytes(bytes), name, &Wish::default()).unwrap();
            let about = facts.office.unwrap();
            assert_eq!((facts.how, about.sheets.len().max(1), about.title.as_str()), (How::Signs, fonts, title));
            let Answer::Drawn(drawn) = reader.answer(Want::Signs { from: 0, count: 100, columns: 10, field: 40 }).unwrap() else { panic!() };
            assert!(ink(&drawn, 0..400) > 1000, "{name}");
        }
        let bytes = std::fs::read(r"C:\Windows\Fonts\cambria.ttc").unwrap();
        assert_eq!(open(bytes.clone(), "a.ttc", Some(1)).unwrap().1.title, "Cambria Math");
        assert!(open(bytes, "a.ttc", Some(9)).is_err());
    }

    #[test]
    fn broken_ones_do_no_harm() {
        let mut seed = 11u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 7) as usize
        };
        let web = packed(OWN);
        for n in 0..60 {
            let mut broken = if n % 2 == 0 { OWN.to_vec() } else { web.clone() };
            if n % 5 == 0 {
                broken.truncate(next() % broken.len());
            }
            for k in 0..40 {
                // Most of them where it says what is in it.
                let at = next() % if k < 10 { 600 } else { broken.len().max(1) };
                if let Some(b) = broken.get_mut(at.max(4)) {
                    *b = next() as u8;
                }
            }
            let Ok((font, _)) = open(broken, "a.ttf", None) else { continue };
            let _ = font.text("a سلام", 40, 400);
            let _ = font.signs(0, 200, 20, 40);
        }
        for bad in [&b""[..], b"wOFF", b"wOF2", b"ttcf\0\0\0\0\xff\xff\xff\xff", b"wOF2\0\x01\0\0\0\0\0\0\0\x01\0\0\xff\xff\xff\xff"] {
            assert!(open(bad.to_vec(), "a.woff", None).is_err());
        }
    }

    /// `TOOLBOX_WEB` is a folder with fonts of the second kind for web pages, which we do not make ourselves.
    #[test]
    #[ignore = "needs samples"]
    fn those_of_web_pages_are_read() {
        for file in std::fs::read_dir(std::env::var("TOOLBOX_WEB").unwrap()).unwrap().flatten() {
            if file.path().extension().is_some_and(|e| e == "woff2") {
                let begun = std::time::Instant::now();
                let (font, about) = open(std::fs::read(file.path()).unwrap(), "a.woff2", None).unwrap();
                let letters = about.letters.unwrap();
                println!("{} {} {} signs, some: {}, {:?}", about.title, about.format, letters.signs, letters.some, begun.elapsed());
                assert!(font.signs(0, 100, 10, 40).unwrap().points.chars().any(|c| c as u32 > 200));
            }
        }
    }
}
