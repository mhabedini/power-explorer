//! The letters of a page in the order in which they are read. A PDF only says where each sign is painted: spaces, the
//! ends of lines and the direction of Farsi are found out here from their places.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, interpret_page};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect};
use serde::{Deserialize, Serialize};
use unicode_bidi::{BidiClass, bidi_class};

/// More signs than this on one page are left out.
pub const MOST: usize = 300_000;

/// What is written on a page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Letters {
    /// Lines end with '\n'. Parts of the same line that stand far apart have '\t' between them.
    pub text: String,
    /// For each letter its left, top, right and bottom, as shares of the page of 65535.
    pub at: Vec<[u16; 4]>,
    pub lines: Vec<Line>,
}

/// Letters that stand beside each other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The first letter, and the one after the last. What ends the line is not one of them.
    pub from: u32,
    pub to: u32,
    /// It is read from the right.
    pub rtl: bool,
    /// It runs up or down the page.
    pub upright: bool,
}

impl Letters {
    /// The process that made it may have been taken over by a file.
    pub fn is_sound(&self) -> bool {
        let count = self.at.len();
        let mut end = 0;
        count <= 4 * MOST && self.text.chars().count() == count && self.lines.iter().all(|l| {
            let good = l.from >= end && l.from < l.to && l.to as usize <= count;
            end = l.to;
            good
        })
    }
}

/// One sign as it is painted.
#[derive(Clone, Debug)]
struct Sign {
    text: String,
    /// Along the line and across it, counted in the direction of the line.
    from: f64,
    to: f64,
    base: f64,
    size: f64,
    /// Degrees that the line is turned.
    angle: i32,
    at: Rect,
    /// Signs that were painted together have the same number.
    run: usize,
}

pub fn read<'a>(page: &'a Page<'a>, size: [f32; 2], place: Affine, settings: &InterpreterSettings) -> Letters {
    let sheet = Rect::new(0.0, 0.0, f64::from(size[0]), f64::from(size[1]));
    let cache = InterpreterCache::new();
    let mut context = Context::new(place, sheet, &cache, page.xref(), settings.clone());
    let mut found = Found { sheet, signs: Vec::new(), run: 0 };
    interpret_page(page, &mut context, &mut found);
    order(found.signs, size)
}

struct Found {
    sheet: Rect,
    signs: Vec<Sign>,
    run: usize,
}

impl Found {
    fn add(&mut self, glyph: &Glyph, place: Affine, down: bool) {
        /// Letters are measured in thousandths of their size.
        const WHOLE: f64 = 1000.0;
        let text = match glyph.as_unicode() {
            Some(BfString::Char(c)) => clean(&c.to_string()),
            Some(BfString::String(s)) => clean(&s),
            None => return,
        };
        if text.is_empty() || self.signs.len() >= MOST {
            return;
        }
        let wide = match glyph {
            _ if down => None,
            Glyph::Outline(g) => g.advance_width(),
            Glyph::Type3(g) => g.advance_width(),
        };
        let wide = f64::from(wide.filter(|w| w.is_finite()).unwrap_or(WHOLE as f32));
        // The box of the letter, a little below the line and most of it above.
        let corners = if down { [(0.0, 0.0), (WHOLE, 0.0), (0.0, WHOLE), (WHOLE, WHOLE)] } else { [(0.0, -220.0), (wide, -220.0), (0.0, 820.0), (wide, 820.0)] };
        let corners = corners.map(|c| place * Point::from(c));
        let start = place * if down { Point::new(0.0, WHOLE) } else { Point::ZERO };
        let end = place * if down { Point::ZERO } else { Point::new(WHOLE, 0.0) };
        let along = end - start;
        let size = (place * Point::new(0.0, WHOLE) - place * Point::ZERO).hypot();
        if !(along.hypot() > 0.0 && size.is_finite() && size > 0.05 && corners.iter().all(|c| c.is_finite())) {
            return;
        }
        let at = corners.iter().skip(1).fold(Rect::from_points(corners[0], corners[0]), |r, c| r.union_pt(*c));
        if at.x1 < self.sheet.x0 || at.x0 > self.sheet.x1 || at.y1 < self.sheet.y0 || at.y0 > self.sheet.y1 {
            return;
        }
        let angle = along.y.atan2(along.x).to_degrees().round() as i32;
        let (sin, cos) = f64::from(angle).to_radians().sin_cos();
        let turned = |p: Point| (p.x * cos + p.y * sin, p.y * cos - p.x * sin);
        let ((from, base), (whole, _)) = (turned(start), turned(end));
        let to = if down { whole } else { from + (whole - from) * wide / WHOLE };
        let sign = Sign { text, from: from.min(to), to: from.max(to), base, size, angle, at, run: self.run };
        // Some make letters bold by painting them twice.
        let twice = |s: &Sign| s.text == sign.text && s.angle == sign.angle && (s.from - sign.from).abs() < size * 0.08 && (s.base - sign.base).abs() < size * 0.08;
        if !self.signs.iter().rev().take(200).any(twice) {
            self.signs.push(sign);
        }
    }
}

impl<'a> Device<'a> for Found {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        self.run += 1;
        let down = run.writing_mode() == WritingMode::Vertical;
        for glyph in run.glyphs() {
            self.add(glyph, props.transform * glyph.transform(), down);
        }
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// As somebody would type it: whole letters in place of joined shapes, and nothing that cannot be seen.
fn clean(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\t' | '\n' | '\r' | '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => out.push(' '),
            // The point before a line of a list, in the font for signs.
            '\u{F0B7}' | '\u{F0A7}' => out.push('•'),
            '\u{AD}' => out.push('-'),
            '\u{200C}' | '\u{200D}' => out.push(c),
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFFC}'..='\u{FFFF}' | '\u{E000}'..='\u{F8FF}' => {}
            '\u{FB00}'..='\u{FB06}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' => out.push_str(&plain(c)),
            _ if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

/// A letter in one of its shapes as the letter itself.
fn plain(c: char) -> String {
    use windows::Win32::Globalization::{NormalizationKC, NormalizeString};
    let mut wide = [0u16; 2];
    let from = c.encode_utf16(&mut wide);
    let mut to = [0u16; 32];
    let long = unsafe { NormalizeString(NormalizationKC, from, Some(&mut to)) };
    let made = String::from_utf16_lossy(&to[..(long.max(0) as usize).min(32)]);
    // Some of them stand alone, with a space below a mark.
    if made.is_empty() { c.to_string() } else { made.trim_start().to_owned() }
}

/// Puts the signs in lines, and each line in the order in which it is read.
fn order(signs: Vec<Sign>, size: [f32; 2]) -> Letters {
    let mut out = Out { letters: Letters::default(), size, before: None };
    let mut line: Vec<Sign> = Vec::new();
    // Of the line so far: from where to where it goes, and its largest letters.
    let (mut from, mut to, mut large) = (0.0f64, 0.0f64, 0.0f64);
    let rooms = rooms(&signs);
    for (sign, room) in signs.into_iter().zip(rooms) {
        let same = line.first().is_some_and(|first| {
            let large = large.max(sign.size);
            let gap = (room.0 - to).max(from - room.1).max(0.0);
            first.angle == sign.angle && (first.base - sign.base).abs() < large * 0.45 && gap < large * 1.6
        });
        if !same {
            out.line(std::mem::take(&mut line));
            (from, to, large) = (room.0, room.1, 0.0);
        }
        (from, to, large) = (from.min(room.0), to.max(room.1), large.max(sign.size));
        line.push(sign);
    }
    out.line(line);
    out.letters
}

/// From where to where the words go that each sign is in. A Farsi word may be painted from its end, and that end is far from
/// the word before.
fn rooms(signs: &[Sign]) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(signs.len());
    for run in signs.chunk_by(|a, b| a.run == b.run && a.angle == b.angle && (a.base - b.base).abs() < a.size * 0.1) {
        let mut places: Vec<(f64, f64)> = run.iter().map(|s| (s.from, s.to)).collect();
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        let size = run[0].size;
        let (from, mut to, mut whole) = (places[0].0, places[0].1, true);
        for place in &places {
            whole &= place.0 - to < size * 1.6;
            to = to.max(place.1);
        }
        out.extend(run.iter().map(|s| if whole { (from, to) } else { (s.from, s.to) }));
    }
    out
}

struct Out {
    letters: Letters,
    size: [f32; 2],
    /// The angle, height and size of the line before.
    before: Option<(i32, f64, f64)>,
}

/// It has no place of its own, but stands above or below another letter.
fn is_mark(text: &str) -> bool {
    text.chars().all(|c| bidi_class(c) == BidiClass::NSM)
}

impl Out {
    fn line(&mut self, signs: Vec<Sign>) {
        let Some(first) = signs.first() else { return };
        let (angle, base) = (first.angle, first.base);
        let large = signs.iter().fold(0.0f64, |l, s| l.max(s.size));
        let (marks, mut signs): (Vec<Sign>, Vec<Sign>) = signs.into_iter().partition(|s| is_mark(&s.text));
        let middle = |s: &Sign| (s.from + s.to) / 2.0;
        signs.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        let mut signs = spaced(signs);
        for mark in marks {
            let near = |s: &Sign| (s.from - mark.to).max(mark.from - s.to).max(0.0) + (middle(s) - middle(&mark)).abs() * 0.01;
            if let Some(under) = signs.iter_mut().filter(|s| !matches!(&*s.text, " " | "\u{200C}")).min_by(|a, b| near(a).total_cmp(&near(b))) {
                under.text.push_str(&mark.text);
            }
        }
        if signs.iter().all(|s| s.text == " ") {
            return;
        }
        let count = |of: fn(Way) -> bool| signs.iter().filter(|s| of(way(&s.text))).count();
        let (right, left) = (count(|w| w == Way::Right), count(|w| w == Way::Left));
        let rtl = right > left;
        let signs = logical(signs, rtl);

        if let Some((a, b, s)) = self.before {
            let beside = a == angle && (b - base).abs() < large.max(s) * 0.3;
            self.push(if beside { '\t' } else { '\n' }, None);
        }
        self.before = Some((angle, base, large));
        let from = self.letters.at.len() as u32;
        for sign in &signs {
            self.sign(sign, rtl);
        }
        let to = self.letters.at.len() as u32;
        self.letters.lines.push(Line { from, to, rtl, upright: (45..135).contains(&(angle.rem_euclid(180))) });
    }

    /// A sign may stand for several letters, which then share its room.
    fn sign(&mut self, sign: &Sign, rtl: bool) {
        let bases = sign.text.chars().filter(|c| bidi_class(*c) != BidiClass::NSM).count().max(1) as f64;
        let from_right = way(&sign.text) == Way::Right || way(&sign.text) == Way::None && rtl;
        let level = sign.angle.rem_euclid(180) < 45 || sign.angle.rem_euclid(180) >= 135;
        let backwards = from_right != (90..270).contains(&sign.angle.rem_euclid(360));
        let mut n = 0.0;
        for c in sign.text.chars() {
            if bidi_class(c) != BidiClass::NSM {
                n += 1.0;
            }
            let part = f64::max(n - 1.0, 0.0);
            let part = if backwards { bases - 1.0 - part } else { part };
            let mut at = sign.at;
            if level {
                let wide = at.width() / bases;
                at = Rect::new(at.x0 + part * wide, at.y0, at.x0 + (part + 1.0) * wide, at.y1);
            } else {
                let high = at.height() / bases;
                at = Rect::new(at.x0, at.y0 + part * high, at.x1, at.y0 + (part + 1.0) * high);
            }
            self.push(c, Some(at));
        }
    }

    fn push(&mut self, c: char, at: Option<Rect>) {
        let share = |n: f64, of: f32| (n / f64::from(of) * 65535.0).round().clamp(0.0, 65535.0) as u16;
        self.letters.text.push(c);
        self.letters.at.push(at.map_or([0; 4], |r| [share(r.x0, self.size[0]), share(r.y0, self.size[1]), share(r.x1, self.size[0]), share(r.y1, self.size[1])]));
    }
}

/// Puts a space where there is room for one, and takes away those that are painted for nothing.
fn spaced(signs: Vec<Sign>) -> Vec<Sign> {
    let mut out: Vec<Sign> = Vec::new();
    let mut painted: Option<Sign> = None;
    for sign in signs {
        if sign.text.trim().is_empty() {
            painted = painted.or(Some(sign));
            continue;
        }
        if let Some(last) = out.last() {
            let gap = sign.from - last.to;
            // A painted one counts even when the letters were pushed together.
            if gap > sign.size.min(last.size) * 0.2 || painted.is_some() {
                let at = if last.angle.rem_euclid(180) == 0 { Rect::new(last.at.x1.min(sign.at.x1), last.at.y0, sign.at.x0.max(last.at.x0), last.at.y1).abs() } else { last.at.union(sign.at) };
                // One without any room only keeps two letters of a Farsi word from being joined.
                let half = gap < sign.size * 0.08 && [last, &sign].iter().all(|s| way(&s.text) == Way::Right);
                let text = if half { "\u{200C}" } else { " " };
                let space = Sign { text: text.into(), from: last.to, to: sign.from.max(last.to), at, ..last.clone() };
                out.push(space);
            }
        }
        painted = None;
        out.push(sign);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Left,
    Right,
    Number,
    /// Belongs to whatever stands around it.
    None,
}

fn way(text: &str) -> Way {
    text.chars().map(bidi_class).find_map(|c| match c {
        BidiClass::L => Some(Way::Left),
        BidiClass::R | BidiClass::AL => Some(Way::Right),
        BidiClass::EN | BidiClass::AN => Some(Way::Number),
        _ => None,
    }).unwrap_or(Way::None)
}

/// From the order on the page, left to right, to that in which it is read.
fn logical(signs: Vec<Sign>, rtl: bool) -> Vec<Sign> {
    let mut signs: Vec<Option<Sign>> = signs.into_iter().map(Some).collect();
    let ways: Vec<Way> = signs.iter().map(|s| s.as_ref().map_or(Way::None, |s| way(&s.text))).collect();
    let mut order = Vec::with_capacity(ways.len());
    if rtl {
        backwards(&ways, 0, ways.len(), &mut order);
    } else {
        let mut at = 0;
        while at < ways.len() {
            if ways[at] != Way::Right {
                order.push(at);
                at += 1;
                continue;
            }
            // From the first letter of the other direction to its last, whatever is between them.
            let end = (at..ways.len()).take_while(|n| ways[*n] != Way::Left).filter(|n| ways[*n] == Way::Right).last().unwrap_or(at) + 1;
            backwards(&ways, at, end, &mut order);
            at = end;
        }
    }
    let mut out: Vec<Sign> = order.into_iter().filter_map(|n| signs[n].take()).collect();
    brackets(&mut out);
    out
}

/// What is read from the right, with the words and numbers in it that are not.
fn backwards(ways: &[Way], from: usize, to: usize, order: &mut Vec<usize>) {
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut at = from;
    while at < to {
        let end = match ways[at] {
            Way::Left => (at..to).take_while(|n| ways[*n] != Way::Right).filter(|n| ways[*n] != Way::None).last().unwrap_or(at) + 1,
            // A sign between two digits belongs to them, as in 12.5 and 2026/12/29.
            Way::Number => {
                let mut end = at + 1;
                while end < to && (ways[end] == Way::Number || ways[end] == Way::None && end + 1 < to && ways[end + 1] == Way::Number) {
                    end += 1;
                }
                end
            }
            _ => at + 1,
        };
        runs.push((at, end, ways[at] == Way::Left || ways[at] == Way::Number));
        at = end;
    }
    for (from, to, forward) in runs.into_iter().rev() {
        if forward { order.extend(from..to) } else { order.extend((from..to).rev()) }
    }
}

/// Some files name a bracket by its shape and others by its meaning. In a text from the right these differ, and only one
/// of them opens before it closes.
fn brackets(signs: &mut [Sign]) {
    const PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('«', '»')];
    let other = |c: char| PAIRS.iter().find_map(|p| if p.0 == c { Some(p.1) } else if p.1 == c { Some(p.0) } else { None });
    let of_right = |signs: &[Sign], n: usize| {
        let near = |mut all: Box<dyn Iterator<Item = &Sign> + '_>| all.find_map(|s| Some(way(&s.text)).filter(|w| matches!(w, Way::Left | Way::Right)));
        [near(Box::new(signs[..n].iter().rev())), near(Box::new(signs[n + 1..].iter()))].contains(&Some(Way::Right))
    };
    let all: Vec<usize> = (0..signs.len()).filter(|n| signs[*n].text.chars().next().is_some_and(|c| other(c).is_some()) && of_right(signs, *n)).collect();
    let closes = |s: &Sign| PAIRS.iter().any(|p| s.text.starts_with(p.1));
    let (mut open, mut wrong) = (0i32, 0i32);
    for n in &all {
        if closes(&signs[*n]) {
            if open > 0 { open -= 1 } else { wrong += 1 }
        } else {
            open += 1;
        }
    }
    if wrong > 0 && open > 0 {
        for n in all {
            signs[n].text = signs[n].text.chars().map(|c| other(c).unwrap_or(c)).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signs of a line as they stand on the page, each of them 10 wide.
    fn line(text: &str) -> Vec<Sign> {
        text.chars()
            .enumerate()
            .map(|(n, c)| {
                let from = n as f64 * 10.0;
                Sign { text: clean(&c.to_string()), from, to: from + 10.0, base: 50.0, size: 12.0, angle: 0, at: Rect::new(from, 40.0, from + 10.0, 52.0), run: 0 }
            })
            .collect()
    }

    fn turned(text: &str) -> String {
        order(line(text), [1000.0, 100.0]).text
    }

    #[test]
    fn farsi_is_read_from_the_right() {
        assert_eq!(turned("hello world"), "hello world");
        assert_eq!(turned("ایند مالس"), "سلام دنیا");
        // Numbers and foreign words keep their own direction.
        assert_eq!(turned("تسا 12.5 تمیق"), "قیمت 12.5 است");
        assert_eq!(turned("دش هدافتسا PDF 1.7 زا"), "از PDF 1.7 استفاده شد");
        assert_eq!(turned("و 13 ,12 دادعا"), "اعداد 12, 13 و");
        assert_eq!(turned("see مالس now"), "see سلام now");
        // Named by shape and by meaning.
        assert_eq!(turned("ود (کی) رفص"), "صفر (یک) دو");
        assert_eq!(turned("ود )کی( رفص"), "صفر (یک) دو");
        assert_eq!(turned("f(x) = (a)"), "f(x) = (a)");
    }

    #[test]
    fn shapes_become_letters() {
        // Lam and alef in one shape, and "ffi".
        assert_eq!(turned("ﻡﻼﺳ"), "سلام");
        assert_eq!(turned("oﬃce"), "office");
        let all = order(line("ﻡﻼﺳ"), [1000.0, 100.0]);
        assert!(all.is_sound());
        // The two halves of it: the first is the right one.
        assert!(all.at[1][0] > all.at[2][0] && all.at[1][0] == all.at[2][2], "{:?}", all.at);
        let mut bad = all.clone();
        bad.at.pop();
        assert!(!bad.is_sound());
    }

    #[test]
    fn places_make_spaces_and_lines() {
        let word = |text: &str, x: f64, base: f64| {
            line(text).into_iter().map(move |s| Sign { from: s.from + x, to: s.to + x, base, at: s.at + hayro::kurbo::Vec2::new(x, base - 50.0), ..s })
        };
        let all: Vec<Sign> = word("ab", 0.0, 50.0).chain(word("cd", 25.0, 50.0)).chain(word("ef", 300.0, 50.5)).chain(word("gh", 0.0, 70.0)).collect();
        let read = order(all, [1000.0, 100.0]);
        assert_eq!(read.text, "ab cd\tef\ngh");
        assert_eq!(read.lines.len(), 3);
        assert_eq!((read.lines[1].from, read.lines[1].to), (6, 8));
        // Word by word from the right, as many programs write Farsi.
        let all: Vec<Sign> = word("مالس", 100.0, 50.0).chain(word("ایند", 55.0, 50.0).map(|s| Sign { run: 1, ..s })).collect();
        assert_eq!(order(all, [1000.0, 100.0]).text, "سلام دنیا");
        // A mark stays behind its letter.
        let mut all = line("دح");
        all.push(Sign { text: "\u{651}".into(), from: 2.0, to: 2.0, ..all[0].clone() });
        assert_eq!(order(all, [1000.0, 100.0]).text, "حد\u{651}");
    }
}
