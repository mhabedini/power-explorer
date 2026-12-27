//! PPT, as PowerPoint wrote it before 2007: the text of each slide, with its title and the notes of the speaker. The file is
//! a long row of records, and the newest version of each slide is found by a list at its end.

use super::make::Maker;
use super::old::{Old, four, two};
use super::{About, Office, Parts, Sort};
use crate::viewer::page::{Look, Named, Side, Sign, What, Words};
use crate::viewer::{Result, Trouble};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Groups may lie in groups, but not without end.
const DEEPEST: usize = 40;

#[derive(Clone)]
struct Record {
    kind: u16,
    /// Which one it is of several.
    which: u16,
    body: Range<usize>,
}

/// Some text, as it stands in one frame.
#[derive(Clone, Default)]
struct Text {
    /// 0 and 6 are titles, 2 are notes, and the others are the text below or beside them.
    kind: u32,
    letters: Vec<u16>,
    looks: Range<usize>,
    /// From where to where, and the number of the link.
    links: Vec<(usize, usize, u32)>,
}

/// One slide in the list of them.
#[derive(Default)]
struct Listed {
    at: u32,
    id: u32,
    texts: Vec<Text>,
}

#[derive(Clone, Default)]
struct Line {
    step: u8,
    dot: Option<bool>,
    side: u16,
    from_right: bool,
}

struct Show {
    data: Vec<u8>,
    /// Where each part begins, by its number.
    parts: HashMap<u32, usize>,
    /// Where the links lead, by their number.
    links: HashMap<u32, String>,
    maker: Maker,
}

pub fn read(old: &mut Old) -> Result<Office> {
    const LOCKED: u32 = 0xF3D1_C4DF;
    let user = old.part("Current User").unwrap_or_default();
    if four(&user, 12) == Some(LOCKED) {
        return Err(Trouble::Locked);
    }
    let data = old.part("PowerPoint Document").ok_or(Trouble::Damaged)?;
    let (title, author) = old.title();
    let mut about = About { sort: Sort::Slides, format: "PPT".into(), title, author, ..Default::default() };
    let mut show = Show { data, parts: HashMap::new(), links: HashMap::new(), maker: Maker::default() };
    let main = show.find(four(&user, 16).unwrap_or(0) as usize)?;
    about.slides = show.all(main);
    Ok(Office::Page(show.maker.page, Parts::default(), about))
}

impl Show {
    fn record(&self, at: usize) -> Option<Record> {
        let first = two(&self.data, at)?;
        let long = four(&self.data, at + 4)? as usize;
        // The last one of a file that was cut has less than it says.
        Some(Record { kind: two(&self.data, at + 2)?, which: first >> 4, body: at + 8..(at + 8).saturating_add(long).min(self.data.len()) })
    }

    fn inside(&self, all: &Range<usize>) -> Vec<Record> {
        let mut out = Vec::new();
        let mut at = all.start;
        while at + 8 <= all.end {
            let Some(one) = self.record(at) else { break };
            at = one.body.end;
            out.push(Record { body: one.body.start..one.body.end.min(all.end), ..one });
        }
        out
    }

    fn body(&self, record: &Record) -> &[u8] {
        &self.data[record.body.clone()]
    }

    /// The part with all the others. Each time the file is saved, a list of what has changed is put behind it.
    fn find(&mut self, mut edit: usize) -> Result<Range<usize>> {
        let mut main = None;
        let mut seen = HashSet::new();
        while let Some(record) = self.record(edit).filter(|r| r.kind == 0x0FF5 && seen.insert(edit)) {
            let body = self.body(&record);
            if body.len() >= 32 {
                return Err(Trouble::Locked);
            }
            let (Some(before), Some(list), Some(first)) = (four(body, 8), four(body, 12), four(body, 16)) else { break };
            main = main.or(Some(first));
            if let Some(list) = self.record(list as usize).filter(|r| r.kind == 0x1772) {
                let mut at = list.body.start;
                while let Some(head) = four(&self.data, at).filter(|_| at < list.body.end) {
                    at += 4;
                    for n in 0..head >> 20 {
                        let Some(place) = four(&self.data, at) else { break };
                        self.parts.entry((head & 0xF_FFFF) + n).or_insert(place as usize);
                        at += 4;
                    }
                }
            }
            edit = before as usize;
        }
        let known = main.and_then(|id| self.parts.get(&id)).and_then(|at| self.record(*at)).filter(|r| r.kind == 0x03E8);
        // Without the list, the last of these in the file is the newest.
        let known = known.or_else(|| self.inside(&(0..self.data.len())).into_iter().rfind(|r| r.kind == 0x03E8));
        known.map(|r| r.body).ok_or(Trouble::Damaged)
    }

    /// Gives how many slides there are.
    fn all(&mut self, main: Range<usize>) -> u32 {
        let (mut slides, mut notes) = (Vec::new(), Vec::new());
        for record in self.inside(&main) {
            match (record.kind, record.which) {
                (0x0FF0, 0) => slides = self.listed(&record.body),
                (0x0FF0, 2) => notes = self.listed(&record.body),
                (0x0409, _) => self.leads(&record.body),
                _ => {}
            }
        }
        let count = slides.len() as u32;
        for (n, slide) in slides.into_iter().enumerate() {
            if self.maker.is_full() {
                break;
            }
            self.slide(n as u32 + 1, slide, &notes);
        }
        count
    }

    fn leads(&mut self, all: &Range<usize>) {
        for link in self.inside(all).into_iter().filter(|r| r.kind == 0x0FD7) {
            let parts = self.inside(&link.body);
            let id = parts.iter().find(|r| r.kind == 0x0FD3).and_then(|r| four(self.body(r), 0));
            let to = parts.iter().find(|r| r.kind == 0x0FBA && r.which == 1).map(|r| encoding_rs::UTF_16LE.decode_without_bom_handling(self.body(r)).0.into_owned());
            if let (Some(id), Some(to)) = (id, to.filter(|t| t.contains(':'))) {
                self.links.insert(id, to);
            }
        }
    }

    fn listed(&self, all: &Range<usize>) -> Vec<Listed> {
        let mut out: Vec<Listed> = Vec::new();
        let mut some = Vec::new();
        for record in self.inside(all) {
            if record.kind == 0x03F3 {
                if let Some(last) = out.last_mut() {
                    last.texts = self.texts(&std::mem::take(&mut some), &[]);
                }
                let body = self.body(&record);
                out.push(Listed { at: four(body, 0).unwrap_or(0), id: four(body, 12).unwrap_or(0), texts: Vec::new() });
            } else {
                some.push(record);
            }
        }
        if let Some(last) = out.last_mut() {
            last.texts = self.texts(&some, &[]);
        }
        out
    }

    /// `listed` are those in the list of the slides, as a frame may only name one of them.
    fn texts(&self, all: &[Record], listed: &[Text]) -> Vec<Text> {
        let mut out: Vec<Text> = Vec::new();
        let mut link = None;
        for record in all {
            let body = self.body(record);
            match record.kind {
                0x0F9F => out.push(Text { kind: four(body, 0).unwrap_or(4), ..Default::default() }),
                0x0F9E => out.extend(four(body, 0).and_then(|n| listed.get(n as usize)).cloned()),
                0x0FF2 => link = self.inside(&record.body).iter().find(|r| r.kind == 0x0FF3).and_then(|r| four(self.body(r), 4)),
                kind => {
                    let Some(last) = out.last_mut() else { continue };
                    match kind {
                        0x0FA0 => last.letters = body.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect(),
                        0x0FA8 => last.letters = body.iter().map(|b| u16::from(*b)).collect(),
                        0x0FA1 => last.looks = record.body.clone(),
                        0x0FDF => if let (Some(from), Some(to), Some(link)) = (four(body, 0), four(body, 4), link.take()) {
                            last.links.push((from as usize, to as usize, link));
                        },
                        _ => {}
                    }
                }
            }
        }
        out
    }

    /// The text of all frames, in their order.
    fn frames(&self, all: &Range<usize>, listed: &[Text], out: &mut Vec<Text>, depth: usize) {
        for record in self.inside(all) {
            match record.kind {
                0x040C | 0xF002 | 0xF003 if depth < DEEPEST => self.frames(&record.body, listed, out, depth + 1),
                0xF004 => {
                    let parts = self.inside(&record.body);
                    let place = parts.iter().find(|r| r.kind == 0xF011).and_then(|r| self.inside(&r.body).into_iter().find(|r| r.kind == 0x0BC3)).and_then(|r| self.body(&r).get(4).copied());
                    // The date, the number and the lines at the edges are the same on each slide.
                    if !place.is_some_and(|p| (7..=10).contains(&p)) {
                        for text in parts.iter().filter(|r| r.kind == 0xF00D) {
                            out.extend(self.texts(&self.inside(&text.body), listed));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn part(&self, id: u32, kind: u16) -> Option<Record> {
        self.record(*self.parts.get(&id)?).filter(|r| r.kind == kind)
    }

    fn slide(&mut self, number: u32, listed: Listed, notes: &[Listed]) {
        self.maker.place(&format!("slide-{number}"));
        let mut texts = Vec::new();
        let (mut hidden, mut noted) = (false, None);
        match self.part(listed.at, 0x03EE) {
            Some(slide) => {
                for record in self.inside(&slide.body) {
                    match record.kind {
                        0x03F9 => hidden = two(self.body(&record), 10).is_some_and(|f| f & 4 != 0),
                        0x03EF => noted = four(self.body(&record), 16).filter(|n| *n != 0),
                        _ => {}
                    }
                }
                self.frames(&slide.body, &listed.texts, &mut texts, 0);
            }
            None => texts = listed.texts,
        }
        let title = texts.iter().position(|t| matches!(t.kind, 0 | 6)).map(|n| texts.remove(n));
        let mut words = Words::default();
        for (line, _) in title.map(|t| self.lines(&t)).unwrap_or_default() {
            if !words.is_blank() {
                words.add(" ", Look::default());
            }
            words.join(&line);
        }
        words.text = words.text.replace('\n', " ");
        self.maker.put(What::Slide(number, hidden, words.trimmed()), 0, None, Side::Begin);
        for text in &texts {
            self.text(text);
        }
        let said = noted.and_then(|id| notes.iter().find(|n| n.id == id)).and_then(|n| self.part(n.at, 0x03F0));
        let mut texts = Vec::new();
        if let Some(said) = said {
            self.frames(&said.body, &[], &mut texts, 0);
        }
        texts.retain(|t| t.kind == 2 && t.letters.iter().any(|c| *c > 0x20));
        if !texts.is_empty() {
            self.maker.quoted = 1;
            self.maker.put(What::Named(Named::Notes), 0, None, Side::Begin);
            texts.iter().for_each(|t| self.text(t));
            self.maker.quoted = 0;
        }
    }

    fn text(&mut self, text: &Text) {
        for (words, line) in self.lines(text) {
            let words = words.trimmed();
            if words.is_blank() {
                continue;
            }
            // The text of a slide has dots unless it says that it has none.
            let sign = line.dot.unwrap_or(matches!(text.kind, 1 | 7 | 8)).then_some(Sign::Dot);
            let side = match line.side {
                1 => Side::Middle,
                2 if !line.from_right => Side::End,
                _ => Side::Begin,
            };
            self.maker.put(What::Words(words), line.step + u8::from(sign.is_some()), sign, side);
        }
    }

    /// Its paragraphs, each with its looks.
    fn lines(&mut self, text: &Text) -> Vec<(Words, Line)> {
        let (lies, looks) = looks(&self.data[text.looks.clone()], text.letters.len());
        let mut out = Vec::new();
        let mut from = 0;
        let (mut lie, mut look, mut link) = (0, 0, 0);
        let mut links = text.links.clone();
        links.sort_unstable();
        for line in text.letters.split(|c| *c == 0x0D) {
            let end = from + line.len();
            let mut words = Words::default();
            let mut at = from;
            while lies.get(lie).is_some_and(|l| l.0 <= from) {
                lie += 1;
            }
            while at < end {
                while looks.get(look).is_some_and(|l| l.0 <= at) {
                    look += 1;
                }
                while links.get(link).is_some_and(|l| l.1 <= at) {
                    link += 1;
                }
                let mut one = looks.get(look).map(|l| l.1).unwrap_or_default();
                let mut next = looks.get(look).map_or(end, |l| l.0.min(end));
                if let Some((first, last, to)) = links.get(link) {
                    if at < *first {
                        next = next.min(*first);
                    } else {
                        next = next.min(*last);
                        one.link = self.links.get(to).cloned().map(|to| self.maker.link(&to));
                    }
                }
                let some = String::from_utf16_lossy(&text.letters[at..next]).replace('\u{B}', "\n").replace('\t', "\u{2003}");
                let some: String = some.chars().filter(|c| *c >= ' ' || *c == '\n').collect();
                words.add(&some, one);
                at = next;
            }
            out.push((words, lies.get(lie).map(|l| l.1.clone()).unwrap_or_default()));
            from = end + 1;
        }
        out
    }
}

/// How the paragraphs lie and how the letters look, each with the place where that ends.
fn looks(bytes: &[u8], long: usize) -> (Vec<(usize, Line)>, Vec<(usize, Look)>) {
    let (mut lies, mut looks) = (Vec::new(), Vec::new());
    let mut at = 0;
    let mut end = 0;
    let read = || -> Option<()> {
        // One more than there are letters, for the end of the last paragraph.
        while end <= long {
            end += (four(bytes, at)? as usize).max(1);
            let mut line = Line { step: two(bytes, at + 4)?.min(8) as u8, ..Default::default() };
            let mask = four(bytes, at + 6)?;
            at += 10;
            let mut next = |bits: u32, size: usize| {
                let here = at;
                (mask & bits != 0).then(|| { at += size; here })
            };
            if let Some(at) = next(0xF, 2) {
                line.dot = (mask & 1 != 0).then_some(two(bytes, at)? & 1 != 0);
            }
            next(1 << 7, 2);
            next(1 << 4, 2);
            next(1 << 6, 2);
            next(1 << 5, 4);
            line.side = next(1 << 11, 2).and_then(|at| two(bytes, at)).unwrap_or(0);
            for bit in [12, 13, 14, 8, 10, 15] {
                next(1 << bit, 2);
            }
            if let Some(from) = next(1 << 20, 2) {
                at = from + 2 + usize::from(two(bytes, from)?) * 4;
            }
            let mut next = |bits: u32, size: usize| {
                let here = at;
                (mask & bits != 0).then(|| { at += size; here })
            };
            next(1 << 16, 2);
            next(7 << 17, 2);
            line.from_right = next(1 << 21, 2).and_then(|at| two(bytes, at)) == Some(1);
            lies.push((end, line));
        }
        end = 0;
        while end <= long {
            end += (four(bytes, at)? as usize).max(1);
            let mask = four(bytes, at + 4)?;
            at += 8;
            let mut next = |bits: u32, size: usize| {
                let here = at;
                (mask & bits != 0).then(|| { at += size; here })
            };
            let mut look = Look::default();
            if let Some(flags) = next(0x3EB7, 2).and_then(|at| two(bytes, at)) {
                (look.strong, look.leaning, look.under) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
            }
            for bit in [16, 21, 22, 23, 17] {
                next(1 << bit, 2);
            }
            // Colours of the design go with its ground, which is not here.
            look.color = next(1 << 18, 4).and_then(|at| bytes.get(at..at + 4)).filter(|c| c[3] == 0xFE).map(|c| [c[0], c[1], c[2]]);
            look.raised = next(1 << 19, 2).and_then(|at| two(bytes, at)).map_or(0, |n| (n as i16).signum() as i8);
            looks.push((end, look));
        }
        Some(())
    };
    let mut read = read;
    let _ = read();
    (lies, looks)
}
