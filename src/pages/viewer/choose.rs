//! The text of a page as it can be chosen, copied and found. Letters are counted in the order in which they are read,
//! and places are shares of the page.

use crate::viewer::pdf::Link;
use crate::viewer::pdf::letters::Line;
use crate::viewer::worker::Page;
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use unicode_bidi::{BidiClass, bidi_class};

/// What is written on a page.
#[derive(Default)]
pub struct Written {
    pub chars: Vec<char>,
    at: Vec<[u16; 4]>,
    lines: Vec<Line>,
    pub links: Vec<Link>,
}

/// Between two letters: the page, and how many letters are before it.
pub type Caret = (u32, u32);

impl From<Page> for Written {
    fn from(page: Page) -> Self {
        Self { chars: page.letters.text.chars().collect(), at: page.letters.at, lines: page.letters.lines, links: page.links }
    }
}

fn is_mark(c: char) -> bool {
    bidi_class(c) == BidiClass::NSM || c == '\u{200C}'
}

impl Written {
    /// Places are shares of the whole, as in a page.
    pub fn new(chars: Vec<char>, at: Vec<[u16; 4]>, lines: Vec<Line>, links: Vec<Link>) -> Self {
        Self { chars, at, lines, links }
    }

    /// Only to look for words in it.
    pub fn plain(chars: Vec<char>) -> Self {
        Self { chars, ..Self::default() }
    }

    pub fn len(&self) -> u32 {
        self.chars.len() as u32
    }

    fn rect(&self, n: u32) -> Rect {
        let [left, top, right, bottom] = self.at[n as usize].map(|n| f32::from(n) / 65535.0);
        Rect::from_min_max(pos2(left, top), pos2(right, bottom))
    }

    fn around(&self, line: &Line) -> Rect {
        (line.from..line.to).map(|n| self.rect(n)).fold(Rect::NOTHING, |all, r| all.union(r))
    }

    /// The next letter of it stands more to the right, or further down when the line does.
    fn goes_on(&self, line: &Line) -> bool {
        let at = |n: u32| {
            let c = self.rect(n).center();
            if line.upright { c.y } else { c.x }
        };
        if line.to - line.from < 2 { !line.rtl } else { at(line.to - 1) > at(line.from) }
    }

    /// The place between two letters that is the nearest one. `size` is that of the page, as shares are not as long in
    /// both directions.
    pub fn near(&self, at: Pos2, size: Vec2) -> Option<u32> {
        let far = |line: &Line| {
            let r = self.around(line);
            let (x, y) = ((r.left() - at.x).max(at.x - r.right()).max(0.0) * size.x, (r.top() - at.y).max(at.y - r.bottom()).max(0.0) * size.y);
            let (along, across, high) = if line.upright { (y, x, r.width() * size.x) } else { (x, y, r.height() * size.y) };
            // Beside a line somebody means that line, and not the next one that begins under the pointer.
            if across <= high * 0.15 { (0, along) } else { (1, along * 0.1 + across) }
        };
        let nearer = |a: &(i32, f32), b: &(i32, f32)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1));
        let line = self.lines.iter().min_by(|a, b| nearer(&far(a), &far(b)))?;
        let along = |p: Pos2| if line.upright { p.y } else { p.x };
        let to_letter = |n: &u32| {
            let r = self.rect(*n);
            (along(r.min) - along(at)).max(along(at) - along(r.max)).max(0.0)
        };
        let n = (line.from..line.to).filter(|n| !is_mark(self.chars[*n as usize])).min_by(|a, b| to_letter(a).total_cmp(&to_letter(b)))?;
        // Words of the other direction in the line go the other way.
        let right = match bidi_class(self.chars[n as usize]) {
            BidiClass::R | BidiClass::AL => true,
            BidiClass::L | BidiClass::EN | BidiClass::AN => false,
            _ => line.rtl,
        };
        let on = self.goes_on(line) == (right == line.rtl);
        let after = (along(at) > along(self.rect(n).center())) == on;
        let mut place = n + u32::from(after);
        // Marks stay with their letter.
        while after && place < line.to && is_mark(self.chars[place as usize]) {
            place += 1;
        }
        Some(place)
    }

    /// Something is written where the pointer is.
    pub fn is_over(&self, at: Pos2) -> bool {
        self.lines.iter().any(|l| self.around(l).contains(at))
    }

    pub fn word(&self, n: u32) -> (u32, u32) {
        let part = |n: u32| self.chars.get(n as usize).is_some_and(|c| c.is_alphanumeric() || is_mark(*c) || matches!(c, '_' | '\''));
        // Between a word and a space the word is meant.
        let n = if !part(n) && n > 0 && part(n - 1) { n - 1 } else { n };
        if !part(n) {
            return (n.min(self.len()), (n + 1).min(self.len()));
        }
        let from = (0..n).rev().take_while(|n| part(*n)).last().unwrap_or(n);
        let to = (n..self.len()).take_while(|n| part(*n)).last().unwrap_or(n) + 1;
        (from, to)
    }

    pub fn line(&self, n: u32) -> (u32, u32) {
        self.lines.iter().find(|l| (l.from..=l.to).contains(&n)).map_or((n, n), |l| (l.from, l.to))
    }

    pub fn text(&self, from: u32, to: u32) -> String {
        let to = to.min(self.len()) as usize;
        self.chars[(from as usize).min(to)..to].iter().collect()
    }

    /// The fields behind some letters.
    pub fn fields(&self, from: u32, to: u32) -> Vec<Rect> {
        let mut all: Vec<Rect> = Vec::new();
        let first = self.lines.partition_point(|l| l.to <= from);
        for line in self.lines[first..].iter().take_while(|l| l.from < to) {
            let around = self.around(line);
            let begun = all.len();
            for n in from.max(line.from)..to.min(line.to) {
                let r = self.rect(n);
                // As high as the line, so that small letters in it make no steps.
                let r = if line.upright { Rect::from_x_y_ranges(around.x_range(), r.y_range()) } else { Rect::from_x_y_ranges(r.x_range(), around.y_range()) };
                let beside = |last: &Rect| {
                    let near = |a: f32, b: f32| (a - b).abs() < 0.004;
                    if line.upright { near(last.bottom(), r.top()) || near(r.bottom(), last.top()) } else { near(last.right(), r.left()) || near(r.right(), last.left()) }
                };
                match all[begun..].last_mut() {
                    Some(last) if last.intersects(r) || beside(last) => *last = last.union(r),
                    _ => all.push(r),
                }
            }
        }
        all
    }
}

/// Quarters of a turn to the right, between a place on the page and one on the screen.
pub fn turned(at: Pos2, turns: u8) -> Pos2 {
    match turns % 4 {
        1 => pos2(1.0 - at.y, at.x),
        2 => pos2(1.0 - at.x, 1.0 - at.y),
        3 => pos2(at.y, 1.0 - at.x),
        _ => at,
    }
}

pub fn turned_size(size: Vec2, turns: u8) -> Vec2 {
    if turns % 2 == 1 { vec2(size.y, size.x) } else { size }
}

/// An address that may be opened, or nothing for all that would start a program.
pub fn address(link: &str) -> Option<String> {
    let link = link.trim();
    let small = link.to_ascii_lowercase();
    let whole = if small.starts_with("www.") { format!("https://{link}") } else { link.to_owned() };
    let small = whole.to_ascii_lowercase();
    let good = ["https://", "http://", "mailto:"].iter().any(|s| small.strip_prefix(s).is_some_and(|rest| !rest.is_empty()));
    let odd = |c: char| c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    (good && !whole.contains(odd)).then_some(whole)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::viewer::pdf::letters::Letters;

    /// Lines of letters, each of them a hundredth of the page wide and a tenth high.
    pub fn written(lines: &[(&str, bool)]) -> Written {
        let mut letters = Letters::default();
        for (row, (text, rtl)) in lines.iter().enumerate() {
            if row > 0 {
                letters.text.push('\n');
                letters.at.push([0; 4]);
            }
            let from = letters.at.len() as u32;
            for (n, c) in text.chars().enumerate() {
                let left = if *rtl { 0.9 - n as f32 * 0.01 } else { 0.1 + n as f32 * 0.01 };
                let top = 0.1 + row as f32 * 0.1;
                letters.text.push(c);
                letters.at.push([left, top, left + 0.01, top + 0.08].map(|n| (n * 65535.0) as u16));
            }
            letters.lines.push(Line { from, to: letters.at.len() as u32, rtl: *rtl, upright: false });
        }
        Written::from(Page { letters, links: Vec::new() })
    }

    #[test]
    fn a_place_is_found_between_letters() {
        let page = written(&[("one two", false), ("سلام دنیا", true)]);
        let size = vec2(600.0, 800.0);
        let near = |x: f32, y: f32| page.near(pos2(x, y), size).unwrap();
        assert_eq!((near(0.112, 0.15), near(0.118, 0.15)), (1, 2));
        assert_eq!((near(0.0, 0.0), near(0.9, 0.14)), (0, 7), "beside it, the ends of the line");
        // The first letter of the second line is its right one.
        assert_eq!((near(0.909, 0.25), near(0.901, 0.25), near(0.0, 0.9)), (8, 9, 17));
        assert_eq!(page.word(5), (4, 7));
        assert_eq!(page.word(7), (4, 7), "at the end of a word");
        assert_eq!(page.text(8, 12), "سلام");
        assert_eq!(page.line(10), (8, 17));
        assert!(page.is_over(pos2(0.12, 0.15)) && !page.is_over(pos2(0.5, 0.15)));
        let fields = page.fields(4, 10);
        assert_eq!(fields.len(), 2, "one in each line: {fields:?}");
        assert!((fields[0].left() - 0.14).abs() < 0.001 && (fields[1].right() - 0.91).abs() < 0.001, "{fields:?}");
        assert_eq!(Written::default().near(pos2(0.5, 0.5), size), None);
    }

    #[test]
    fn only_addresses_are_opened() {
        assert_eq!(address(" www.example.org/a").as_deref(), Some("https://www.example.org/a"));
        assert_eq!(address("HTTP://example.org").as_deref(), Some("HTTP://example.org"));
        assert!(address("mailto:someone@example.org").is_some());
        for bad in ["file:///C:/Windows/system32/calc.exe", "calc.exe", "javascript:alert(1)", "ms-settings:display", "https://", "https://a.org/\" & calc", "https://a.org/\nb", "\\\\server\\share"] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_page_is_turned() {
        let corner = pos2(0.1, 0.2);
        assert_eq!(turned(corner, 1), pos2(0.8, 0.1));
        for turns in 0..4 {
            let back = turned(turned(corner, turns), 4 - turns);
            assert!((back - corner).length() < 0.0001);
        }
    }
}
