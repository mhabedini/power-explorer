//! MOBI and AZW3, as readers of Amazon have them: a small database whose records hold the packed text, tables, and the
//! pictures. The older kind is one long web page, whose links tell a place by its number. The newer one is cut into pieces that
//! tables put together. A file may have both, and then the newer one is taken.

use super::{about, done, weaver};
use crate::viewer::office::{Office, Parts};
use crate::viewer::page::Shown;
use crate::viewer::web::{Ask, Sheet, from_address};
use crate::viewer::{Result, Trouble};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

pub fn is_one(head: &[u8]) -> bool {
    matches!(head.get(60..68), Some(b"BOOKMOBI" | b"TEXtREAd"))
}

fn short(from: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(from.get(at..at + 2)?.try_into().ok()?).into())
}

fn long(from: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(from.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Stands for nothing.
const NONE: usize = 0xFFFF_FFFF;

pub struct Records {
    bytes: Vec<u8>,
    starts: Vec<usize>,
}

impl Records {
    fn new(bytes: Vec<u8>) -> Result<Self> {
        let count = short(&bytes, 76).ok_or(Trouble::Damaged)?;
        let mut starts: Vec<usize> = (0..count).map_while(|n| long(&bytes, 78 + n * 8)).collect();
        // One that was cut off still has its first part.
        starts.truncate(starts.iter().take_while(|s| **s < bytes.len()).count());
        if starts.is_empty() || !starts.is_sorted() { Err(Trouble::Damaged) } else { Ok(Self { bytes, starts }) }
    }

    fn get(&self, n: usize) -> Option<&[u8]> {
        let from = *self.starts.get(n)?;
        self.bytes.get(from..self.starts.get(n + 1).copied().unwrap_or(self.bytes.len()))
    }

    /// For the pictures of the page.
    pub fn part(&self, name: &str) -> Option<Vec<u8>> {
        self.get(name.strip_prefix("record ")?.parse().ok()?).map(<[u8]>::to_vec)
    }

    fn is_picture(&self, n: usize) -> bool {
        self.get(n).is_some_and(|b| crate::viewer::kind::Kind::of(&b[..b.len().min(2048)], "").is_some())
    }
}

/// What the first record of a book says.
struct Head {
    /// The number of that record.
    base: usize,
    packed: usize,
    records: usize,
    version: usize,
    utf8: bool,
    /// The first picture.
    pictures: usize,
    huff: (usize, usize),
    /// What stands behind the text in each record.
    extra: usize,
    names: usize,
    pieces: usize,
    frames: usize,
    flows: usize,
    said: HashMap<usize, Vec<u8>>,
    title: Vec<u8>,
}

impl Head {
    fn read(all: &Records, base: usize) -> Result<Self> {
        let own = all.get(base).ok_or(Trouble::Damaged)?;
        let at = |n| long(own, n).unwrap_or(NONE);
        if short(own, 12).ok_or(Trouble::Damaged)? != 0 {
            return Err(Trouble::Protected);
        }
        let has = own.get(16..20) == Some(b"MOBI");
        let size = if has { at(20).min(own.len()) } else { 0 };
        // Behind its end stands something else.
        let within = |n: usize| if n + 4 <= 16 + size { at(n) } else { NONE };
        let version = if has { at(36) } else { 0 };
        let mut said = HashMap::new();
        if has && within(0x80) != NONE && at(0x80) & 0x40 != 0 && own.get(16 + size..20 + size) == Some(b"EXTH") {
            let mut from = 28 + size;
            for _ in 0..long(own, 24 + size).unwrap_or(0).min(2000) {
                let (Some(kind), Some(size)) = (long(own, from), long(own, from + 4)) else { break };
                let Some(value) = own.get(from + 8..from + size.max(8)) else { break };
                said.entry(kind).or_insert_with(|| value.to_vec());
                from += size.max(8);
            }
        }
        let title = if has { own.get(at(0x54)..at(0x54).saturating_add(at(0x58))).unwrap_or_default().to_vec() } else { Vec::new() };
        Ok(Self {
            base,
            packed: short(own, 0).ok_or(Trouble::Damaged)?,
            records: short(own, 8).ok_or(Trouble::Damaged)?,
            version,
            utf8: has && at(28) == 65001,
            pictures: within(0x6C),
            huff: (within(0x70), within(0x74)),
            extra: if version >= 5 && version != NONE && 0xF4 <= 16 + size { short(own, 0xF2).unwrap_or(0) } else { 0 },
            names: within(0xF4),
            pieces: within(0xF8),
            frames: within(0xFC),
            flows: within(0xC0),
            said,
            title,
        })
    }

    fn number(&self, kind: usize) -> Option<usize> {
        long(self.said.get(&kind)?, 0).filter(|n| *n != NONE)
    }

    fn text(&self, bytes: &[u8]) -> String {
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) if self.utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
        }
    }

    fn said(&self, kind: usize) -> String {
        crate::viewer::web::unescaped(self.said.get(&kind).map(|b| self.text(b)).unwrap_or_default().trim()).chars().take(300).collect()
    }
}

// --- The text ---

/// How much stands behind the text of a record.
fn behind(data: &[u8], extra: usize) -> usize {
    let mut less = 0;
    let mut flags = extra >> 1;
    while flags != 0 {
        if flags & 1 != 0 {
            let own = &data[..data.len() - less];
            let (mut size, mut bits) = (0, 0);
            for b in own.iter().rev().take(4) {
                size |= usize::from(b & 0x7F) << bits;
                bits += 7;
                if b & 0x80 != 0 {
                    break;
                }
            }
            less = (less + size).min(data.len());
        }
        flags >>= 1;
    }
    if extra & 1 != 0 && less < data.len() {
        less += usize::from(data[data.len() - less - 1] & 3) + 1;
    }
    less.min(data.len())
}

/// The simple way to pack: what came before is pointed at.
fn unpacked(data: &[u8], out: &mut Vec<u8>) {
    let from = out.len();
    let mut n = 0;
    while let Some(&b) = data.get(n) {
        n += 1;
        match b {
            1..=8 => {
                let end = (n + usize::from(b)).min(data.len());
                out.extend_from_slice(&data[n..end]);
                n = end;
            }
            0 | 9..=0x7F => out.push(b),
            0x80..=0xBF => {
                let Some(&next) = data.get(n) else { return };
                n += 1;
                let both = usize::from(b) << 8 | usize::from(next);
                let (far, count) = (both >> 3 & 0x7FF, (both & 7) + 3);
                if far == 0 || far > out.len() - from {
                    continue;
                }
                (0..count).for_each(|_| out.push(out[out.len() - far]));
            }
            _ => out.extend([b' ', b ^ 0x80]),
        }
    }
}

/// The other way: a dictionary for the whole book, and numbers of different lengths.
struct Huff<'a> {
    first: Vec<(u32, bool, u32)>,
    least: Vec<u32>,
    most: Vec<u32>,
    words: Vec<&'a [u8]>,
}

impl<'a> Huff<'a> {
    fn new(all: &'a Records, first: usize, count: usize) -> Option<Self> {
        let huff = all.get(first).filter(|h| h.starts_with(b"HUFF"))?;
        let (one, two) = (long(huff, 8)?, long(huff, 12)?);
        let at = |n: usize| long(huff, n).map(|n| n as u32);
        let highest = |value: u32, long: u32| ((u64::from(value) + 1) << (32 - long)).wrapping_sub(1) as u32;
        let first_bits = (0..256).map(|n| {
            let v = at(one + n * 4)?;
            let long = v & 0x1F;
            Some((long, v & 0x80 != 0, highest(v >> 8, long)))
        }).collect::<Option<Vec<_>>>()?;
        let (mut least, mut most) = (vec![0], vec![u32::MAX]);
        for n in 0..32 {
            let long = n as u32 + 1;
            least.push((u64::from(at(two + n * 8)?) << (32 - long)) as u32);
            most.push(highest(at(two + n * 8 + 4)?, long));
        }
        let mut words = Vec::new();
        for n in 1..count {
            let part = all.get(first + n).filter(|p| p.starts_with(b"CDIC"))?;
            let (phrases, bits) = (long(part, 8)?, long(part, 12)?.min(20));
            for n in 0..(1usize << bits).min(phrases.saturating_sub(words.len())) {
                words.push(part.get(16 + short(part, 16 + n * 2)?..)?);
            }
        }
        Some(Self { first: first_bits, least, most, words })
    }

    fn unpack(&self, data: &[u8], out: &mut Vec<u8>, deep: u32, most: usize) -> Option<()> {
        if deep > 32 {
            return None;
        }
        let all = data.len() * 8;
        let mut at = 0;
        while at < all && out.len() < most {
            let mut eight = [0; 8];
            let from = at / 8;
            let there = data.len().min(from + 8) - from;
            eight[..there].copy_from_slice(&data[from..from + there]);
            let code = (u64::from_be_bytes(eight) << (at % 8) >> 32) as u32;
            let (mut long, ends, mut highest) = self.first[(code >> 24) as usize];
            if !ends {
                while long < 32 && code < *self.least.get(long as usize)? {
                    long += 1;
                }
                highest = *self.most.get(long as usize)?;
            }
            if long == 0 {
                return None;
            }
            at += long as usize;
            if at > all {
                break;
            }
            let word = self.words.get((highest.wrapping_sub(code) >> (32 - long)) as usize)?;
            let size = short(word, 0)?;
            let own = word.get(2..2 + (size & 0x7FFF))?;
            // Most are packed themselves.
            if size & 0x8000 != 0 { out.extend_from_slice(own) } else { self.unpack(own, out, deep + 1, most)? }
        }
        Some(())
    }
}

fn text_of(all: &Records, head: &Head) -> Result<Vec<u8>> {
    let huff = match head.packed {
        1 | 2 => None,
        17480 => Some(Huff::new(all, head.base.saturating_add(head.huff.0), head.huff.1.min(10_000)).ok_or(Trouble::Damaged)?),
        _ => return Err(Trouble::Unknown),
    };
    let mut out = Vec::new();
    for n in 1..=head.records {
        let Some(data) = all.get(head.base + n) else { break };
        let data = &data[..data.len() - behind(data, head.extra)];
        match &huff {
            Some(huff) => if huff.unpack(data, &mut out, 0, super::MOST).is_none() { break },
            None if head.packed == 2 => unpacked(data, &mut out),
            None => out.extend_from_slice(data),
        }
        if out.len() > super::MOST {
            break;
        }
    }
    if out.is_empty() { Err(Trouble::Damaged) } else { Ok(out) }
}

// --- Tables ---

/// A number that ends with the byte whose highest bit is set.
fn next(data: &[u8], at: &mut usize) -> Option<usize> {
    let mut out = 0usize;
    for _ in 0..5 {
        let b = *data.get(*at)?;
        *at += 1;
        out = out << 7 | usize::from(b & 0x7F);
        if b & 0x80 != 0 {
            return Some(out);
        }
    }
    None
}

type Row = (Vec<u8>, HashMap<u8, Vec<usize>>);

/// The rows of a table, and the texts that they speak of by their place.
fn table(all: &Records, first: usize) -> Option<(Vec<Row>, HashMap<usize, Vec<u8>>)> {
    let head = all.get(first).filter(|h| h.starts_with(b"INDX"))?;
    let (size, parts, texts) = (long(head, 4)?, long(head, 24)?.min(20_000), long(head, 52)?.min(20_000));
    let kinds = head.get(size..).filter(|k| k.starts_with(b"TAGX"))?;
    let controls = long(kinds, 8)?.min(16);
    let kinds: Vec<[u8; 4]> = kinds.get(12..long(kinds, 4)?)?.chunks_exact(4).map(|k| [k[0], k[1], k[2], k[3]]).collect();
    let mut rows = Vec::new();
    for n in 1..=parts {
        let Some(part) = all.get(first + n).filter(|p| p.starts_with(b"INDX")) else { break };
        let (places, count) = (long(part, 20)?, long(part, 24)?.min(65_536));
        for n in 0..count {
            let from = short(part, places + 4 + n * 2)?;
            let to = if n + 1 < count { short(part, places + 6 + n * 2)? } else { places };
            let Some(row) = part.get(from..to) else { continue };
            rows.extend(read_row(row, controls, &kinds));
        }
        if rows.len() > 500_000 {
            break;
        }
    }
    let mut said = HashMap::new();
    for n in 0..texts {
        let Some(part) = all.get(first + parts + 1 + n) else { break };
        let mut at = 0;
        while at < part.len() {
            let from = at;
            let Some(size) = next(part, &mut at).filter(|s| *s > 0) else { break };
            let Some(text) = part.get(at..at + size) else { break };
            said.insert(from + (n << 16), text.to_vec());
            at += size;
        }
    }
    Some((rows, said))
}

fn read_row(row: &[u8], controls: usize, kinds: &[[u8; 4]]) -> Option<Row> {
    let size = usize::from(*row.first()?);
    let name = row.get(1..1 + size)?.to_vec();
    let mut control = 1 + size;
    let mut at = control + controls;
    // How many there are stands first, for all of them.
    let mut plan = Vec::new();
    for [kind, each, mask, end] in kinds {
        if *end == 1 {
            control += 1;
            continue;
        }
        let bits = *row.get(control)? & mask;
        if bits == 0 {
            continue;
        }
        plan.push(match () {
            _ if bits != *mask => (*kind, usize::from(bits >> mask.trailing_zeros()) * usize::from(*each), None),
            _ if mask.count_ones() > 1 => (*kind, 0, Some(next(row, &mut at)?)),
            _ => (*kind, usize::from(*each), None),
        });
    }
    let mut out = HashMap::new();
    for (kind, count, bytes) in plan {
        let end = bytes.map(|b| at + b);
        let mut values: Vec<usize> = Vec::new();
        while end.map_or(values.len() < count, |e| at < e) {
            values.push(next(row, &mut at)?);
        }
        out.insert(kind, values);
    }
    Some((name, out))
}

// --- The book ---

/// Numbers in links are written with 32 signs.
fn base32(text: &str) -> Option<usize> {
    usize::from_str_radix(text, 32).ok()
}

/// Names a place with an empty element, so that links find it. `at` are places in the text as it was.
fn marked(text: &[u8], places: &BTreeSet<usize>) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + places.len() * 24);
    let mut from = 0;
    for place in places.iter().take_while(|p| **p <= text.len()) {
        // Not in the middle of an element, but before it.
        let near = &text[place.saturating_sub(8192)..*place];
        let inside = near.iter().rposition(|b| matches!(b, b'<' | b'>')).filter(|n| near[*n] == b'<').map(|n| place - near.len() + n);
        let mut at = inside.unwrap_or(*place).max(from);
        while text.get(at).is_some_and(|b| b & 0xC0 == 0x80) {
            at += 1;
        }
        out.extend_from_slice(&text[from..at]);
        out.extend_from_slice(format!("<a id=\"pos{place}\"></a>").as_bytes());
        from = at;
    }
    out.extend_from_slice(&text[from..]);
    out
}

/// All numbers that stand behind a word in the text.
fn numbers<'a>(text: &'a [u8], word: &'static str) -> impl Iterator<Item = &'a str> {
    memchr::memmem::find_iter(text, word).filter_map(move |n| {
        let rest = &text[n + word.len()..(n + word.len() + 40).min(text.len())];
        let rest = std::str::from_utf8(rest).ok()?.trim_start_matches(['=', '"', '\'', ' ']);
        Some(&rest[..rest.find(|c: char| !c.is_ascii_alphanumeric() && c != ':').unwrap_or(rest.len())])
    })
}

pub fn read(bytes: Vec<u8>) -> Result<Office> {
    let all = Records::new(bytes)?;
    let old = Head::read(&all, 0)?;
    if old.version != 0 && old.version != NONE {
        let new = if old.version == 8 { Some(0) } else { old.number(121).filter(|n| *n > 0 && all.get(n - 1).is_some_and(|r| r.starts_with(b"BOUNDARY"))) };
        if let Some(base) = new {
            let made = if base == 0 { newer(&all, &old, &old) } else { Head::read(&all, base).and_then(|new| newer(&all, &new, &old)) };
            match made {
                Ok(book) => return finish(all, book, &old),
                Err(why) if base == 0 => return Err(why),
                // The older one in the same file may do.
                Err(_) => {}
            }
        }
    }
    let book = older(&all, &old)?;
    finish(all, book, &old)
}

struct Book {
    text: String,
    sheets: Vec<Rc<Sheet>>,
    chapters: Vec<(String, u8, String)>,
    format: &'static str,
    /// Of the newer kind, what is no page itself.
    flows: Vec<Vec<u8>>,
    /// Where a piece of the newer kind begins.
    pieces: Vec<usize>,
    /// Where the numbers of its pictures count from.
    pictures: Vec<usize>,
}

fn finish(all: Records, book: Book, head: &Head) -> Result<Office> {
    let mut about = about(book.format);
    about.title = [head.said(503), head.text(&head.title).trim().to_owned()].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
    about.author = head.said(100);
    let mut weaver = weaver();
    weaver.sheets = book.sheets.clone();
    if head.version == 0 || head.version == NONE {
        super::plain(&mut weaver, &book.text);
        let (page, loose) = weaver.done(Vec::new(), None);
        return done(page, Parts { loose, ..Default::default() }, about);
    }
    let picture = |n: usize| book.pictures.iter().map(|first| first.saturating_add(n)).find(|n| all.is_picture(*n)).map(|n| format!("record {n}"));
    let embedded = |link: &str| base32(link.split(['?', '&', '"', '\'', ')']).next()?).and_then(|n| picture(n.checked_sub(1)?));
    let mut drawn: HashMap<String, Vec<u8>> = HashMap::new();
    weaver.weave(&book.text, &mut |ask| match ask {
        Ask::Link(to) => {
            if let Some(place) = to.strip_prefix("filepos:") {
                return Some(format!("##pos{}", place.trim().parse::<usize>().ok()?));
            }
            if let Some(place) = to.strip_prefix("kindle:pos:fid:") {
                return Some(format!("##pos{}", piece_place(&book.pieces, place)?));
            }
            let small = to.to_ascii_lowercase();
            ["http://", "https://", "mailto:"].iter().any(|s| small.starts_with(s)).then(|| to.to_owned()).or_else(|| to.strip_prefix('#').map(|id| format!("##{}", from_address(id))))
        }
        Ask::Picture(from) => {
            if let Some(n) = from.strip_prefix("recindex:") {
                return picture(n.trim().parse::<usize>().ok()?.checked_sub(1)?);
            }
            if let Some(n) = from.strip_prefix("kindle:embed:") {
                return embedded(n);
            }
            // A drawing, which mostly only holds a picture.
            let n = base32(from.strip_prefix("kindle:flow:")?.split('?').next()?)?;
            let flow = book.flows.get(n)?;
            let text = String::from_utf8_lossy(flow);
            if let Some(n) = text.find("kindle:embed:") {
                return embedded(&text[n + 13..]);
            }
            let name = format!("flow {n}.svg");
            drawn.insert(name.clone(), flow.clone());
            Some(name)
        }
    });
    if book.text.len() >= super::MOST {
        weaver.maker.cut();
    }
    let front = head.number(201).and_then(&picture).map(|from| Shown { from, about: String::new(), link: None, size: None });
    let (page, mut loose) = weaver.done(book.chapters.clone(), front);
    loose.extend(drawn);
    done(page, Parts { loose, records: Some(all), ..Default::default() }, about)
}

/// The place that a link of the newer kind tells: the number of a piece, and how far on from its beginning.
fn piece_place(pieces: &[usize], link: &str) -> Option<usize> {
    let (piece, far) = link.split_once(":off:")?;
    let far = far.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
    Some(*pieces.get(base32(piece)?)? + base32(far)?)
}

fn named(head: &Head, said: &HashMap<usize, Vec<u8>>, row: &Row) -> Option<(String, u8)> {
    let name = head.text(said.get(row.1.get(&3)?.first()?)?);
    let name = crate::viewer::web::unescaped(&name).split_whitespace().collect::<Vec<_>>().join(" ");
    let deep = row.1.get(&4).and_then(|d| d.first()).copied().unwrap_or(0).min(8) as u8;
    (!name.is_empty()).then_some((name, deep))
}

fn older(all: &Records, head: &Head) -> Result<Book> {
    let text = text_of(all, head)?;
    let mut places: BTreeSet<usize> = numbers(&text, "filepos").filter_map(|n| n.parse().ok()).collect();
    let mut chapters = Vec::new();
    if head.names != NONE
        && let Some((rows, said)) = table(all, head.base + head.names)
    {
        for row in &rows {
            if let (Some((name, deep)), Some(at)) = (named(head, &said, row), row.1.get(&1).and_then(|p| p.first())) {
                places.insert(*at);
                chapters.push((*at, (name, deep, format!("#pos{at}"))));
            }
        }
    }
    chapters.sort_by_key(|c| c.0);
    let text = head.text(&marked(&text, &places));
    let format = if head.version == 0 || head.version == NONE { "PalmDOC" } else { "MOBI" };
    Ok(Book { text, sheets: Vec::new(), chapters: chapters.into_iter().map(|c| c.1).collect(), format, flows: Vec::new(), pieces: Vec::new(), pictures: vec![head.pictures] })
}

fn newer(all: &Records, head: &Head, first: &Head) -> Result<Book> {
    let raw = text_of(all, head)?;
    // The first part is the text, and the others are styles and drawings.
    let mut flows = Vec::new();
    if head.flows != NONE
        && let Some(list) = all.get(head.base + head.flows).filter(|l| l.starts_with(b"FDST"))
    {
        for n in 0..long(list, 8).unwrap_or(0).min(20_000) {
            let (Some(from), Some(to)) = (long(list, 12 + n * 8), long(list, 16 + n * 8)) else { break };
            flows.push(raw.get(from..to.min(raw.len())).unwrap_or_default().to_vec());
        }
    }
    if flows.is_empty() {
        flows.push(raw);
    }
    let text = std::mem::take(&mut flows[0]);
    let number = |bytes: &[u8]| std::str::from_utf8(bytes).ok()?.trim().parse::<usize>().ok();
    let list = |at: usize| if at == NONE { None } else { table(all, head.base + at) };
    let pieces: Vec<(usize, usize)> = list(head.pieces).map(|t| t.0.iter().map(|r| (number(&r.0).unwrap_or(0), r.1.get(&6).and_then(|v| v.get(1)).copied().unwrap_or(0))).collect()).unwrap_or_default();
    let frames: Vec<(usize, usize, usize)> = list(head.frames).map(|t| t.0.iter().filter_map(|r| {
        let place = r.1.get(&6)?;
        Some((*r.1.get(&1)?.first()?, *place.first()?, *place.get(1)?))
    }).collect()).unwrap_or_default();
    let text = together(&text, &frames, &pieces).unwrap_or(text);
    let pieces: Vec<usize> = pieces.into_iter().map(|p| p.0).collect();
    let mut places: BTreeSet<usize> = numbers(&text, "kindle:pos:fid:").filter_map(|l| piece_place(&pieces, l)).collect();
    let mut chapters = Vec::new();
    if let Some((rows, said)) = list(head.names) {
        for row in &rows {
            let place = row.1.get(&6).and_then(|p| Some(pieces.get(*p.first()?)? + p.get(1)?)).or_else(|| row.1.get(&1).and_then(|p| p.first()).copied());
            if let (Some((name, deep)), Some(at)) = (named(head, &said, row), place) {
                places.insert(at);
                chapters.push((at, (name, deep, format!("#pos{at}"))));
            }
        }
    }
    chapters.sort_by_key(|c| c.0);
    let text = head.text(&marked(&text, &places));
    let is_style = |flow: &&Vec<u8>| !flow.trim_ascii_start().starts_with(b"<");
    let sheets = flows.iter().skip(1).filter(is_style).map(|f| Rc::new(Sheet::read(&String::from_utf8_lossy(f)))).collect();
    // Of two books in one file the pictures stand with the first.
    let pictures = [first.pictures, head.base.saturating_add(head.pictures)].into_iter().filter(|p| *p < NONE).collect();
    Ok(Book { text, sheets, chapters: chapters.into_iter().map(|c| c.1).collect(), format: "AZW3", flows, pieces, pictures })
}

/// Puts the pieces into their frames. A piece says at which place of the whole text it goes in.
fn together(text: &[u8], frames: &[(usize, usize, usize)], pieces: &[(usize, usize)]) -> Option<Vec<u8>> {
    if frames.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(text.len());
    let mut pieces = pieces.iter();
    for (count, from, size) in frames {
        let mut at = from.checked_add(*size)?;
        let begun = out.len();
        // What is put in stands behind what was put in before, so nothing is moved more than once for a usual book.
        let frame = text.get(*from..at)?;
        out.extend_from_slice(frame);
        for (place, size) in pieces.by_ref().take(*count) {
            let piece = text.get(at..at.checked_add(*size)?)?;
            let into = (begun + place.checked_sub(*from)?).min(out.len());
            out.splice(into..into, piece.iter().copied());
            at += size;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_text_comes_out() {
        let mut out = Vec::new();
        // Letters, a blank with a letter, some as they are, and a piece of what came before.
        unpacked(&[b'a', b'b', b'c', 0x80 | b'd', 2, 0xC3, 0xA9, 0x80, 7 << 3 | 1, 0], &mut out);
        assert_eq!(out, b"abc d\xC3\xA9abc \0");
        unpacked(&[0x80, 0x08, 0xBF], &mut out);
        assert_eq!(out.len(), 12, "what leads nowhere is left out");
        assert_eq!((behind(&[1, 2, 3, 0x83], 2), behind(&[1, 2, 0x82, 1], 1), behind(&[1, 2, 0x82], 3), behind(&[], 0xFF)), (3, 2, 3, 0));
        assert_eq!(behind(&[0x01, 0x02], 2), 2, "never more than there is");
    }

    #[test]
    fn numbers_and_places_are_read() {
        let mut at = 0;
        assert_eq!((next(&[0x04, 0x22, 0x91, 0x81], &mut at), at), (Some(0x11111), 3));
        assert_eq!(next(&[1, 1, 1, 1, 1, 0x81], &mut 0), None);
        assert_eq!((base32("0010"), base32("V")), (Some(32), Some(31)));
        assert_eq!(piece_place(&[100, 200], "0001:off:000000000A"), Some(210));
        let places = BTreeSet::from([4, 9, 99]);
        assert_eq!(marked(b"ab<b x>\xC3\xA9f", &places), b"ab<a id=\"pos4\"></a><b x>\xC3\xA9<a id=\"pos9\"></a>f".to_vec());
        assert_eq!(numbers(b"<a filepos=0000000012 ><a filepos=\"7\">", "filepos").collect::<Vec<_>>(), ["0000000012", "7"]);
    }

    #[test]
    fn pieces_go_into_their_frames() {
        // Two frames: the first with two pieces, and one without any.
        let text = b"<p></p>onetwo<i></i>";
        assert_eq!(together(text, &[(2, 0, 7), (0, 13, 7)], &[(3, 3), (6, 3)]).unwrap(), b"<p>onetwo</p><i></i>");
        assert_eq!(together(text, &[(1, 0, 7)], &[(3, 300)]), None);
    }
}
