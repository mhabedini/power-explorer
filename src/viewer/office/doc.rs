//! DOC, as Word wrote it before 2007: its text, headings, lists, tables, links and notes. The letters lie in pieces, and how
//! they look lies elsewhere, by the place of each letter in the file.

use super::make::{Cell, Maker, cell};
use super::old::{Old, four, two};
use super::word::{Lists, Para, Run, Step, is_for_code, paragraph, symbol};
use super::{About, Office, Parts, Sort};
use crate::viewer::page::{Block, Look, Side, What, Words};
use crate::viewer::{Result, Trouble};
use encoding_rs::Encoding;
use std::collections::HashMap;
use std::ops::Range;

/// A cell with more is no cell of a table, but a part of the page.
const LONG: usize = 1500;

/// Letters that lie beside each other in the file, too.
struct Piece {
    from: usize,
    at: usize,
    wide: bool,
}

/// What is said of the letters between two places in the file.
struct Said {
    from: usize,
    to: usize,
    style: u16,
    says: Range<usize>,
}

#[derive(Clone, Default)]
struct Style {
    run: Run,
    para: Para,
    /// Its number among those that Word itself brings, which is the same in all languages.
    known: u16,
}

/// How one paragraph lies on the page.
#[derive(Clone, Default)]
struct Lies {
    para: Para,
    in_table: bool,
    ends_row: bool,
    heads: bool,
    /// Where the cells of the row begin and end.
    edges: Vec<i32>,
    /// Those that are one with the cell above.
    joined: Vec<bool>,
}

#[derive(Default)]
struct Field {
    says: String,
    shows: bool,
    link: Option<u32>,
}

#[derive(Default)]
struct Doc {
    main: Vec<u8>,
    data: Vec<u8>,
    text: Vec<u16>,
    pieces: Vec<Piece>,
    paras: Vec<Said>,
    chars: Vec<Said>,
    styles: Vec<Style>,
    fonts: Vec<String>,
    lists: Lists,
    /// In points.
    size: f32,
    /// The places of the text that others lead to.
    marks: Vec<(usize, String)>,
    /// Where the notes are named, and which of the two kinds they are.
    refs: HashMap<usize, (bool, usize)>,
    named: Vec<(bool, usize)>,
    fields: Vec<Field>,
    maker: Maker,
}

/// Each of the short orders that a list of them has.
fn orders(bytes: &[u8], mut each: impl FnMut(u16, &[u8])) {
    let mut at = 0;
    while let Some(order) = two(bytes, at) {
        at += 2;
        let long = match order >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            7 => 3,
            _ if order == 0xD608 => {
                let Some(long) = two(bytes, at) else { return };
                at += 2;
                usize::from(long).saturating_sub(1)
            }
            _ => {
                let Some(long) = bytes.get(at) else { return };
                at += 1;
                usize::from(*long)
            }
        };
        let Some(said) = bytes.get(at..at + long) else { return };
        each(order, said);
        at += long;
    }
}

fn color_of(n: u8) -> Option<[u8; 3]> {
    Some(match n {
        1 => [0, 0, 0],
        2 => [0, 0, 255],
        3 => [0, 255, 255],
        4 => [0, 255, 0],
        5 => [255, 0, 255],
        6 => [255, 0, 0],
        7 => [255, 255, 0],
        8 => [255, 255, 255],
        9 => [0, 0, 128],
        10 => [0, 128, 128],
        11 => [0, 128, 0],
        12 => [128, 0, 128],
        13 => [128, 0, 0],
        14 => [128, 128, 0],
        15 => [128, 128, 128],
        16 => [192, 192, 192],
        _ => return None,
    })
}

/// How the numbers of a list are written, by the names that newer files have for it.
fn kind_of(n: u8) -> &'static str {
    match n {
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        22 => "decimalZero",
        23 => "bullet",
        34 => "hindiNumbers",
        46 => "arabicAlpha",
        48 => "arabicAbjad",
        255 => "none",
        _ => "decimal",
    }
}

/// Before Word 97 the letters were written as each language had them.
fn coding_of(language: u16) -> &'static Encoding {
    let page = match (language & 0x3FF, language) {
        (0x01 | 0x20 | 0x29, _) => 1256,
        (_, 0x0C1A) | (0x02 | 0x19 | 0x22 | 0x23 | 0x2F, _) => 1251,
        (0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24, _) => 1250,
        (0x08, _) => 1253,
        (0x1F, _) => 1254,
        (0x0D, _) => 1255,
        (0x25..=0x27, _) => 1257,
        (0x2A, _) => 1258,
        (0x1E, _) => 874,
        (0x11, _) => 932,
        (0x12, _) => 949,
        (_, 0x0404 | 0x0C04) => 950,
        (0x04, _) => 936,
        _ => 1252,
    };
    codepage::to_encoding(page).unwrap_or(encoding_rs::WINDOWS_1252)
}

fn part_of(bytes: &[u8], (at, long): (usize, usize)) -> &[u8] {
    bytes.get(at..at.saturating_add(long)).unwrap_or_default()
}

/// So many places as fit before things of `size`, and the bytes of these.
fn places(bytes: &[u8], size: usize) -> (Vec<usize>, &[u8]) {
    let count = bytes.len().saturating_sub(4) / (4 + size);
    if count == 0 {
        return (Vec::new(), &[]);
    }
    ((0..=count).filter_map(|n| four(bytes, n * 4)).map(|n| n as usize).collect(), &bytes[(count + 1) * 4..])
}

/// Where the pieces of the text lie.
fn pieces_of(clx: &[u8]) -> Option<(Vec<usize>, &[u8])> {
    let mut at = 0;
    while clx.get(at) == Some(&1) {
        at += 3 + usize::from(two(clx, at + 1)?);
    }
    let long = four(clx, at + 1).filter(|_| clx.get(at) == Some(&2))? as usize;
    let all = clx.get(at + 5..)?;
    Some(places(&all[..long.min(all.len())], 8))
}

pub fn read(old: &mut Old) -> Result<Office> {
    let main = old.part("WordDocument").ok_or(Trouble::Damaged)?;
    let (version, flags) = two(&main, 2).zip(two(&main, 10)).ok_or(Trouble::Damaged)?;
    if flags & 0x0100 != 0 {
        return Err(Trouble::Locked);
    }
    let (title, author) = old.title();
    let about = About { sort: Sort::Words, format: "DOC".into(), title, author, ..Default::default() };
    let page = if version < 105 {
        older(&main, flags)?
    } else {
        let table = old.part(if flags & 0x0200 != 0 { "1Table" } else { "0Table" }).or_else(|| old.part("0Table")).or_else(|| old.part("1Table")).ok_or(Trouble::Damaged)?;
        let data = old.part("Data").unwrap_or_default();
        whole(main, &table, data)?
    };
    Ok(Office::Page(page.page, Parts::default(), about))
}

/// Of Word 6 and 95: only the words, as their looks were kept in another way.
fn older(main: &[u8], flags: u16) -> Result<Maker> {
    let number = |at| four(main, at).map(|n| n as usize).ok_or(Trouble::Damaged);
    let (from, count, clx) = (number(0x18)?, number(0x34)?, (number(0x160)?, number(0x164)?));
    let wide = flags & 0x1000 != 0;
    let coding = if wide { encoding_rs::UTF_16LE } else { coding_of(two(main, 6).unwrap_or(0)) };
    let size = if wide { 2 } else { 1 };
    let mut bytes = Vec::new();
    match pieces_of(part_of(main, clx)).filter(|_| flags & 4 != 0) {
        Some((at, says)) => {
            for (n, pair) in at.windows(2).enumerate() {
                let Some(from) = four(says, n * 8 + 2) else { break };
                let long = pair[1].saturating_sub(pair[0]).min(count.saturating_sub(pair[0]));
                bytes.extend(part_of(main, (from as usize, long * size)));
                if bytes.len() > main.len() {
                    break;
                }
            }
        }
        None => bytes.extend(&main[from.min(main.len())..from.saturating_add(count * size).min(main.len())]),
    }
    let mut maker = Maker::default();
    let mut line = String::new();
    let mut hides = 0u32;
    let text = coding.decode_without_bom_handling(&bytes).0;
    let mut put = |line: &mut String| {
        let mut words = Words::default();
        words.add(std::mem::take(line).trim(), Look::default());
        if !words.is_blank() {
            maker.put(What::Words(words), 0, None, Side::Begin);
        }
    };
    let mut before = ' ';
    for c in text.chars() {
        match c {
            '\u{13}' => hides += 1,
            '\u{14}' | '\u{15}' => hides = hides.saturating_sub(u32::from(c == '\u{14}' || hides > 0)),
            _ if hides > 0 => {}
            // The end of a row is a cell without anything in it.
            '\r' | '\u{C}' => put(&mut line),
            '\u{7}' if before == '\u{7}' => put(&mut line),
            '\u{7}' | '\t' => line.push('\u{2003}'),
            '\u{B}' => line.push('\n'),
            '\u{1E}' => line.push('\u{2011}'),
            c if c < ' ' || c == '\u{1F}' => {}
            c => line.push(c),
        }
        before = c;
    }
    put(&mut line);
    Ok(maker)
}

fn whole(main: Vec<u8>, table: &[u8], data: Vec<u8>) -> Result<Maker> {
    let pair = |n: usize| {
        let at = 0x9A + n * 8;
        (four(&main, at).unwrap_or(0) as usize, four(&main, at + 4).unwrap_or(0) as usize)
    };
    let of = |n: usize| part_of(table, pair(n));
    let count = |at: usize| four(&main, at).map(|n| n as usize).filter(|n| *n <= main.len()).unwrap_or(0);
    let mut doc = Doc { size: 10.0, ..Default::default() };

    let (at, says) = pieces_of(of(33)).ok_or(Trouble::Damaged)?;
    for (n, pair) in at.windows(2).enumerate() {
        let (Some(place), true) = (four(says, n * 8 + 2), pair[1] > pair[0]) else { break };
        let wide = place & 0x4000_0000 == 0;
        let place = (place & 0x3FFF_FFFF) as usize;
        let (at, size) = if wide { (place, 2) } else { (place / 2, 1) };
        let bytes = part_of(&main, (at, (pair[1] - pair[0]).saturating_mul(size)));
        // One that goes on behind the end of the file has nothing.
        if bytes.is_empty() || doc.text.len() > main.len() {
            break;
        }
        doc.pieces.push(Piece { from: doc.text.len(), at, wide });
        if wide {
            doc.text.extend(bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])));
        } else {
            let few = |b: &u8| if (0x80..0xA0).contains(b) { encoding_rs::WINDOWS_1252.decode_without_bom_handling(&[*b]).0.encode_utf16().next().unwrap_or(0x20) } else { u16::from(*b) };
            doc.text.extend(bytes.iter().map(few));
        }
    }

    // Pages of 512 bytes say how the letters look, and others how the paragraphs lie.
    let leaves = |n: usize| {
        let (_, says) = places(of(n), 4);
        let all: Vec<usize> = says.chunks_exact(4).take(main.len() / 512).filter_map(|b| four(b, 0)).map(|n| (n & 0x3F_FFFF) as usize * 512).collect();
        all.into_iter().filter_map(|at| main.get(at..at + 512).map(|b| (at, b)))
    };
    for (at, leaf) in leaves(12) {
        let count = usize::from(leaf[511]);
        for n in 0..count {
            let (Some(from), Some(to), Some(place)) = (four(leaf, n * 4), four(leaf, n * 4 + 4), leaf.get((count + 1) * 4 + n)) else { break };
            let place = usize::from(*place) * 2;
            let long = usize::from(leaf[place.min(511)]);
            if place > 0 && place + 1 + long < 512 {
                doc.chars.push(Said { from: from as usize, to: to as usize, style: 0, says: at + place + 1..at + place + 1 + long });
            }
        }
    }
    for (at, leaf) in leaves(13) {
        let count = usize::from(leaf[511]);
        for n in 0..count {
            let (Some(from), Some(to), Some(place)) = (four(leaf, n * 4), four(leaf, n * 4 + 4), leaf.get((count + 1) * 4 + n * 13)) else { break };
            let place = usize::from(*place) * 2;
            let (Some(first), Some(second)) = (leaf.get(place), leaf.get(place + 1)) else { break };
            let (begin, long) = if *first == 0 { (place + 2, usize::from(*second) * 2) } else { (place + 1, usize::from(*first) * 2 - 1) };
            let style = if place > 0 { two(leaf, begin).unwrap_or(0) } else { 0 };
            let says = if place > 0 && long > 2 { at + begin + 2..at + (begin + long).min(511) } else { 0..0 };
            doc.paras.push(Said { from: from as usize, to: to as usize, style, says });
        }
    }
    doc.chars.sort_by_key(|s| s.from);
    doc.paras.sort_by_key(|s| s.from);

    doc.fonts = fonts(of(15));
    doc.data = data;
    doc.styles(of(1));
    doc.lists = lists(table, pair(73), of(74));
    if let Some(size) = doc.styles.first().and_then(|s| s.run.size[0]).filter(|s| *s > 4.0) {
        doc.size = size;
    }
    doc.marks = marks(of(21), of(22));

    let long = doc.text.len();
    let mut from = 0;
    let mut part = |count: usize| {
        let all = from.min(long)..(from + count).min(long);
        from += count;
        all
    };
    // The text itself, notes, headers, one for macros that is always empty, remarks, notes at the end, and frames.
    let [body, foot, _, _, _, end, frames] = [0x4C, 0x50, 0x54, 0x58, 0x5C, 0x60, 0x64].map(|at| part(count(at)));
    let body = if body.is_empty() { 0..long } else { body };
    for (is_end, refs) in [(false, places(of(2), 2).0), (true, places(of(46), 2).0)] {
        let many = refs.len().saturating_sub(1);
        doc.refs.extend(refs.into_iter().take(many).enumerate().map(|(n, at)| (at, (is_end, n))));
    }
    let texts = [(foot, places(of(3), 0).0), (end, places(of(47), 0).0)];
    doc.main = main;

    doc.story(body);
    doc.notes(texts);
    if doc.text[frames.clone()].iter().any(|c| *c > 0x20) {
        doc.maker.put(What::Line, 0, None, Side::Begin);
        doc.fields.clear();
        doc.story(frames);
    }
    Ok(doc.maker)
}

fn fonts(bytes: &[u8]) -> Vec<String> {
    let mut at = 4;
    let mut all = Vec::new();
    for _ in 0..two(bytes, 0).unwrap_or(0) {
        let Some(one) = bytes.get(at).and_then(|long| bytes.get(at + 1..at + 1 + usize::from(*long))) else { break };
        let name: Vec<u16> = one.get(39..).unwrap_or_default().chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
        all.push(String::from_utf16_lossy(&name));
        at += 1 + one.len();
    }
    all
}

fn marks(names: &[u8], at: &[u8]) -> Vec<(usize, String)> {
    let mut all = Vec::new();
    let mut from = 6;
    for place in places(at, 4).0 {
        let Some(long) = two(names, from).map(usize::from) else { break };
        let Some(name) = names.get(from + 2..from + 2 + long * 2) else { break };
        let name = encoding_rs::UTF_16LE.decode_without_bom_handling(name).0.into_owned();
        from += 2 + long * 2;
        // Word marks the place of the pointer with one, too.
        if name != "_GoBack" {
            all.push((place, name));
        }
    }
    all.sort();
    all
}

/// One step of a list, and how many bytes it has.
fn step(bytes: &[u8]) -> Option<(Step, usize)> {
    let start = four(bytes, 0)?;
    let kind = kind_of(*bytes.get(4)?);
    let skip = 28 + usize::from(*bytes.get(24)?) + usize::from(*bytes.get(25)?);
    let long = usize::from(two(bytes, skip)?);
    let text = bytes.get(skip + 2..skip + 2 + long * 2)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    // The first nine signs stand for the numbers of the steps.
    let mut said = String::new();
    for c in char::decode_utf16(text).map(|c| c.unwrap_or(' ')) {
        if u32::from(c) < 9 { said += &format!("%{}", u32::from(c) + 1) } else { said.push(c) }
    }
    Some((Step { kind: kind.into(), text: said, start, style: None }, skip + 2 + long * 2))
}

fn lists(table: &[u8], (at, long): (usize, usize), used: &[u8]) -> Lists {
    let mut lists = Lists::default();
    let heads = part_of(table, (at, long));
    let count = usize::from(two(heads, 0).unwrap_or(0));
    let mut next = at + 2 + count * 28;
    for n in 0..count {
        let Some(head) = heads.get(2 + n * 28..2 + n * 28 + 28) else { break };
        let mut steps = Vec::new();
        for _ in 0..if head[26] & 1 == 1 { 1 } else { 9 } {
            let Some((one, long)) = table.get(next..).and_then(step) else { break };
            steps.push(one);
            next += long;
        }
        lists.steps.insert(four(head, 0).unwrap_or(0).to_string(), steps);
    }
    let count = four(used, 0).unwrap_or(0) as usize;
    let mut at = 4 + count.min(used.len()) * 16;
    for n in 0..count.min(used.len() / 16) {
        let Some(head) = used.get(4 + n * 16..20 + n * 16) else { break };
        let mut anew = HashMap::new();
        at += 4;
        for _ in 0..head[12] {
            let (Some(start), Some(flags)) = (four(used, at), four(used, at + 4)) else { break };
            at += 8;
            let mut start = start;
            if flags & 0x20 != 0 {
                let Some((one, long)) = used.get(at..).and_then(step) else { break };
                start = one.start;
                at += long;
            }
            if flags & 0x10 != 0 {
                anew.insert((flags & 15) as usize, start);
            }
        }
        lists.of.insert((n + 1).to_string(), (four(head, 0).unwrap_or(0).to_string(), anew));
    }
    lists
}

/// What stands for the place in the file, if anything is said of it.
fn said_of(all: &[Said], at: usize) -> Option<&Said> {
    all[..all.partition_point(|s| s.from <= at)].last().filter(|s| at < s.to)
}

impl Doc {
    fn styles(&mut self, bytes: &[u8]) {
        struct Raw<'a> {
            known: u16,
            kind: u16,
            based: usize,
            says: Vec<&'a [u8]>,
        }
        let mut raw = Vec::new();
        let first = usize::from(two(bytes, 4).unwrap_or(10));
        let mut at = 2 + usize::from(two(bytes, 0).unwrap_or(0));
        for _ in 0..two(bytes, 2).unwrap_or(0) {
            let Some(long) = two(bytes, at).map(usize::from) else { break };
            let one = bytes.get(at + 2..at + 2 + long).unwrap_or_default();
            at += 2 + long + long % 2;
            let read = || {
                let mut says = Vec::new();
                let mut at = first + 4 + usize::from(two(one, first)?) * 2;
                for _ in 0..two(one, 4)? & 15 {
                    let long = usize::from(two(one, at)?);
                    says.push(one.get(at + 2..at + 2 + long)?);
                    at += 2 + long + long % 2;
                }
                Some(Raw { known: two(one, 0)? & 0xFFF, kind: two(one, 2)? & 15, based: usize::from(two(one, 2)? >> 4), says })
            };
            raw.push(read());
        }
        let mut done: Vec<Option<Style>> = vec![None; raw.len()];
        for n in 0..raw.len() {
            // From the one that is based on nothing to this one.
            let mut chain = Vec::new();
            let mut one = n;
            while let Some(Some(r)) = raw.get(one).filter(|_| chain.len() < 30 && done[one].is_none()) {
                chain.push(one);
                one = r.based;
            }
            let mut style = done.get(one).cloned().flatten().unwrap_or_default();
            for one in chain.into_iter().rev() {
                let Some(r) = &raw[one] else { continue };
                style.known = r.known;
                let (para, run) = match r.kind {
                    1 => (r.says.first().and_then(|b| b.get(2..)), r.says.get(1)),
                    _ => (None, r.says.first()),
                };
                if let Some(bytes) = para {
                    let mut lies = Lies { para: std::mem::take(&mut style.para), ..Default::default() };
                    lie(bytes, &[], &mut lies);
                    style.para = lies.para;
                }
                if let Some(bytes) = run {
                    style.run = style.run.with(self.look(bytes, style.run).0);
                }
                done[one] = Some(style.clone());
            }
        }
        self.styles = done.into_iter().map(Option::unwrap_or_default).collect();
    }

    /// What is said of some letters, whose style looks like `style`. And a sign that is not among the letters.
    fn look(&self, bytes: &[u8], style: Run) -> (Run, Option<(u16, u16)>) {
        let mut run = Run::default();
        let mut sign = None;
        orders(bytes, |order, said| {
            let on = |style: Option<bool>| Some(match said[0] {
                0x80 => style == Some(true),
                0x81 => style != Some(true),
                n => n != 0,
            });
            let points = || two(said, 0).map(|n| f32::from(n) / 2.0);
            match order {
                0x0835 => run.strong[0] = on(style.strong[0]),
                0x0836 => run.leaning[0] = on(style.leaning[0]),
                0x085C => run.strong[1] = on(style.strong[1]),
                0x085D => run.leaning[1] = on(style.leaning[1]),
                0x0837 | 0x2A53 => run.struck = on(style.struck),
                0x083B => run.large = on(style.large),
                0x083C => run.hidden = on(style.hidden),
                // Words that were deleted while the changes were being kept.
                0x0800 if said[0] == 1 => run.hidden = Some(true),
                0x085A => run.right = on(style.right),
                0x2A3E => run.under = Some(said[0] != 0),
                0x2A48 => run.raised = Some(match said[0] { 1 => 1, 2 => -1, _ => 0 }),
                0x4A43 => run.size[0] = points(),
                0x4A61 => run.size[1] = points(),
                0x2A42 => run.color = Some(color_of(said[0])),
                0x6870 => run.color = Some((said[3] == 0).then(|| [said[0], said[1], said[2]])),
                0x2A0C => run.mark = Some(color_of(said[0])),
                0x4A4F => run.code = two(said, 0).and_then(|n| self.fonts.get(usize::from(n))).map(|f| is_for_code(f)),
                0x6A09 => sign = two(said, 0).zip(two(said, 2)),
                _ => {}
            }
        });
        (run, sign)
    }

    /// Where a letter is in the file, how many bytes it has, and up to which letter the same piece goes.
    fn place(&self, at: usize) -> (usize, usize, usize) {
        let n = self.pieces.partition_point(|p| p.from <= at);
        let Some(piece) = n.checked_sub(1).map(|n| &self.pieces[n]) else { return (0, 1, at + 1) };
        let end = self.pieces.get(n).map_or(self.text.len(), |p| p.from);
        let size = if piece.wide { 2 } else { 1 };
        (piece.at + (at - piece.from) * size, size, end)
    }

    /// The last letter of the paragraph, and how that lies.
    fn paragraph_at(&self, from: usize, to: usize) -> (usize, Lies, usize) {
        let mut last = from;
        while last + 1 < to {
            match self.text[last] {
                0x0D | 0x07 => break,
                // The end of a page may be anywhere, and only sometimes ends the paragraph too.
                0x0C if said_of(&self.paras, self.place(last).0).is_none_or(|s| s.to <= self.place(last).0 + 2) => break,
                _ => last += 1,
            }
        }
        let said = said_of(&self.paras, self.place(last).0);
        let style = said.map_or(0, |s| usize::from(s.style));
        let mut lies = Lies { para: self.styles.get(style).map(|s| s.para.clone()).unwrap_or_default(), ..Default::default() };
        if let Some(said) = said {
            lie(self.main.get(said.says.clone()).unwrap_or_default(), &self.data, &mut lies);
        }
        (last, lies, style)
    }

    fn story(&mut self, all: Range<usize>) {
        let mut at = all.start;
        while at < all.end && !self.maker.is_full() {
            let (last, lies, style) = self.paragraph_at(at, all.end);
            if lies.in_table {
                at = self.table(at, all.end);
                continue;
            }
            self.paragraph(at, last, &lies.para, style);
            at = last + 1;
        }
    }

    fn paragraph(&mut self, from: usize, last: usize, para: &Para, style: usize) {
        let first = self.marks.partition_point(|m| m.0 < from);
        for n in first..self.marks.len() {
            if self.marks[n].0 > last {
                break;
            }
            let name = std::mem::take(&mut self.marks[n].1);
            self.maker.place(&name);
        }
        let known = self.styles.get(style).map_or(0, |s| s.known);
        let level = match para.level {
            Some(level) if level < 9 => Some(level + 1),
            Some(_) => None,
            None if (1..=9).contains(&known) => Some(known as u8),
            None => (known == 62).then_some(1),
        };
        let mut deep = if (19..=27).contains(&known) { (known - 19) as u8 } else { 0 };
        let mut sign = None;
        if let Some(list) = para.list.as_deref().filter(|l| *l != "0") {
            let step = para.step.unwrap_or(0).min(8);
            sign = self.lists.next(list, step);
            if sign.is_some() {
                deep = step as u8 + 1;
            }
        }
        let words = self.words(from, last, style).trimmed();
        paragraph(&mut self.maker, words, level, sign, deep, para.side.unwrap_or_default());
    }

    fn words(&mut self, from: usize, to: usize, style: usize) -> Words {
        let mut words = Words::default();
        let base = self.styles.get(style).map(|s| s.run).unwrap_or_default();
        let mut at = from;
        while at < to {
            let (place, size, mut end) = self.place(at);
            // Up to where the letters look the same.
            let next = self.chars.partition_point(|s| s.from <= place);
            let said = said_of(&self.chars, place);
            let until = said.map(|s| s.to).or_else(|| self.chars.get(next).map(|s| s.from));
            if let Some(until) = until {
                end = end.min(at + until.saturating_sub(place).div_ceil(size).max(1));
            }
            end = end.min(to);
            let says = said.and_then(|s| self.main.get(s.says.clone())).unwrap_or_default();
            let mut near = base;
            let mut font = None;
            orders(says, |order, said| match order {
                0x4A30 => if let Some(style) = two(said, 0).and_then(|n| self.styles.get(usize::from(n))) { near = near.with(style.run) },
                0x4A4F => font = two(said, 0),
                _ => {}
            });
            let (own, sign) = self.look(says, near);
            self.letters(at, end, near.with(own), sign, font, &mut words);
            at = end;
        }
        words
    }

    /// Letters that all look the same.
    fn letters(&mut self, from: usize, to: usize, run: Run, sign: Option<(u16, u16)>, font: Option<u16>, words: &mut Words) {
        let mut some: Vec<u16> = Vec::new();
        for at in from..to {
            let c = self.text[at];
            let note = self.refs.get(&at).copied();
            if c >= 0x20 && !(0xF000..=0xF0FF).contains(&c) && !(c == 0x28 && sign.is_some()) && note.is_none() {
                some.push(c);
                continue;
            }
            self.say(&mut some, run, words);
            let is_seen = self.fields.iter().all(|f| f.shows) && run.hidden != Some(true);
            let look = Look { link: self.fields.iter().rev().find_map(|f| f.link), ..run.look(self.size) };
            match c {
                0x13 => self.fields.push(Field::default()),
                0x14 => {
                    let says = self.fields.last().map(|f| f.says.clone()).unwrap_or_default();
                    let link = self.link_of(&says);
                    if let Some(field) = self.fields.last_mut() {
                        (field.shows, field.link) = (true, link);
                    }
                }
                0x15 => _ = self.fields.pop(),
                _ if !is_seen => {}
                _ if note.is_some() => {
                    let which = self.named.iter().position(|n| Some(*n) == note).unwrap_or_else(|| {
                        self.named.extend(note);
                        self.named.len() - 1
                    }) + 1;
                    let link = self.maker.link_within(&format!("fn-{which}"));
                    words.add(&which.to_string(), Look { raised: 1, link: Some(link), ..Look::default() });
                }
                0x09 => words.add("\u{2003}", look),
                0x0B => words.add("\n", look),
                0x1E => words.add("\u{2011}", look),
                0x28 | 0xF000..=0xF0FF => {
                    let (font, c) = sign.map_or((font, c), |(font, c)| (Some(font), c));
                    let font = font.and_then(|n| self.fonts.get(usize::from(n))).map_or("", String::as_str);
                    words.add(symbol(&format!("{c:X}"), font), look);
                }
                _ => {}
            }
        }
        self.say(&mut some, run, words);
    }

    /// Letters go to the page, or to the name of the field that they stand in.
    fn say(&mut self, some: &mut Vec<u16>, run: Run, words: &mut Words) {
        if some.is_empty() {
            return;
        }
        let mut text = String::from_utf16_lossy(&std::mem::take(some));
        if run.large == Some(true) {
            text = text.to_uppercase();
        }
        if let Some(field) = self.fields.last_mut().filter(|f| !f.shows) {
            field.says += &text;
        } else if run.hidden != Some(true) && self.fields.iter().all(|f| f.shows) {
            words.add(&text, Look { link: self.fields.iter().rev().find_map(|f| f.link), ..run.look(self.size) });
        }
    }

    fn link_of(&mut self, says: &str) -> Option<u32> {
        let mut parts = says.trim().strip_prefix("HYPERLINK")?.split('"');
        let (before, first) = (parts.next()?, parts.next()?);
        if before.contains("\\l") { Some(self.maker.link_within(first)) } else { Some(self.maker.link(first)) }
    }

    /// What is put on the page meanwhile, taken off it again.
    fn apart(&mut self, does: impl FnOnce(&mut Self)) -> Vec<Block> {
        let from = self.maker.page.blocks.len();
        does(self);
        self.maker.page.blocks.split_off(from.min(self.maker.page.blocks.len()))
    }

    /// Gives the place after it.
    fn table(&mut self, from: usize, to: usize) -> usize {
        #[derive(Default)]
        struct Row {
            cells: Vec<Vec<Block>>,
            lies: Lies,
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut row = Row::default();
        let mut blocks: Vec<Block> = Vec::new();
        let mut at = from;
        const MOST: usize = 100_000;
        while at < to && rows.len() < MOST {
            let (last, lies, style) = self.paragraph_at(at, to);
            if !lies.in_table {
                break;
            }
            let ends = self.text[last] == 7;
            if ends && lies.ends_row {
                rows.push(Row { cells: std::mem::take(&mut row.cells), lies });
            } else {
                blocks.extend(self.apart(|d| d.paragraph(at, last, &lies.para, style)));
                if ends {
                    row.cells.push(std::mem::take(&mut blocks));
                }
            }
            at = last + 1;
        }
        if !blocks.is_empty() {
            row.cells.push(blocks);
        }
        if !row.cells.is_empty() {
            rows.push(row);
        }
        let long = |blocks: &[Block]| blocks.iter().map(|b| if let What::Words(w) | What::Head(_, w) = &b.what { w.text.len() } else { 0 }).sum::<usize>();
        if rows.iter().flat_map(|r| &r.cells).any(|c| long(c) > LONG) || rows.iter().all(|r| r.cells.len() == 1) && rows.len() == 1 {
            for block in rows.into_iter().flat_map(|r| r.cells).flatten() {
                self.maker.put(block.what, block.deep, block.sign, block.side);
            }
            return at;
        }
        // Rows may have cells of any width. All of their edges together make the columns.
        const NEAR: i32 = 40;
        let mut edges: Vec<i32> = rows.iter().flat_map(|r| r.lies.edges.iter().copied()).collect();
        edges.sort_unstable();
        edges.dedup_by(|b, a| *b - *a < NEAR);
        let column = |edge: i32| edges.partition_point(|e| *e <= edge).saturating_sub(1);
        let head = rows.first().is_some_and(|r| r.lies.heads) && rows.len() > 1;
        let mut out = Vec::new();
        for row in rows {
            let lies = row.lies;
            let mut cells = Vec::new();
            if let Some(first) = lies.edges.first().map(|e| column(*e)).filter(|n| *n > 0) {
                cells.push(Cell { over: first, ..Default::default() });
            }
            for (n, blocks) in row.cells.into_iter().enumerate() {
                let over = lies.edges.get(n).zip(lies.edges.get(n + 1)).map_or(1, |(a, b)| column(*b).saturating_sub(column(*a)).max(1));
                cells.push(Cell { words: cell(blocks, &mut Vec::new()), over, joined: lies.joined.get(n) == Some(&true) });
            }
            out.push(cells);
        }
        self.maker.table(out, head, 0);
        at
    }

    /// `texts` are the two kinds of them, and where each one begins.
    fn notes(&mut self, texts: [(Range<usize>, Vec<usize>); 2]) {
        self.fields.clear();
        let mut all = Vec::new();
        for (n, (is_end, which)) in std::mem::take(&mut self.named).into_iter().enumerate() {
            let (part, at) = &texts[usize::from(is_end)];
            let (Some(from), Some(to)) = (at.get(which), at.get(which + 1)) else { continue };
            let range = part.start.saturating_add(*from).min(part.end)..part.start.saturating_add(*to).min(part.end);
            let blocks = self.apart(|d| d.story(range));
            self.named.clear();
            all.push(((n + 1).to_string(), blocks));
        }
        self.maker.notes(all);
    }
}

/// How a paragraph lies, by its orders. Long ones have them in another part of the file.
fn lie(bytes: &[u8], data: &[u8], lies: &mut Lies) {
    let mut far = None;
    orders(bytes, |order, said| match order {
        0x2403 | 0x2461 => lies.para.side = Some(match said[0] { 1 => Side::Middle, 2 => Side::End, _ => Side::Begin }),
        0x2640 => lies.para.level = Some(said[0]),
        0x260A => lies.para.step = Some(said[0].into()),
        0x460B => lies.para.list = two(said, 0).map(|n| if n > 0x7FF { "0".into() } else { n.to_string() }),
        0x2416 => lies.in_table = said[0] != 0,
        0x6649 => lies.in_table = four(said, 0).is_some_and(|n| n > 0),
        0x2417 => lies.ends_row = said[0] != 0,
        0x3404 => lies.heads = said[0] != 0,
        0x6645 | 0x6646 => far = four(said, 0),
        0xD608 => {
            let count = usize::from(said.first().copied().unwrap_or(0)).min(64);
            lies.edges = (0..=count).filter_map(|n| two(said, 1 + n * 2)).map(|n| i32::from(n as i16)).collect();
            let of = |n: usize| two(said, 1 + (count + 1) * 2 + n * 20).unwrap_or(0);
            // Not the first of those that are one, which says that it begins anew.
            lies.joined = (0..count).map(|n| of(n) >> 5 & 3 == 1).collect();
        }
        0xD62B => if let [cell, how, ..] = said {
            let cell = usize::from(*cell);
            if cell < 64 {
                lies.joined.resize(lies.joined.len().max(cell + 1), false);
                lies.joined[cell] = *how == 1;
            }
        },
        _ => {}
    });
    if let Some(bytes) = far.and_then(|at| data.get(at as usize..)) {
        let long = usize::from(two(bytes, 0).unwrap_or(0));
        lie(bytes.get(2..2 + long).unwrap_or_default(), &[], lies);
    }
}
