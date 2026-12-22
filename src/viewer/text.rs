//! Texts of any length. Only the part that is asked for is read, and where the rows begin is noted little by little, so
//! that a file of many gigabytes opens as fast as a small one.

use super::fold;
use super::{Result, Trouble};
use encoding_rs::Encoding;
use memchr::{memchr, memmem};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::time::{Duration, Instant};

/// Bytes that are held, or an open file.
pub enum Store {
    File(File, u64),
    Bytes(Vec<u8>),
}

impl Store {
    pub fn of(file: File) -> Result<Self> {
        let long = file.metadata().map_err(|e| Trouble::of(&e))?.len();
        Ok(Self::File(file, long))
    }

    pub fn long(&self) -> u64 {
        match self {
            Self::File(_, long) => *long,
            Self::Bytes(bytes) => bytes.len() as u64,
        }
    }

    /// Fewer than `most` only at the end.
    pub fn read(&self, at: u64, most: usize) -> Result<Vec<u8>> {
        use std::os::windows::fs::FileExt;
        let most = (self.long().saturating_sub(at)).min(most as u64) as usize;
        match self {
            Self::Bytes(bytes) => Ok(bytes[(at as usize).min(bytes.len())..][..most].to_vec()),
            Self::File(file, _) => {
                let mut out = vec![0; most];
                let mut had = 0;
                while had < most {
                    match file.seek_read(&mut out[had..], at + had as u64) {
                        // It became shorter meanwhile.
                        Ok(0) => break,
                        Ok(n) => had += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(Trouble::of(&e)),
                    }
                }
                out.truncate(had);
                Ok(out)
            }
        }
    }
}

/// How the letters are stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coding {
    Known(&'static Encoding),
    /// That of old DOS programs, with frames and blocks to draw with.
    Dos,
}

pub const DOS: &str = "IBM437";

/// What can be chosen: what it is called, and what it is for.
pub const CODINGS: [(&str, &str); 17] = [
    ("UTF-8", "UTF-8"),
    ("UTF-16LE", "UTF-16"),
    ("UTF-16BE", "UTF-16, large end first"),
    ("windows-1256", "Arabic and Farsi (Windows)"),
    ("windows-1252", "Western Europe (Windows)"),
    ("windows-1250", "Central Europe (Windows)"),
    ("windows-1251", "Cyrillic (Windows)"),
    ("windows-1253", "Greek (Windows)"),
    ("windows-1254", "Turkish (Windows)"),
    ("windows-1255", "Hebrew (Windows)"),
    ("KOI8-R", "Russian (KOI8)"),
    ("Shift_JIS", "Japanese (Shift JIS)"),
    ("EUC-JP", "Japanese (EUC)"),
    ("gb18030", "Chinese (GB 18030)"),
    ("Big5", "Chinese (Big5)"),
    ("EUC-KR", "Korean"),
    (DOS, "DOS, with frames"),
];

/// The upper half of the letters of DOS.
const UPPER: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

impl Coding {
    pub fn named(name: &str) -> Option<Self> {
        if name == DOS { Some(Self::Dos) } else { Encoding::for_label(name.as_bytes()).map(Self::Known) }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dos => DOS,
            Self::Known(e) => e.name(),
        }
    }

    /// Two bytes for each letter.
    fn is_wide(self) -> bool {
        matches!(self, Self::Known(e) if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE)
    }

    pub fn text(self, bytes: &[u8]) -> String {
        match self {
            Self::Known(e) => e.decode_without_bom_handling(bytes).0.into_owned(),
            Self::Dos => {
                let upper: Vec<char> = UPPER.chars().collect();
                bytes.iter().map(|b| if *b < 128 { *b as char } else { upper[*b as usize - 128] }).collect()
            }
        }
    }

    /// The first of the bytes that are the letters of a text, by the mark at its start, and how long that is.
    fn marked(bytes: &[u8]) -> Option<(Self, usize)> {
        Encoding::for_bom(bytes).map(|(e, long)| (Self::Known(e), long))
    }

    /// What it most likely is. Nothing for what is no text at all.
    pub fn guess(store: &Store, name: &str) -> Result<Option<(Self, usize)>> {
        const PART: usize = 256 << 10;
        let head = store.read(0, PART)?;
        if let Some(marked) = Self::marked(&head) {
            return Ok(Some(marked));
        }
        if let Some(wide) = wide(&head) {
            return Ok(Some((Self::Known(wide), 0)));
        }
        let end = super::kind::ending(name);
        // Some programs fill their logs up with zeros.
        let zeros = head.iter().filter(|b| **b == 0).count();
        if zeros > 0 && !(super::kind::is_text(name) && zeros < head.len() / 2) {
            return Ok(None);
        }
        // Texts have few of the signs that no key makes.
        let odd = head.iter().filter(|b| **b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B | 0x08 | 0)).count();
        if odd > head.len() / 50 + 2 && !matches!(end.as_str(), "nfo" | "diz" | "log" | "ans" | "asc") {
            return Ok(None);
        }
        // A large one may begin with plain letters only, so its middle and its end are asked too.
        let long = store.long();
        let mut parts = vec![head];
        if long > PART as u64 {
            for at in [long / 2, long.saturating_sub(PART as u64)] {
                let part = store.read(at.max(PART as u64), PART)?;
                // It may begin in the middle of a letter.
                let from = part.iter().take(4).take_while(|b| **b & 0xC0 == 0x80).count();
                parts.push(part[from..].to_vec());
            }
        }
        // Some broken places do not make it another kind, when all others are right.
        let (mut right, mut wrong) = (0, 0);
        for part in &parts {
            let mut left = part.len();
            for chunk in part.utf8_chunks() {
                right += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
                left -= chunk.valid().len() + chunk.invalid().len();
                let was_cut = left == 0 && part.len() + 4 > PART;
                wrong += usize::from(!chunk.invalid().is_empty() && !was_cut);
            }
        }
        if wrong == 0 || wrong * 20 < right {
            return Ok(Some((Self::Known(encoding_rs::UTF_8), 0)));
        }
        if matches!(end.as_str(), "nfo" | "diz") {
            return Ok(Some((Self::Dos, 0)));
        }
        let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
        let count = parts.len();
        for (n, part) in parts.iter().enumerate() {
            detector.feed(part, n + 1 == count);
        }
        let guess = detector.guess(None, chardetng::Utf8Detection::Allow);
        // Signs that no key makes, and no name of a text: it is something else.
        if odd > 0 && !super::kind::is_text(name) {
            return Ok(None);
        }
        Ok(Some((Self::Known(guess), 0)))
    }
}

/// Letters of two bytes without a mark. Most texts have many whose upper half is the same: that of Latin letters, or of spaces.
fn wide(head: &[u8]) -> Option<&'static Encoding> {
    if head.len() < 4 || head.len() % 2 == 1 && head.len() < 256 {
        return None;
    }
    let pairs = head.len() / 2;
    let zeros = |of: usize| head.chunks_exact(2).filter(|p| p[of] == 0).count();
    let (first, second) = (zeros(0), zeros(1));
    let breaks = |a: u8, b: u8| head.chunks_exact(2).filter(|p| p[0] == a && p[1] == b).count();
    match () {
        _ if second * 10 > pairs && first * 50 < pairs && (second * 2 > pairs || breaks(b'\n', 0) + breaks(b' ', 0) > pairs / 50) => Some(encoding_rs::UTF_16LE),
        _ if first * 10 > pairs && second * 50 < pairs && (first * 2 > pairs || breaks(0, b'\n') + breaks(0, b' ') > pairs / 50) => Some(encoding_rs::UTF_16BE),
        _ => None,
    }
}

/// A line, or a part of a very long one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// From 0.
    pub line: u32,
    /// It begins the line, and ends it.
    pub first: bool,
    pub last: bool,
    pub text: String,
}

/// The first letter that was found, and the one after the last, in a row.
pub type Hit = (u32, u32, u32);

/// What is known so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub rows: u32,
    pub lines: u32,
    /// How much of it was looked through, of 1.
    pub share: f32,
    pub done: bool,
}

/// How long a row may be, in bytes.
pub const CUT: usize = 4096;
/// The place of every so many rows is noted.
pub const STEP: u32 = 64;

pub struct Text {
    pub store: Store,
    pub coding: Coding,
    /// The first letter, after the mark.
    start: u64,
    /// What ends a line. Only very old Macs did it with the other sign.
    turn: u8,
    marks: Vec<(u64, u32)>,
    /// The next row, the line that it belongs to, and whether it begins that.
    rows: u32,
    line: u32,
    first: bool,
    next: u64,
    pub done: bool,
}

/// One row in some bytes: where its text ends, where the next one begins, and whether the line ends there.
struct Cut {
    to: usize,
    next: usize,
    last: bool,
}

impl Text {
    pub fn new(store: Store, coding: Coding, start: usize) -> Result<Self> {
        let mut text = Self { store, coding, start: start as u64, turn: b'\n', marks: Vec::new(), rows: 0, line: 0, first: true, next: start as u64, done: false };
        let head = text.store.read(text.start, 64 << 10)?;
        let has = |sign: u8| head.contains(&sign);
        if has(b'\r') && !has(b'\n') {
            text.turn = b'\r';
        }
        Ok(text)
    }

    pub fn known(&self) -> Known {
        let long = self.store.long().max(1);
        Known { rows: self.rows, lines: self.line + u32::from(!self.first), share: if self.done { 1.0 } else { (self.next as f64 / long as f64).min(0.999) as f32 }, done: self.done }
    }

    /// The row at the start of these bytes. `end` tells that no more follow.
    fn cut(&self, bytes: &[u8], end: bool) -> Option<Cut> {
        let within = &bytes[..bytes.len().min(CUT)];
        if self.coding.is_wide() {
            let big = self.coding == Coding::Known(encoding_rs::UTF_16BE);
            let sign = |p: &[u8]| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) };
            if let Some(n) = within.chunks_exact(2).position(|p| sign(p) == u16::from(self.turn)) {
                let to = 2 * n;
                let bare = if to >= 2 && self.turn == b'\n' && sign(&within[to - 2..]) == 13 { to - 2 } else { to };
                return Some(Cut { to: bare, next: to + 2, last: true });
            }
            if bytes.len() <= CUT {
                return (end && !bytes.is_empty()).then_some(Cut { to: bytes.len(), next: bytes.len(), last: true });
            }
            // Not between the halves of one sign.
            let to = if (0xD800..0xDC00).contains(&sign(&within[CUT - 2..])) { CUT - 2 } else { CUT };
            return Some(Cut { to, next: to, last: false });
        }
        if let Some(n) = memchr(self.turn, within) {
            let to = if n > 0 && self.turn == b'\n' && within[n - 1] == b'\r' { n - 1 } else { n };
            return Some(Cut { to, next: n + 1, last: true });
        }
        if bytes.len() <= CUT {
            return (end && !bytes.is_empty()).then_some(Cut { to: bytes.len(), next: bytes.len(), last: true });
        }
        // Rather after a space than inside of a word.
        let space = within[CUT - 256..].iter().rposition(|b| *b == b' ').map(|n| CUT - 256 + n + 1);
        let to = space.unwrap_or_else(|| match self.coding {
            Coding::Known(e) if e == encoding_rs::UTF_8 => (CUT - 3..=CUT).rev().find(|n| bytes[*n] & 0xC0 != 0x80).unwrap_or(CUT),
            Coding::Known(e) if !e.is_single_byte() => {
                // Those of two bytes begin with one of the upper half.
                let mut at = 0;
                while at < CUT - 1 {
                    at += if bytes[at] >= 0x81 && !(0xA1..=0xDF).contains(&bytes[at]) || bytes[at] >= 0x81 && e != encoding_rs::SHIFT_JIS { 2 } else { 1 };
                }
                at
            }
            _ => CUT,
        });
        Some(Cut { to, next: to, last: false })
    }

    /// Goes on noting where the rows begin, for so long.
    pub fn grow(&mut self, time: Duration) -> Result<()> {
        const PART: usize = 1 << 20;
        let begun = Instant::now();
        while !self.done {
            let bytes = self.store.read(self.next, PART)?;
            let end = bytes.len() < PART;
            let mut at = 0;
            while let Some(cut) = if !end && bytes.len() - at <= CUT { None } else { self.cut(&bytes[at..], end) } {
                if self.rows % STEP == 0 {
                    self.marks.push((self.next + at as u64, if self.first { self.line << 1 | 1 } else { self.line << 1 }));
                }
                at += cut.next;
                self.rows += 1;
                self.first = cut.last;
                self.line += u32::from(cut.last);
                if self.rows == u32::MAX || self.line >= u32::MAX >> 1 {
                    (self.done, self.next) = (true, self.next + at as u64);
                    return Ok(());
                }
            }
            self.next += at as u64;
            if end {
                self.done = true;
            } else if begun.elapsed() >= time {
                break;
            }
        }
        Ok(())
    }

    /// Until the row is known, or there are no more.
    fn reach(&mut self, row: u32) -> Result<()> {
        while self.rows <= row && !self.done {
            self.grow(Duration::ZERO)?;
        }
        Ok(())
    }

    /// Hands out rows, as bytes, until it is told to stop with `false`.
    fn walk(&mut self, from: u32, mut each: impl FnMut(&Self, u32, u32, bool, bool, &[u8]) -> bool) -> Result<()> {
        self.reach(from)?;
        let Some(&(mut at, line)) = self.marks.get((from / STEP) as usize) else { return Ok(()) };
        let (mut line, mut first) = (line >> 1, line & 1 == 1);
        let mut row = from - from % STEP;
        loop {
            let bytes = self.store.read(at, 256 << 10)?;
            let end = at + bytes.len() as u64 >= self.store.long();
            let mut here = 0;
            while let Some(cut) = if !end && bytes.len() - here <= CUT { None } else { self.cut(&bytes[here..], end) } {
                if row >= from && !each(self, row, line, first, cut.last, &bytes[here..here + cut.to]) {
                    return Ok(());
                }
                here += cut.next;
                row += 1;
                first = cut.last;
                line += u32::from(cut.last);
            }
            at += here as u64;
            if end || here == 0 {
                return Ok(());
            }
        }
    }

    pub fn rows(&mut self, from: u32, count: u32) -> Result<Vec<Row>> {
        let mut all = Vec::new();
        self.walk(from, |text, _, line, first, last, bytes| {
            all.push(Row { line, first, last, text: shown(text.coding.text(bytes)) });
            (all.len() as u32) < count
        })?;
        Ok(all)
    }

    /// Looks for words from this row on, for so long. Returns the first row that was not looked through.
    pub fn find(&mut self, asked: &[char], from: u32, most: usize, time: Duration) -> Result<(Vec<Hit>, u32)> {
        let begun = Instant::now();
        let mut found = Vec::new();
        let mut next = from;
        // Plain words in plain rows are compared as they are.
        let plain: Option<Vec<u8>> = asked.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_').then(|| asked.iter().map(|c| *c as u8).collect());
        let finder = plain.as_ref().filter(|_| !self.coding.is_wide()).map(memmem::Finder::new);
        let mut small = Vec::new();
        // The longest part without a space. Where not even that is, nothing is.
        let needle: String = asked.split(|c| c.is_whitespace()).max_by_key(|w| w.len()).unwrap_or_default().iter().collect();
        let needle = memmem::Finder::new(needle.as_bytes()).into_owned();
        // A few thousand rows at once are passed over.
        const MARKS: usize = 128;
        let mut start = from;
        while !self.coding.is_wide() && needle.needle().len() > 0 && start % STEP == 0 {
            let row = start.saturating_add(MARKS as u32 * STEP);
            self.reach(row)?;
            let mark = (start / STEP) as usize;
            let (Some(a), Some(b)) = (self.marks.get(mark), self.marks.get(mark + MARKS)) else { break };
            let long = (b.0 - a.0) as usize;
            if long > 8 << 20 {
                break;
            }
            small = self.store.read(a.0, long)?;
            // Letters of other languages are compared one by one.
            if !small.is_ascii() || needle.needle().is_ascii() && { small.make_ascii_lowercase(); needle.find(&small).is_some() } {
                break;
            }
            (start, next) = (row, row);
            if begun.elapsed() >= time {
                return Ok((found, next));
            }
        }
        // It comes back here after this part, to pass over the next ones.
        let last = start - start % STEP + MARKS as u32 * STEP - 1;
        self.walk(start, |text, row, _, _, _, bytes| {
            next = row + 1;
            match &finder {
                Some(finder) if bytes.is_ascii() => {
                    small.clear();
                    small.extend(bytes.iter().map(u8::to_ascii_lowercase));
                    found.extend(finder.find_iter(&small).map(|n| (row, n as u32, (n + asked.len()) as u32)));
                }
                _ => {
                    let letters: Vec<char> = text.coding.text(bytes).chars().collect();
                    found.extend(fold::places(asked, &letters).into_iter().map(|(a, b)| (row, a, b)));
                }
            }
            found.len() < most && row != last && (row % 256 != 255 || begun.elapsed() < time)
        })?;
        // Many short answers would take their time as well.
        if next == last.wrapping_add(1) && begun.elapsed() < time && found.len() < most {
            let left = time - begun.elapsed();
            let (more, after) = self.find(asked, next, most - found.len(), left)?;
            found.extend(more);
            next = after;
        }
        Ok((found, next))
    }

    /// The row in which a line begins, or the last one there is.
    pub fn row_of(&mut self, line: u32) -> Result<u32> {
        while self.line <= line && !self.done {
            self.grow(Duration::ZERO)?;
        }
        let mark = self.marks.partition_point(|m| m.1 >> 1 < line || m.1 == line << 1 | 1).saturating_sub(1);
        let mut found = 0;
        self.walk(mark as u32 * STEP, |_, row, own, _, _, _| {
            found = row;
            own < line
        })?;
        Ok(found)
    }

    /// The last of the rows below this one that stand further in.
    pub fn fold_end(&mut self, row: u32) -> Result<u32> {
        const LONG: Duration = Duration::from_secs(4);
        let begun = Instant::now();
        let mut own = None;
        let mut end = row;
        self.walk(row, |text, at, _, first, _, bytes| {
            let line = text.coding.text(bytes);
            let Some(deep) = deep(&line).filter(|_| first) else { return begun.elapsed() < LONG };
            match own {
                None => own = Some(deep),
                Some(own) if deep <= own => return false,
                Some(_) => end = at,
            }
            at % 1024 != 1023 || begun.elapsed() < LONG
        })?;
        Ok(end)
    }

    /// The text between two places, each a row and the letters before it there.
    pub fn between(&mut self, from: (u32, u32), to: (u32, u32), most: usize) -> Result<String> {
        let mut out = String::new();
        self.walk(from.0, |text, row, _, _, last, bytes| {
            if row > to.0 {
                return false;
            }
            let line = text.coding.text(bytes);
            let skip = if row == from.0 { from.1 as usize } else { 0 };
            let end = if row == to.0 { to.1 as usize } else { usize::MAX };
            out.extend(line.chars().take(end).skip(skip));
            if row < to.0 && last {
                out.push_str("\r\n");
            }
            row < to.0 && out.len() < most
        })?;
        Ok(out)
    }

    /// What ends its lines.
    pub fn ends(&self) -> Result<&'static str> {
        let head = self.store.read(self.start, 64 << 10)?;
        let both: &[u8] = if self.coding.is_wide() { b"\r\0\n" } else { b"\r\n" };
        Ok(match () {
            _ if self.turn == b'\r' => "CR (old Mac)",
            _ if memmem::find(&head, both).is_some() => "CR LF (Windows)",
            _ => "LF (Unix)",
        })
    }
}

/// How far in a line stands. Nothing for an empty one.
pub fn deep(line: &str) -> Option<u32> {
    let mut deep = 0;
    for c in line.chars() {
        match c {
            ' ' => deep += 1,
            '\t' => deep += 4,
            c if c.is_whitespace() => {}
            _ => return Some(deep),
        }
    }
    None
}

/// Signs that no font has become little pictures of their names.
fn shown(text: String) -> String {
    if !text.bytes().any(|b| b < 32 && b != b'\t' || b == 127) {
        return text;
    }
    text.chars().map(|c| match c {
        '\t' => c,
        '\0'..='\x1F' => char::from_u32(0x2400 + c as u32).unwrap_or(' '),
        '\x7F' => '\u{2421}',
        c => c,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8], name: &str) -> Text {
        let store = Store::Bytes(bytes.to_vec());
        let (coding, start) = Coding::guess(&store, name).unwrap().expect("no text");
        Text::new(store, coding, start).unwrap()
    }

    fn lines(text: &mut Text) -> Vec<String> {
        text.rows(0, 1000).unwrap().into_iter().map(|r| r.text).collect()
    }

    fn wide(text: &str, big: bool) -> Vec<u8> {
        text.encode_utf16().flat_map(|n| if big { n.to_be_bytes() } else { n.to_le_bytes() }).collect()
    }

    #[test]
    fn letters_are_known_by_themselves() {
        let farsi = "سلام، این یک متن فارسی است.\nکتاب‌های خوب را بخوان.\nپایان گزارش چهارم";
        let of = |bytes: &[u8]| { let mut t = text(bytes, "a.txt"); (t.coding.name(), lines(&mut t)) };
        let all: Vec<String> = farsi.lines().map(str::to_owned).collect();
        assert_eq!(of(farsi.as_bytes()), ("UTF-8", all.clone()));
        assert_eq!(of(&[b"\xEF\xBB\xBF", farsi.as_bytes()].concat()), ("UTF-8", all.clone()));
        assert_eq!(of(&[b"\xFF\xFE", &wide(farsi, false)[..]].concat()), ("UTF-16LE", all.clone()));
        assert_eq!(of(&[b"\xFE\xFF", &wide(farsi, true)[..]].concat()), ("UTF-16BE", all.clone()));
        let broken = [farsi.as_bytes(), b"\n\xFF"].concat();
        assert_eq!(of(&broken).0, "UTF-8");
        let latin = "Some words\r\nand more of them\r\n";
        assert_eq!(of(&wide(latin, false)), ("UTF-16LE", vec!["Some words".into(), "and more of them".into()]));
        assert_eq!(of(&wide(latin, true)).0, "UTF-16BE");
        let old = "سلام اين يك متن عربي است و بايد شناخته شود\nكتاب خوب را بخوان";
        let (bytes, _, lost) = encoding_rs::WINDOWS_1256.encode(old);
        assert!(!lost);
        assert_eq!(of(&bytes), ("windows-1256", old.lines().map(str::to_owned).collect()));
        let (bytes, ..) = encoding_rs::WINDOWS_1252.encode("Déjà vu à la forêt, où l'été s'achève.\nGrößer als früher");
        assert_eq!(of(&bytes), ("windows-1252", vec!["Déjà vu à la forêt, où l'été s'achève.".into(), "Größer als früher".into()]));
        assert_eq!(lines(&mut text(b"\xC9\xCD\xBB\r\n\xBA \xBA", "a.nfo")), ["╔═╗", "║ ║"]);
    }

    #[test]
    fn what_is_no_text_is_told() {
        let no = |bytes: &[u8], name| Coding::guess(&Store::Bytes(bytes.to_vec()), name).unwrap().is_none();
        assert!(no(b"MZ\x90\0\x03\0\0\0\x04\0\0\0\xFF\xFF\0\0\xB8", "a.exe") && no(&[1, 2, 3, 4, 5, 6, 7, 200, 201, 14, 15, 16], "a"));
        assert!(!no(b"all fine\0\0\0", "a.log") && !no(b"plain", "README") && !no(b"", "a.txt"));
    }

    #[test]
    fn rows_begin_where_lines_do() {
        let of = |bytes: &[u8]| lines(&mut text(bytes, "a.txt"));
        assert_eq!(of(b"a\r\n\nb\n"), ["a", "", "b"]);
        assert_eq!(of(b"a\rb\rc"), ["a", "b", "c"]);
        assert_eq!(of(b"one\0two\x1Bx"), ["one\u{2400}two\u{241B}x"]);
        assert!(of(b"").is_empty());
        let mut t = text(b"a\nb", "a.txt");
        t.grow(Duration::ZERO).unwrap();
        assert_eq!(t.known(), Known { rows: 2, lines: 2, share: 1.0, done: true });
    }

    #[test]
    fn very_long_lines_are_cut_between_letters() {
        for (long, coding) in [("سلام".repeat(5000), "UTF-8"), ("😀a".repeat(9000), "UTF-16LE"), ("日本".repeat(6000), "Shift_JIS"), ("some words ".repeat(3000), "UTF-8")] {
            let whole = format!("first\n{long}\nlast");
            let coding = Coding::named(coding).unwrap();
            let bytes = match coding {
                Coding::Known(e) if e == encoding_rs::UTF_16LE => wide(&whole, false),
                Coding::Known(e) => e.encode(&whole).0.into_owned(),
                Coding::Dos => unreachable!(),
            };
            let mut t = Text::new(Store::Bytes(bytes), coding, 0).unwrap();
            let rows = t.rows(0, 1000).unwrap();
            assert_eq!(rows.iter().filter(|r| r.line == 1).map(|r| &r.text[..]).collect::<String>(), long);
            assert!(rows.len() > 5 && rows[1].first && !rows[1].last && !rows[2].first, "{}", rows.len());
            assert_eq!((rows[rows.len() - 1].line, &rows[rows.len() - 1].text[..]), (2, "last"));
        }
    }

    #[test]
    fn any_part_can_be_read() {
        let whole: String = (0..100_000).map(|n| format!("row {n}{}\n", if n % 1000 == 7 { "x".repeat(9000) } else { String::new() })).collect();
        let mut t = text(whole.as_bytes(), "a.log");
        let line = |t: &mut Text, row| t.rows(row, 1).unwrap().remove(0);
        t.reach(50_000).unwrap();
        assert!(!t.done);
        let far = line(&mut t, 90_000);
        assert!(far.text.starts_with(&format!("row {}", far.line)) || !far.first);
        while !t.done { t.grow(Duration::from_millis(1)).unwrap() }
        assert_eq!((t.known().lines, t.known().rows), (100_000, 100_200));
        assert_eq!(line(&mut t, 100_199).text, "row 99999");
        assert!(t.rows(100_200, 5).unwrap().is_empty());
        for n in [0, 6, 7, 8, 63, 64, 1007, 1008, 50_000, 99_999] {
            let row = t.row_of(n).unwrap();
            assert_eq!((line(&mut t, row).line, line(&mut t, row).first), (n, true), "{n}");
        }
        assert_eq!(t.row_of(200_000).unwrap(), 100_199);
        for row in [0, 7, 8, 9, 10, 63, 64, 65, 5000] {
            let one = line(&mut t, row);
            assert_eq!(one, t.rows(row.saturating_sub(3), 9).unwrap()[row.min(3) as usize], "{row}");
        }
    }

    #[test]
    fn words_are_found_from_a_row_on() {
        let whole: String = (0..5000).map(|n| if n % 1000 == 3 { format!("Here IS a Cat, کتابِ {n}\n") } else { "a cat\n".into() }).collect();
        let mut t = text(whole.as_bytes(), "a.txt");
        let long = Duration::from_secs(9);
        let (hits, next) = t.find(&fold::asked("CAT"), 2, 3, long).unwrap();
        assert_eq!((hits, next), (vec![(2, 2, 5), (3, 10, 13), (4, 2, 5)], 5));
        assert_eq!(t.find(&fold::asked("كتاب ۲۰۰۳"), 0, 99, long).unwrap(), (vec![(2003, 15, 25)], 5000));
        assert_eq!(t.find(&fold::asked("dog"), 0, 99, long).unwrap(), (vec![], 5000));
        assert!(t.find(&fold::asked("dog"), 0, 99, Duration::ZERO).unwrap().1 < 5000);
    }

    #[test]
    fn what_stands_further_in_can_be_folded() {
        let mut t = text(b"{\n  \"a\": [\n    1,\n\n    2\n  ],\n  \"b\": 3\n}\n", "a.json");
        assert_eq!([0, 1, 2, 5, 6].map(|row| t.fold_end(row).unwrap()), [6, 4, 2, 5, 6]);
        assert_eq!(t.between((1, 2), (4, 5), 1000).unwrap(), "\"a\": [\r\n    1,\r\n\r\n    2");
    }
}
