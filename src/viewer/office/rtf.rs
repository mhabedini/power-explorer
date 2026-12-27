//! RTF, which nearly every program for letters can write. It is one row of words with a stroke before them, and groups.

use super::make::{Cell, Maker, cell};
use super::word::is_for_code;
use super::{About, Sort};
use crate::viewer::page::{Block, Look, Page, Shown, Side, Sign, What, Words};
use encoding_rs::Encoding;
use std::collections::HashMap;

/// Groups may lie in one another, but not without end.
const DEEPEST: usize = 500;
const PICTURES: usize = 256 << 20;

/// Where the text goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum To {
    #[default]
    Page,
    Nowhere,
    Fonts,
    Colors,
    Styles,
    Title,
    Author,
    /// What a field does, such as leading somewhere.
    Field,
    Mark,
    /// The sign before a part of a list, as text.
    Sign,
    Picture,
}

#[derive(Clone, Copy, Debug)]
struct State {
    to: To,
    look: Look,
    /// Letters from right to left have some looks of their own.
    strong: [bool; 2],
    leaning: [bool; 2],
    size: [f32; 2],
    right: bool,
    hidden: bool,
    large: bool,
    font: i32,
    /// So many signs after a letter stand for the same letter in older programs.
    skips: usize,
    side: Side,
    level: u8,
    style: i32,
    in_table: bool,
}

struct Picture {
    bytes: Vec<u8>,
    half: Option<u8>,
    ending: &'static str,
    size: [f32; 2],
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    now: State,
    groups: Vec<State>,
    maker: Maker,
    words: Words,
    /// Bytes that are not letters yet, as some letters have two.
    raw: Vec<u8>,
    skip: usize,
    coding: &'static Encoding,
    fonts: HashMap<i32, (&'static Encoding, bool)>,
    text: String,
    colors: Vec<Option<[u8; 3]>>,
    color: [Option<u8>; 3],
    levels: HashMap<i32, u8>,
    sign: String,
    fields: Vec<(usize, Option<u32>)>,
    picture: Option<Picture>,
    shown: Vec<Shown>,
    loose: HashMap<String, Vec<u8>>,
    many: usize,
    usual: f32,
    /// The table so far, and the cells of this row, with those that are one with others.
    rows: Vec<Vec<Cell>>,
    cells: Vec<Cell>,
    cell: Vec<Block>,
    joins: Vec<(bool, bool)>,
    join: (bool, bool),
    head: bool,
    notes: Vec<(String, Vec<Block>)>,
    /// What waits while a note is read.
    kept: Vec<(usize, Words, Vec<Block>, bool)>,
    about: About,
}

pub fn read(bytes: &[u8]) -> ((Page, About), HashMap<String, Vec<u8>>) {
    let now = State { to: To::Page, look: Look::default(), strong: [false; 2], leaning: [false; 2], size: [12.0; 2], right: false, hidden: false, large: false, font: -1, skips: 1, side: Side::Begin, level: 9, style: 0, in_table: false };
    let mut reader = Reader {
        bytes, at: 0, now, groups: Vec::new(), maker: Maker::default(), words: Words::default(), raw: Vec::new(), skip: 0, coding: encoding_rs::WINDOWS_1252,
        fonts: HashMap::new(), text: String::new(), colors: Vec::new(), color: [None; 3], levels: HashMap::new(), sign: String::new(), fields: Vec::new(), picture: None,
        shown: Vec::new(), loose: HashMap::new(), many: 0, usual: usual(bytes), rows: Vec::new(), cells: Vec::new(), cell: Vec::new(), joins: Vec::new(), join: (false, false),
        head: false, notes: Vec::new(), kept: Vec::new(), about: About { sort: Sort::Words, format: "RTF".into(), ..Default::default() },
    };
    reader.all();
    let notes = std::mem::take(&mut reader.notes);
    reader.maker.notes(notes);
    ((reader.maker.page, reader.about), reader.loose)
}

/// The size that most letters have, as the file does not say which one is the usual.
fn usual(bytes: &[u8]) -> f32 {
    let mut sizes: HashMap<u32, usize> = HashMap::new();
    let mut last: Option<(u32, usize)> = None;
    for n in memchr::memmem::find_iter(bytes, b"\\fs").chain([bytes.len()]) {
        if let Some((size, from)) = last {
            *sizes.entry(size).or_default() += n - from;
        }
        let digits: String = bytes.get(n + 3..).unwrap_or_default().iter().take(4).map_while(|b| b.is_ascii_digit().then_some(*b as char)).collect();
        last = digits.parse().ok().map(|size| (size, n));
    }
    sizes.into_iter().filter(|s| (8..200).contains(&s.0)).max_by_key(|s| (s.1, s.0)).map_or(12.0, |s| s.0 as f32 / 2.0)
}

/// The letters of a font, by the number that Windows gave to these.
pub fn of_charset(n: i32) -> Option<&'static Encoding> {
    Some(match n {
        0 => encoding_rs::WINDOWS_1252,
        128 => encoding_rs::SHIFT_JIS,
        129 | 130 => encoding_rs::EUC_KR,
        134 => encoding_rs::GBK,
        136 => encoding_rs::BIG5,
        161 => encoding_rs::WINDOWS_1253,
        162 => encoding_rs::WINDOWS_1254,
        163 => encoding_rs::WINDOWS_1258,
        177 => encoding_rs::WINDOWS_1255,
        178 => encoding_rs::WINDOWS_1256,
        186 => encoding_rs::WINDOWS_1257,
        204 => encoding_rs::WINDOWS_1251,
        222 => encoding_rs::WINDOWS_874,
        238 => encoding_rs::WINDOWS_1250,
        _ => return None,
    })
}

impl Reader<'_> {
    fn all(&mut self) {
        while let Some(&b) = self.bytes.get(self.at) {
            self.at += 1;
            if self.maker.is_full() {
                break;
            }
            match b {
                b'{' => {
                    self.letters();
                    self.skip = 0;
                    if self.groups.len() >= DEEPEST {
                        break;
                    }
                    self.groups.push(self.now);
                }
                b'}' => {
                    self.letters();
                    self.skip = 0;
                    if !self.close() {
                        break;
                    }
                }
                b'\\' => self.word(),
                b'\r' | b'\n' => {}
                b => self.byte(b),
            }
        }
        self.letters();
        while !self.kept.is_empty() {
            self.end_note();
        }
        self.paragraph();
        self.end_table();
    }

    fn byte(&mut self, b: u8) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if self.now.to == To::Picture {
            if let (Some(picture), Some(digit)) = (&mut self.picture, char::from(b).to_digit(16)) {
                match picture.half.take() {
                    Some(half) => picture.bytes.push(half << 4 | digit as u8),
                    None => picture.half = Some(digit as u8),
                }
            }
            return;
        }
        self.raw.push(b);
        if self.raw.len() > 4096 && b.is_ascii() {
            self.letters();
        }
    }

    fn letters(&mut self) {
        if self.raw.is_empty() {
            return;
        }
        let raw = std::mem::take(&mut self.raw);
        let coding = self.fonts.get(&self.now.font).map_or(self.coding, |f| f.0);
        let text = coding.decode_without_bom_handling(&raw).0;
        self.put(&text);
    }

    fn put(&mut self, text: &str) {
        let now = self.now;
        match now.to {
            To::Page if now.hidden => {}
            To::Page => {
                let n = usize::from(now.right);
                let size = now.size[n] / self.usual * 100.0;
                let look = Look {
                    strong: now.strong[n],
                    leaning: now.leaning[n],
                    size: if (92.0..=109.0).contains(&size) { 0 } else { size.clamp(60.0, 250.0) as u8 },
                    code: self.fonts.get(&now.font).is_some_and(|f| f.1),
                    link: self.fields.iter().rev().find_map(|f| f.1),
                    ..now.look
                };
                if now.large { self.words.add(&text.to_uppercase(), look) } else { self.words.add(text, look) }
            }
            To::Sign => self.sign += text,
            To::Fonts => {
                self.text += text;
                if text.contains(';') {
                    let is_code = is_for_code(&self.text);
                    self.fonts.entry(now.font).or_insert((self.coding, false)).1 = is_code;
                    self.text.clear();
                }
            }
            To::Styles => {
                self.text += text;
                if text.contains(';') {
                    let level = self.text.trim().trim_end_matches(';').to_lowercase().strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()).map(|n| n.saturating_sub(1));
                    if let Some(level) = level.or((now.level < 9).then_some(now.level)) {
                        self.levels.insert(now.style, level);
                    }
                    self.text.clear();
                }
            }
            To::Colors => for _ in text.matches(';') {
                let [r, g, b] = std::mem::take(&mut self.color);
                self.colors.push(r.zip(g).zip(b).map(|((r, g), b)| [r, g, b]));
            },
            To::Title | To::Author | To::Field | To::Mark => self.text += text,
            To::Nowhere | To::Picture => {}
        }
    }

    /// Whether more follows.
    fn close(&mut self) -> bool {
        let Some(before) = self.groups.pop() else { return false };
        let was = self.now.to;
        // Looks within a group end with it, but the paragraph goes on.
        self.now = before;
        if was != before.to {
            let text = std::mem::take(&mut self.text);
            match was {
                To::Title => self.about.title = text.trim().chars().take(300).collect(),
                To::Author => self.about.author = text.trim().chars().take(300).collect(),
                To::Mark => self.maker.place(text.trim()),
                To::Field => {
                    let link = text.trim().strip_prefix("HYPERLINK").and_then(|rest| {
                        let mut parts = rest.split('"');
                        let (before, to) = (parts.next()?, parts.next()?);
                        Some(if before.contains("\\l") { self.maker.link_within(to) } else { self.maker.link(to) })
                    });
                    if let Some(field) = self.fields.last_mut() {
                        field.1 = link;
                    }
                }
                To::Picture => self.end_picture(),
                _ => {}
            }
        }
        let deep = self.groups.len();
        while self.fields.last().is_some_and(|f| f.0 > deep) {
            self.fields.pop();
        }
        if self.kept.last().is_some_and(|k| k.0 > deep) {
            self.end_note();
        }
        // Behind the last group nothing belongs to it.
        deep > 0
    }

    fn end_picture(&mut self) {
        let Some(picture) = self.picture.take() else { return };
        self.many += picture.bytes.len();
        if picture.bytes.is_empty() || self.many > PICTURES {
            return;
        }
        let from = format!("picture{}.{}", self.loose.len() + 1, picture.ending);
        let size = Some(picture.size.map(|n| n / 20.0 / self.usual)).filter(|s| s.iter().all(|n| *n > 0.0));
        self.shown.push(Shown { from: from.clone(), about: String::new(), link: self.fields.iter().rev().find_map(|f| f.1), size });
        self.loose.insert(from, picture.bytes);
    }

    fn word(&mut self) {
        let Some(&b) = self.bytes.get(self.at) else { return };
        if !b.is_ascii_alphabetic() {
            self.at += 1;
            if b == b'\'' {
                let hex = self.bytes.get(self.at..self.at + 2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                self.at += 2;
                if let Some(b) = hex {
                    if self.skip > 0 { self.skip -= 1 } else if self.now.to != To::Picture { self.raw.push(b) }
                }
                return;
            }
            if self.skip > 0 {
                self.skip -= 1;
                return;
            }
            self.letters();
            match b {
                b'\\' | b'{' | b'}' => self.put(&char::from(b).to_string()),
                b'~' => self.put("\u{A0}"),
                b'_' => self.put("\u{2011}"),
                b'\r' | b'\n' => self.paragraph(),
                // What comes is only for programs that know it. The word behind it may be one that is known here.
                b'*' => {
                    let rest = &self.bytes[self.at..self.bytes.len().min(self.at + 40)];
                    let rest = rest.trim_ascii_start();
                    let known: [&[u8]; 5] = [b"\\bkmkstart", b"\\shppict", b"\\fldinst", b"\\pntext", b"\\shpinst"];
                    if !known.iter().any(|k| rest.starts_with(k)) {
                        self.now.to = To::Nowhere;
                    }
                }
                _ => {}
            }
            return;
        }
        let from = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.bytes[from..self.at]).unwrap_or_default();
        let from = self.at;
        if self.bytes.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let number: Option<i32> = std::str::from_utf8(&self.bytes[from..self.at]).ok().and_then(|n| n.parse().ok());
        if self.bytes.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        if word == "bin" {
            // Bytes as they are, which may look like anything.
            let long = number.unwrap_or(0).max(0) as usize;
            let bytes = &self.bytes[self.at.min(self.bytes.len())..self.at.saturating_add(long).min(self.bytes.len())];
            if self.now.to == To::Picture && let Some(picture) = &mut self.picture {
                picture.bytes.extend_from_slice(bytes);
            }
            self.at += bytes.len();
            return;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if word == "u" {
            // Large ones are written as if they were below nothing, and rare ones in two parts.
            let unit = number.unwrap_or(0) as u16;
            if !self.raw.is_empty() && self.now.to != To::Page {
                self.letters();
            }
            self.wide(unit);
            self.skip = self.now.skips;
            return;
        }
        self.letters();
        self.known(word, number);
    }

    fn wide(&mut self, unit: u16) {
        self.letters();
        match unit {
            0xD800..=0xDBFF => {
                // Its other half comes after what older programs show instead of it.
                let (mut at, mut skips) = (self.at, self.now.skips);
                while skips > 0 {
                    match self.bytes.get(at) {
                        Some(b'\\') if self.bytes.get(at + 1) == Some(&b'\'') => at += 4,
                        Some(b'\\') | None => break,
                        _ => at += 1,
                    }
                    skips -= 1;
                }
                let rest = self.bytes.get(at..).unwrap_or_default();
                if let Some(rest) = rest.strip_prefix(b"\\u") {
                    let digits: String = rest.iter().take(6).map_while(|b| (b.is_ascii_digit() || *b == b'-').then_some(*b as char)).collect();
                    if let Ok(low) = digits.parse::<i32>()
                        && let Some(Ok(c)) = char::decode_utf16([unit, low as u16]).next()
                    {
                        self.put(&c.to_string());
                    }
                }
            }
            0xDC00..=0xDFFF => {}
            // Signs of a font with pictures instead of letters.
            0xF000..=0xF0FF => self.put("•"),
            _ => self.put(&char::from_u32(unit.into()).unwrap_or(' ').to_string()),
        }
    }

    fn known(&mut self, word: &str, number: Option<i32>) {
        let on = number != Some(0);
        let n = number.unwrap_or(0);
        let small = n.clamp(0, 255) as u8;
        let now = &mut self.now;
        if now.to == To::Nowhere {
            return;
        }
        match word {
            // Where the text goes.
            "fonttbl" => now.to = To::Fonts,
            "colortbl" => now.to = To::Colors,
            "stylesheet" => (now.to, now.style) = (To::Styles, 0),
            "title" => (now.to, self.text) = (To::Title, String::new()),
            "author" => (now.to, self.text) = (To::Author, String::new()),
            "bkmkstart" => (now.to, self.text) = (To::Mark, String::new()),
            "fldinst" => (now.to, self.text) = (To::Field, String::new()),
            "listtext" | "pntext" => (now.to, self.sign) = (To::Sign, String::new()),
            "pict" => {
                now.to = To::Picture;
                self.picture = Some(Picture { bytes: Vec::new(), half: None, ending: "png", size: [0.0; 2] });
            }
            "info" | "header" | "footer" | "headerl" | "headerr" | "headerf" | "footerl" | "footerr" | "footerf" | "listtable" | "listoverridetable" | "revtbl" | "rsidtbl" | "generator" | "xmlnstbl" | "themedata"
            | "colorschememapping" | "latentstyles" | "datastore" | "objdata" | "objclass" | "nonshppict" | "ftnsep" | "ftnsepc" | "aftnsep" | "aftnsepc" | "comment" | "annotation" | "template" | "operator" | "keywords"
            | "subject" | "company" | "manager" | "category" | "doccomm" | "sn" | "sv" | "nonesttables" | "deleted" | "filetbl" | "private" | "xe" | "tc" | "pnseclvl" | "bkmkend" | "falt" | "panose" | "fname" => {
                // The title is within the facts, whose other parts name themselves.
                if word != "info" {
                    now.to = To::Nowhere;
                }
            }
            "field" => self.fields.push((self.groups.len(), None)),
            "footnote" => {
                let which = (self.notes.len() + 1).to_string();
                let link = self.maker.link_within(&format!("fn-{which}"));
                // It may already have a sign, which is one of these numbers.
                self.words.add(&which, Look { raised: 1, link: Some(link), ..Look::default() });
                self.notes.push((which, Vec::new()));
                let kept = (self.groups.len(), std::mem::take(&mut self.words), std::mem::take(&mut self.cell), self.now.in_table);
                self.kept.push(kept);
                self.now.in_table = false;
            }
            "chftn" => {}
            // Letters.
            "ansicpg" => if let Some(coding) = codepage::to_encoding(n as u16) { self.coding = coding },
            "mac" => self.coding = encoding_rs::MACINTOSH,
            "f" | "af" | "deff" => if word == "f" {
                now.font = n;
                if now.to == To::Fonts {
                    self.fonts.entry(n).or_insert((self.coding, false));
                    self.text.clear();
                }
            },
            "fcharset" => if let Some(coding) = of_charset(n) { self.fonts.entry(now.font).or_insert((coding, false)).0 = coding },
            "uc" => now.skips = n.clamp(0, 10) as usize,
            "red" => self.color[0] = Some(small),
            "green" => self.color[1] = Some(small),
            "blue" => self.color[2] = Some(small),
            "plain" => {
                (now.look, now.strong, now.leaning, now.size) = (Look::default(), [false; 2], [false; 2], [12.0; 2]);
                (now.right, now.hidden, now.large) = (false, false, false);
            }
            "b" => now.strong[0] = on,
            "ab" => now.strong[1] = on,
            "i" => now.leaning[0] = on,
            "ai" => now.leaning[1] = on,
            "fs" => now.size[0] = n as f32 / 2.0,
            "afs" => now.size[1] = n as f32 / 2.0,
            "rtlch" => now.right = true,
            "ltrch" => now.right = false,
            "ul" | "uldb" | "uld" | "uldash" | "ulw" | "ulth" | "ulwave" => now.look.under = on,
            "ulnone" => now.look.under = false,
            "strike" | "striked" => now.look.struck = on,
            "super" => now.look.raised = 1,
            "sub" => now.look.raised = -1,
            "nosupersub" => now.look.raised = 0,
            "caps" => now.large = on,
            "v" => now.hidden = on,
            "cf" => now.look.color = self.colors.get(n as usize).copied().flatten(),
            "highlight" | "cb" | "chcbpat" => now.look.mark = self.colors.get(n as usize).copied().flatten(),
            // Paragraphs.
            "pard" => {
                (now.side, now.level, now.style, now.in_table) = (Side::Begin, 9, 0, false);
                if self.groups.len() <= 1 {
                    self.sign.clear();
                }
            }
            "s" => {
                now.style = n;
                if now.to == To::Page && let Some(level) = self.levels.get(&n) {
                    now.level = *level;
                }
            }
            "outlinelevel" => now.level = small,
            "qc" => now.side = Side::Middle,
            "qr" => now.side = Side::Right,
            "ql" => now.side = Side::Left,
            "qj" => now.side = Side::Begin,
            "intbl" => now.in_table = true,
            "par" | "sect" => self.paragraph(),
            "line" => self.put("\n"),
            "tab" => self.put(if self.now.to == To::Sign { " " } else { "\u{2003}" }),
            "emdash" => self.put("—"),
            "endash" => self.put("–"),
            "bullet" => self.put("•"),
            "lquote" => self.put("‘"),
            "rquote" => self.put("’"),
            "ldblquote" => self.put("“"),
            "rdblquote" => self.put("”"),
            "emspace" => self.put("\u{2003}"),
            "enspace" => self.put("\u{2002}"),
            "zwnj" => self.put("\u{200C}"),
            "zwj" => self.put("\u{200D}"),
            // Tables.
            "trowd" => {
                self.joins.clear();
                self.join = (false, false);
            }
            "trhdr" => self.head |= self.rows.is_empty(),
            "clmrg" => self.join.0 = true,
            "clvmrg" => self.join.1 = true,
            "cellx" => self.joins.push(std::mem::take(&mut self.join)),
            "cell" => self.end_cell(),
            "nestcell" => {
                self.now.in_table = true;
                self.paragraph();
            }
            "row" => self.end_row(),
            // Pictures.
            "pngblip" => self.kind("png"),
            "jpegblip" => self.kind("jpg"),
            "emfblip" => self.kind("emf"),
            "wmetafile" => self.kind("wmf"),
            "dibitmap" | "wbitmap" => self.kind("dib"),
            "picwgoal" => if let Some(picture) = &mut self.picture { picture.size[0] = n as f32 },
            "pichgoal" => if let Some(picture) = &mut self.picture { picture.size[1] = n as f32 },
            _ => {}
        }
    }

    fn kind(&mut self, ending: &'static str) {
        if let Some(picture) = &mut self.picture {
            picture.ending = ending;
        }
    }

    fn paragraph(&mut self) {
        if self.now.to != To::Page {
            return;
        }
        let in_table = self.now.in_table && self.kept.is_empty();
        if !in_table && self.kept.is_empty() {
            self.end_table();
        }
        let words = std::mem::take(&mut self.words).trimmed();
        let pictures = std::mem::take(&mut self.shown);
        let sign = std::mem::take(&mut self.sign);
        // The text of a sign may be one of a font with pictures.
        let sign = match sign.trim() {
            "" => None,
            s if s.chars().count() == 1 && !s.chars().all(char::is_alphanumeric) => Some(Sign::Dot),
            s => Some(Sign::Text(s.to_owned())),
        };
        let from = self.maker.page.blocks.len();
        let side = self.now.side;
        if !words.is_blank() {
            if self.now.level < 9 && !in_table {
                let mut all = Words::default();
                if let Some(Sign::Text(text)) = &sign {
                    all.add(&format!("{text} "), Look::default());
                }
                let mut bare = words;
                bare.looks.iter_mut().for_each(|l| (l.1.size, l.1.strong) = (0, false));
                all.join(&bare);
                self.maker.put(What::Head(self.now.level.min(5) + 1, all), 0, None, side);
            } else {
                let deep = u8::from(sign.is_some());
                self.maker.put(What::Words(words), deep, sign, side);
            }
        }
        self.maker.pictures(pictures, 0, side);
        let own = self.maker.page.blocks.split_off(from.min(self.maker.page.blocks.len()));
        if in_table || !self.kept.is_empty() { self.cell.extend(own) } else { self.maker.page.blocks.extend(own) }
    }

    fn end_note(&mut self) {
        let to = std::mem::take(&mut self.now.to);
        self.paragraph();
        self.now.to = to;
        let Some((_, words, cell, in_table)) = self.kept.pop() else { return };
        let blocks = std::mem::replace(&mut self.cell, cell);
        self.words = words;
        self.now.in_table = in_table;
        if let Some(note) = self.notes.last_mut() {
            note.1 = blocks;
        }
    }

    fn end_cell(&mut self) {
        self.now.in_table = true;
        self.paragraph();
        let mut pictures = Vec::new();
        let words = cell(std::mem::take(&mut self.cell), &mut pictures);
        let (left, above) = self.joins.get(self.cells.iter().map(|c| c.over.max(1)).sum::<usize>()).copied().unwrap_or_default();
        match self.cells.last_mut() {
            Some(last) if left => last.over = last.over.max(1) + 1,
            _ => self.cells.push(Cell { words, over: 1, joined: above }),
        }
        // They stand below the table.
        self.shown.extend(pictures);
    }

    fn end_row(&mut self) {
        let row = std::mem::take(&mut self.cells);
        if !row.is_empty() {
            self.rows.push(row);
        }
        self.now.in_table = false;
    }

    fn end_table(&mut self) {
        let mut rows = std::mem::take(&mut self.rows);
        let cells = std::mem::take(&mut self.cells);
        if !cells.is_empty() {
            rows.push(cells);
        }
        if rows.is_empty() {
            return;
        }
        let head = std::mem::take(&mut self.head);
        self.maker.table(rows, head, 0);
    }
}
