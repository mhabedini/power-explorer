//! Sets text into lines, with several looks and both directions in one paragraph, and knows where each letter came to stand.
//! The text engine joins the letters of a word and turns it round, but the order of the words is found here.

use eframe::egui::text::{LayoutJob, LayoutSection, TextFormat};
use eframe::egui::{Align, Color32, FontId, Galley, Painter, Pos2, Stroke, pos2};
use std::ops::Range;
use std::sync::Arc;
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

/// So many letters that look the same.
#[derive(Clone, Debug)]
pub struct Bit {
    pub long: u32,
    pub font: FontId,
    pub color: Color32,
    pub ground: Color32,
    pub under: bool,
    pub struck: bool,
    pub leaning: bool,
    /// Above the line with 1, and below it with -1.
    pub raised: i8,
}

impl Bit {
    pub fn new(long: u32, font: FontId, color: Color32) -> Self {
        Self { long, font, color, ground: Color32::TRANSPARENT, under: false, struck: false, leaning: false, raised: 0 }
    }
}

/// Where the lines stand in the width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    /// At the side where they begin.
    #[default]
    Begin,
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// How wide the lines are, and whether longer ones go on in the next one.
    pub width: f32,
    pub wraps: bool,
    /// The height of a line, as a part of the size of the letters.
    pub lead: f32,
    pub rtl: bool,
    pub place: Place,
}

/// A line of the setting, by its letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub letters: Range<u32>,
    pub top: f32,
    pub bottom: f32,
    pub rtl: bool,
}

#[derive(Default)]
pub struct Laid {
    pub wide: f32,
    pub high: f32,
    pub rows: Vec<Row>,
    /// From where to where each letter goes, from left to right.
    pub spots: Vec<[f32; 2]>,
    pub pieces: Vec<(Pos2, Arc<Galley>)>,
}

fn is_right(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::R | BidiClass::AL)
}

/// Letters or figures that the text engine turns round.
fn is_turned(c: char) -> bool {
    is_right(c) || matches!(bidi_class(c), BidiClass::AN) || ('۰'..='۹').contains(&c)
}

/// Its first letter that has a direction is written from right to left.
pub fn begins_right(chars: impl IntoIterator<Item = char>) -> bool {
    chars.into_iter().map(bidi_class).find(|c| matches!(c, BidiClass::L | BidiClass::R | BidiClass::AL)).is_some_and(|c| c != BidiClass::L)
}

fn mirrored(c: char) -> char {
    const PAIRS: [(char, char); 6] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'), ('«', '»'), ('‹', '›')];
    PAIRS.iter().find_map(|p| if p.0 == c { Some(p.1) } else if p.1 == c { Some(p.0) } else { None }).unwrap_or(c)
}

/// It takes no room of its own.
fn is_mark(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::NSM | BidiClass::BN) || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Signs that only say in which direction something goes. No font has them.
fn is_silent(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// All letters of a line have the same height, so that smaller ones stand on the same ground.
fn format(bit: &Bit, (high, valign): (f32, Align)) -> TextFormat {
    let line = |on: bool| if on { Stroke::new(1.0, bit.color) } else { Stroke::NONE };
    TextFormat { font_id: bit.font.clone(), color: bit.color, background: bit.ground, underline: line(bit.under), strikethrough: line(bit.struck), italics: bit.leaning, line_height: Some(high), valign, ..Default::default() }
}

/// Letters that the engine gets as one, in the order in which it wants them.
struct Piece {
    text: String,
    /// The number of each letter of it.
    letters: Vec<u32>,
    /// The engine turns it round.
    turned: bool,
    bit: usize,
}

struct Setter<'a> {
    painter: &'a Painter,
    chars: &'a [char],
    bits: &'a [Bit],
    /// To which bit each letter belongs.
    of: Vec<u16>,
    way: Way,
    /// Of a line.
    high: f32,
    /// Of each bit, and on which side of the line, so that letters of all fonts stand on the same ground.
    highs: Vec<(f32, Align)>,
    out: Laid,
}

/// How far the ground of a font lies below its middle.
fn ground(painter: &Painter, font: &FontId) -> f32 {
    let galley = painter.layout_no_wrap("x".into(), font.clone(), Color32::WHITE);
    galley.rows.first().and_then(|r| r.glyphs.first()).map_or(0.0, |g| g.font_ascent - g.font_height / 2.0)
}

/// `bits` cover all letters. More than there are belong to the last.
pub fn set(painter: &Painter, chars: &[char], bits: &[Bit], way: Way) -> Laid {
    if bits.is_empty() {
        return Laid::default();
    }
    let mut of = Vec::with_capacity(chars.len());
    for (n, bit) in bits.iter().enumerate() {
        let left = chars.len() - of.len();
        of.extend(std::iter::repeat_n(n.min(u16::MAX as usize) as u16, left.min(bit.long as usize)));
    }
    of.resize(chars.len(), (bits.len() - 1).min(u16::MAX as usize) as u16);
    let high = (bits.iter().fold(1.0f32, |high, b| high.max(b.font.size)) * way.lead).round();
    let mut highs = vec![(high, Align::BOTTOM); bits.len()];
    if let Some(main) = bits.iter().reduce(|main, b| if b.font.size > main.font.size { b } else { main }).filter(|main| bits.iter().any(|b| b.font != main.font)) {
        let middle = ground(painter, &main.font);
        for (own, bit) in highs.iter_mut().zip(bits).filter(|b| b.1.font != main.font) {
            let lower = ground(painter, &bit.font) - middle;
            // A third of the letters higher or lower.
            let lower = lower + f32::from(bit.raised) * main.font.size * 0.33;
            *own = ((high - 2.0 * lower.abs()).max(1.0), if lower < 0.0 { Align::BOTTOM } else { Align::TOP });
        }
    }
    let mut setter = Setter { painter, chars, bits, of, way, high, highs, out: Laid { spots: vec![[0.0; 2]; chars.len()], ..Default::default() } };
    if way.rtl || chars.iter().any(|c| is_turned(*c) || is_silent(*c)) { setter.mixed() } else { setter.plain() }
    setter.out
}

impl Setter<'_> {
    fn section(&self, job: &mut LayoutJob, bit: usize, text: &str) {
        let start = job.text.len();
        job.text += text;
        job.sections.push(LayoutSection::new(start.into()..job.text.len().into(), format(&self.bits[bit], self.highs[bit])));
    }

    /// All from left to right: the engine does the lines too.
    fn plain(&mut self) {
        let mut job = LayoutJob::default();
        job.wrap.max_width = if self.way.wraps { self.way.width } else { f32::INFINITY };
        let mut from = 0;
        while from < self.chars.len() {
            let bit = self.of[from];
            let to = from + self.of[from..].iter().take_while(|b| **b == bit).count();
            let text: String = self.chars[from..to].iter().collect();
            self.section(&mut job, bit as usize, &text);
            from = to;
        }
        if job.sections.is_empty() {
            self.section(&mut job, 0, "");
        }
        let galley = self.painter.layout_job(job);
        let mut n = 0;
        let mut shifts = Vec::new();
        for row in &galley.rows {
            let from = n;
            for glyph in &row.glyphs {
                if let Some(spot) = self.out.spots.get_mut(n) {
                    let left = row.pos.x + glyph.pos.x;
                    *spot = [left, left + glyph.advance_width];
                }
                n += 1;
            }
            let to = n.min(self.chars.len());
            self.share(from.min(to)..to);
            let rect = row.rect();
            let shift = self.shift(rect.width(), false);
            shifts.push(shift);
            for spot in &mut self.out.spots[from.min(to)..to] {
                *spot = spot.map(|x| x + shift);
            }
            self.out.wide = self.out.wide.max(rect.width());
            self.out.rows.push(Row { letters: from as u32..to as u32, top: rect.top(), bottom: rect.bottom(), rtl: false });
            n += usize::from(row.ends_with_newline);
        }
        self.out.high = galley.size().y;
        if shifts.iter().all(|s| *s == 0.0) {
            self.out.pieces.push((Pos2::ZERO, galley));
        } else {
            let mut galley = Arc::unwrap_or_clone(galley);
            for (row, shift) in galley.rows.iter_mut().zip(shifts) {
                row.pos.x += shift;
            }
            self.out.pieces.push((Pos2::ZERO, Arc::new(galley)));
        }
    }

    /// Letters that were joined with the one before get a part of its room.
    fn share(&mut self, range: Range<usize>) {
        let spots = &mut self.out.spots;
        let mut from = range.start;
        while from < range.end {
            let mut to = from + 1;
            while to < range.end && spots[to][1] - spots[to][0] <= 0.0 && !is_mark(self.chars[to]) && self.chars[to] != '\t' {
                to += 1;
            }
            let [left, right] = spots[from];
            if to > from + 1 && right > left {
                let each = (right - left) / (to - from) as f32;
                for (n, spot) in spots[from..to].iter_mut().enumerate() {
                    *spot = [left + each * n as f32, left + each * (n + 1) as f32];
                }
            }
            from = to;
        }
    }

    fn shift(&self, wide: f32, rtl: bool) -> f32 {
        let left = if self.way.width.is_finite() { (self.way.width - wide).max(0.0) } else { 0.0 };
        match self.way.place {
            Place::Begin if rtl => left,
            Place::Begin | Place::Left => 0.0,
            Place::Middle => (left / 2.0).round(),
            Place::Right => left,
        }
    }

    fn galley(&self, text: &str, bit: usize) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        self.section(&mut job, bit, text);
        self.painter.layout_job(job)
    }

    /// How wide some letters of one look are.
    fn measure(&self, range: Range<usize>) -> f32 {
        let bit = self.of[range.start] as usize;
        let text: String = self.chars[range].iter().filter(|c| !is_silent(**c)).collect();
        if text.is_empty() { 0.0 } else { self.galley(&text, bit).size().x }
    }

    /// Lines, each of which may have both directions.
    fn mixed(&mut self) {
        let mut from = 0;
        let mut top = 0.0;
        loop {
            let to = from + self.chars[from..].iter().take_while(|c| **c != '\n').count();
            for line in self.lines(from..to) {
                top = self.line(from..to, line, top);
            }
            if to >= self.chars.len() {
                break;
            }
            from = to + 1;
        }
        self.out.high = top;
    }

    /// Where the lines of a paragraph begin and end, in the order in which they are read.
    fn lines(&self, all: Range<usize>) -> Vec<Range<usize>> {
        if !self.way.wraps {
            return vec![all];
        }
        let (mut lines, mut start, mut used, mut at) = (Vec::new(), all.start, 0.0, all.start);
        while at < all.end {
            // A word, and the spaces after it.
            let word = at + self.chars[at..all.end].iter().take_while(|c| **c != ' ').count();
            let end = word + self.chars[word..all.end].iter().take_while(|c| **c == ' ').count();
            let mut parts = Vec::new();
            let mut n = at;
            while n < word {
                let to = n + self.of[n..word].iter().take_while(|b| **b == self.of[n]).count();
                parts.push((n..to, self.measure(n..to)));
                n = to;
            }
            let wide: f32 = parts.iter().map(|p| p.1).sum();
            if used > 0.0 && used + wide > self.way.width + 0.5 {
                lines.push(start..at);
                (start, used) = (at, 0.0);
            }
            if wide > self.way.width + 0.5 {
                // Longer than a line: it is cut wherever that ends.
                let mut n = at;
                while n < word {
                    let one = self.measure(n..n + 1);
                    if used + one > self.way.width && n > start {
                        lines.push(start..n);
                        (start, used) = (n, 0.0);
                    }
                    used += one;
                    n += 1;
                }
            } else {
                used += wide;
            }
            if end > word {
                used += self.measure(word..word + 1) * (end - word) as f32;
            }
            at = end;
        }
        lines.push(start..all.end);
        lines
    }

    /// One line, from left to right.
    fn pieces(&self, all: &Range<usize>, line: &Range<usize>) -> Vec<Piece> {
        if line.is_empty() {
            return Vec::new();
        }
        let text: String = self.chars[all.clone()].iter().collect();
        // The byte at which each letter begins.
        let mut begins: Vec<usize> = text.char_indices().map(|c| c.0).collect();
        begins.push(text.len());
        let level = if self.way.rtl { Level::rtl() } else { Level::ltr() };
        let info = BidiInfo::new(&text, Some(level));
        let Some(paragraph) = info.paragraphs.first() else { return Vec::new() };
        let bytes = begins[line.start - all.start]..begins[line.end - all.start];
        let (levels, runs) = info.visual_runs(paragraph, bytes);
        let mut out = Vec::new();
        for run in runs {
            let letter = |byte: usize| all.start + begins.partition_point(|b| *b < byte);
            let (from, to) = (letter(run.start), letter(run.end));
            let rtl = levels.get(run.start).is_some_and(Level::is_rtl);
            let mut parts: Vec<Piece> = Vec::new();
            let mut n = from;
            while n < to {
                let kind = |n: usize| {
                    let c = self.chars[n];
                    // Marks belong to what they stand on.
                    (is_turned(c) || is_mark(c) && n > from && is_turned(self.chars[n - 1]), self.of[n])
                };
                let (own, begin) = (kind(n), n);
                n += 1;
                while n < to && (kind(n) == own || own.0 && is_mark(self.chars[n]) && self.of[n] == own.1) {
                    n += 1;
                }
                let turned = own.0;
                let mut letters: Vec<u32> = (begin as u32..n as u32).filter(|n| !is_silent(self.chars[*n as usize])).collect();
                // The engine turns figures round too, although they go from left to right.
                let back = turned != rtl;
                if back {
                    letters.reverse();
                }
                let text = letters.iter().map(|n| if rtl && !turned { mirrored(self.chars[*n as usize]) } else { self.chars[*n as usize] }).collect();
                parts.push(Piece { text, letters, turned, bit: own.1 as usize });
            }
            if rtl {
                parts.reverse();
            }
            out.extend(parts.into_iter().filter(|p| !p.letters.is_empty()));
        }
        out
    }

    fn line(&mut self, all: Range<usize>, line: Range<usize>, top: f32) -> f32 {
        let mut x = 0.0;
        let begun = self.out.pieces.len();
        let mut high = self.high;
        for piece in self.pieces(&all, &line) {
            let galley = self.galley(&piece.text, piece.bit);
            let glyphs = galley.rows.first().map(|r| &r.glyphs[..]).unwrap_or_default();
            if piece.turned {
                // From the right on. Letters that are missing there were joined with the one before.
                let mut shapes: Vec<_> = glyphs.iter().filter(|g| g.advance_width > 0.0).collect();
                shapes.sort_by(|a, b| b.pos.x.total_cmp(&a.pos.x));
                let mut next = 0;
                let mut groups: Vec<([f32; 2], Vec<u32>)> = Vec::new();
                for n in &piece.letters {
                    match shapes.get(next) {
                        Some(shape) if shape.chr == self.chars[*n as usize] || groups.is_empty() => {
                            groups.push(([x + shape.pos.x, x + shape.pos.x + shape.advance_width], vec![*n]));
                            next += 1;
                        }
                        _ => if let Some(last) = groups.last_mut() { last.1.push(*n) },
                    }
                }
                for ([left, right], letters) in groups {
                    let full = letters.iter().filter(|n| !is_mark(self.chars[**n as usize])).count().max(1);
                    let each = (right - left) / full as f32;
                    let mut at = right;
                    for n in letters {
                        let wide = if is_mark(self.chars[n as usize]) { 0.0 } else { each };
                        self.out.spots[n as usize] = [at - wide, at];
                        at -= wide;
                    }
                }
            } else {
                for (glyph, n) in glyphs.iter().zip(&piece.letters) {
                    self.out.spots[*n as usize] = [x + glyph.pos.x, x + glyph.pos.x + glyph.advance_width];
                }
            }
            high = high.max(galley.size().y);
            let wide = galley.size().x;
            let (own, valign) = self.highs[piece.bit];
            let lower = if valign == Align::BOTTOM { self.high - own } else { 0.0 };
            self.out.pieces.push((pos2(x, top + lower), galley));
            x += wide;
        }
        // Spaces at the end of a line take no room, as they would stand over its edge.
        let rtl = self.way.rtl;
        let blank = self.chars[line.clone()].iter().rev().take_while(|c| **c == ' ').count();
        let ends = &self.out.spots[line.end - blank..line.end];
        let over = if self.way.wraps && line.end < all.end { ends.iter().map(|s| s[1] - s[0]).sum::<f32>() } else { 0.0 };
        let shift = self.shift(x - over, rtl) - if rtl { over } else { 0.0 };
        if shift != 0.0 {
            for piece in &mut self.out.pieces[begun..] {
                piece.0.x += shift;
            }
            for spot in &mut self.out.spots[line.clone()] {
                *spot = spot.map(|x| x + shift);
            }
        }
        self.out.wide = self.out.wide.max(x - over);
        self.out.rows.push(Row { letters: line.start as u32..line.end as u32, top, bottom: top + high, rtl });
        top + high
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, RawInput};

    fn laid(text: &str, width: f32, rtl: bool, bits: &[(u32, f32)]) -> (Vec<char>, Laid) {
        let ctx = Context::default();
        crate::ui::install(&ctx, false);
        let chars: Vec<char> = text.chars().collect();
        let mut out = None;
        for _ in 0..2 {
            let mut one = ctx.run_ui(RawInput::default(), |ui| {
                let bits: Vec<Bit> = bits.iter().map(|(long, size)| Bit::new(*long, FontId::proportional(*size), Color32::RED)).collect();
                out = Some(set(ui.painter(), &chars, &bits, Way { width, wraps: width.is_finite(), lead: 1.4, rtl, place: Place::Begin }));
            });
            one.textures_delta.clear();
        }
        (chars, out.unwrap())
    }

    /// The letters of a line as they stand, from left to right.
    fn seen(chars: &[char], laid: &Laid, row: usize) -> String {
        let mut all: Vec<usize> = laid.rows[row].letters.clone().map(|n| n as usize).collect();
        all.sort_by(|a, b| laid.spots[*a][0].total_cmp(&laid.spots[*b][0]));
        all.into_iter().map(|n| chars[n]).collect()
    }

    #[test]
    fn each_letter_stands_where_it_is_drawn() {
        let one = [(99, 14.0)];
        let (chars, l) = laid("some words", f32::INFINITY, false, &one);
        assert_eq!((seen(&chars, &l, 0), l.pieces.len(), l.rows.len()), ("some words".into(), 1, 1));
        let (chars, l) = laid("سلام دنیا", f32::INFINITY, true, &one);
        assert_eq!(seen(&chars, &l, 0), "ایند مالس");
        assert!(l.spots.iter().all(|s| s[1] > s[0]), "joined letters share the room: {:?}", l.spots);
        let (chars, l) = laid("کارت RTX 30 (خوب) است ۱۲۳.", f32::INFINITY, true, &one);
        assert_eq!(seen(&chars, &l, 0), ".۱۲۳ تسا )بوخ( RTX 30 تراک");
        // The same words in a line of the other direction.
        let (chars, l) = laid("a = \"سلام دنیا\"; // b", f32::INFINITY, false, &[(4, 14.0), (11, 14.0), (99, 14.0)]);
        assert_eq!(seen(&chars, &l, 0), "a = \"ایند مالس\"; // b");
        let mut all: Vec<[f32; 2]> = l.spots.clone();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        assert!(all.windows(2).all(|w| w[1][0] >= w[0][1] - 1.1), "none lies over another: {all:?}");
    }

    #[test]
    fn lines_break_between_words_and_begin_at_their_side() {
        for (text, rtl) in [("one two three four five", false), ("یک دو سه چهار پنج شش", true)] {
            let (chars, l) = laid(text, 60.0, rtl, &[(99, 14.0)]);
            assert!(l.rows.len() > 1);
            assert_eq!(l.rows.iter().flat_map(|r| &chars[r.letters.start as usize..r.letters.end as usize]).collect::<String>(), text);
            for row in &l.rows {
                let spots: Vec<_> = row.letters.clone().filter(|n| chars[*n as usize] != ' ').map(|n| l.spots[n as usize]).collect();
                let (left, right) = (spots.iter().map(|s| s[0]).fold(f32::MAX, f32::min), spots.iter().map(|s| s[1]).fold(0.0, f32::max));
                assert!(left > -0.6 && right < 60.6 && if rtl { right > 59.0 } else { left < 1.0 }, "{left} {right}");
            }
            assert!(l.rows.windows(2).all(|w| w[0].bottom <= w[1].top + 0.1));
        }
        // One word that is longer than a line.
        let (_, l) = laid(&"سلام".repeat(20), 60.0, true, &[(99, 14.0)]);
        assert!(l.rows.len() > 5 && l.wide < 75.0, "{} {}", l.rows.len(), l.wide);
        let (_, l) = laid("a\n\nسلام\n", f32::INFINITY, false, &[(99, 14.0)]);
        assert_eq!(l.rows.iter().map(|r| r.letters.clone()).collect::<Vec<_>>(), [0..1, 2..2, 3..7, 8..8]);
        let (_, l) = laid("a\n\nb\n", f32::INFINITY, false, &[(99, 14.0)]);
        assert_eq!(l.rows.iter().map(|r| r.letters.clone()).collect::<Vec<_>>(), [0..1, 2..2, 3..4, 5..5]);
        assert_eq!(laid("", 60.0, false, &[(0, 14.0)]).1.rows.len(), 1);
        assert_eq!(laid("", 60.0, true, &[(0, 14.0)]).1.rows.len(), 1);
    }
}
