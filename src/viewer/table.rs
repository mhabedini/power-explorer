//! Tables that are written as text, with a sign between the cells. As with other texts, only the rows that are asked for are
//! read, and where they begin is noted little by little.

use super::fold;
use super::text::{Coding, Hit, Known, Store};
use super::{Result, Trouble};
use memchr::memmem;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Longer cells are cut in the view, and more columns are left out.
const LONG: usize = 2000;
pub const COLUMNS: usize = 1000;
/// Tables with more rows are not sorted.
const SORTED: u32 = 5_000_000;
/// A quote that does not end within so many bytes was none.
const FAR: usize = 1 << 20;
const STEP: u32 = 64;

pub struct Table {
    store: Store,
    coding: Coding,
    /// Between the cells.
    by: u8,
    marks: Vec<u64>,
    rows: u32,
    next: u64,
    done: bool,
    /// The first row, when it has the names of the columns.
    pub head: Option<Vec<String>>,
    pub columns: u32,
    /// The rows as they are shown, when they are sorted.
    order: Option<Vec<u32>>,
    /// What the numbers in some cells are, by their row and column, where that cannot be seen from how they are written.
    values: HashMap<(u32, u32), f64>,
    /// The rows are those of a database, and not of a text.
    base: Option<Box<super::base::Rows>>,
}

/// One row of the bytes: where its cells lie, and where the next row begins. Nothing when it does not end in them.
fn cut<'a>(bytes: &'a [u8], by: u8, end: bool, mut each: impl FnMut(&'a [u8], bool)) -> Option<usize> {
    let mut at = 0;
    loop {
        let from = at;
        // A cell in quotes may hold all signs, and a quote in it is written twice.
        if bytes.get(at) == Some(&b'"') {
            let mut to = at + 1;
            let closed = loop {
                match memchr::memchr(b'"', &bytes[to..bytes.len().min(from + FAR)]) {
                    Some(n) if bytes.get(to + n + 1) == Some(&b'"') => to += n + 2,
                    Some(n) => break Some(to + n),
                    None if bytes.len() < from + FAR && !end => return None,
                    None => break None,
                }
                if to > bytes.len() {
                    break None;
                }
            };
            if let Some(to) = closed {
                at = to + 1;
                match bytes.get(at) {
                    Some(c) if *c == by => {
                        each(&bytes[from + 1..to], true);
                        at += 1;
                        continue;
                    }
                    Some(b'\n') => {
                        each(&bytes[from + 1..to], true);
                        return Some(at + 1);
                    }
                    Some(b'\r') if at + 1 < bytes.len() || end => {
                        each(&bytes[from + 1..to], true);
                        return Some(if bytes.get(at + 1) == Some(&b'\n') { at + 2 } else { at + 1 });
                    }
                    None if end => {
                        each(&bytes[from + 1..to], true);
                        return Some(at);
                    }
                    Some(b'\r') | None => return None,
                    // Something follows it, so the quote is a sign like others.
                    Some(_) => {}
                }
            }
            at = from;
        }
        match memchr::memchr2(by, b'\n', &bytes[at..]) {
            Some(n) => {
                let to = at + n;
                if bytes[to] == by {
                    each(&bytes[from..to], false);
                    at = to + 1;
                } else {
                    let bare = if to > from && bytes[to - 1] == b'\r' { to - 1 } else { to };
                    each(&bytes[from..bare], false);
                    return Some(to + 1);
                }
            }
            None if end => {
                each(&bytes[from..], false);
                return Some(bytes.len());
            }
            None => return None,
        }
    }
}

/// Which sign parts the cells: the one that gives the same number of them in most rows.
fn sign(head: &[u8], name: &str) -> u8 {
    if let Some(rest) = head.strip_prefix(b"sep=") && let Some(by) = rest.first() {
        return *by;
    }
    if ["tsv", "tab"].contains(&super::kind::ending(name).as_str()) && head.contains(&b'\t') {
        return b'\t';
    }
    let score = |by: u8| {
        let (mut counts, mut at) = (Vec::new(), 0);
        while counts.len() < 50 && at < head.len() {
            let mut count = 0;
            let Some(next) = cut(&head[at..], by, false, |_, _| count += 1) else { break };
            at += next;
            counts.push(count);
        }
        if counts.is_empty() {
            cut(head, by, true, |_, _| counts.resize(1, 0));
            counts[0] = head.iter().filter(|b| **b == by).count() + 1;
        }
        let most = counts.iter().copied().max_by_key(|c| (counts.iter().filter(|o| *o == c).count(), *c)).unwrap_or(1);
        let same = counts.iter().filter(|c| **c == most).count();
        if most < 2 { 0 } else { same * 1000 / counts.len() * 100 + most.min(99) }
    };
    [b',', b';', b'\t', b'|'].into_iter().rev().max_by_key(|by| score(*by)).unwrap_or(b',')
}

/// A cell as a number, however it is written.
pub fn number(cell: &str) -> Option<f64> {
    let cell = cell.trim().trim_start_matches(['$', '€', '£']).trim_end_matches(['%', '€']).trim();
    if !cell.chars().any(|c| c.is_numeric()) || cell.len() > 40 {
        return None;
    }
    let plain: String = cell.chars().map(|c| match c {
        '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
        '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
        '٫' => '.',
        '\u{2212}' => '-',
        c => c,
    }).filter(|c| !matches!(c, '٬' | '\u{A0}' | '\u{202F}' | '\'')).collect();
    if let Ok(n) = plain.parse::<f64>() {
        return n.is_finite().then_some(n);
    }
    // 1,234,567.8 and 1.234.567,8, and 12,5 as many write it.
    let (comma, point) = (plain.matches(',').count(), plain.matches('.').count());
    let thousands = |by: char, rest: &str| rest.split(by).skip(1).all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()));
    let whole = |s: &str, by: char| s.split([if by == ',' { '.' } else { ',' }]).next().unwrap_or_default().to_owned();
    match () {
        _ if comma > 0 && point <= 1 && thousands(',', &whole(&plain, ',')) && plain.rfind(',') < plain.find('.').or(Some(usize::MAX)) => plain.replace(',', "").parse().ok(),
        _ if comma == 1 && thousands('.', &whole(&plain, '.')) => plain.replace('.', "").replace(',', ".").parse().ok(),
        _ => None,
    }
}

pub fn shown(cell: &[u8], quoted: bool, coding: Coding) -> String {
    let mut text = coding.text(&cell[..cell.len().min(4 * LONG)]);
    if quoted && text.contains("\"\"") {
        text = text.replace("\"\"", "\"");
    }
    if let Some((at, _)) = text.char_indices().nth(LONG) {
        text.truncate(at);
        text.push('…');
    }
    text
}

impl Table {
    pub fn new(store: Store, coding: Coding, start: usize, name: &str) -> Result<Self> {
        const WIDE: u64 = 256 << 20;
        // Letters of two bytes are turned first, as the signs are looked for in single ones.
        let (store, coding, start) = match coding {
            Coding::Known(e) if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE => {
                if store.long() > WIDE {
                    return Err(Trouble::TooLarge);
                }
                let bytes = store.read(start as u64, WIDE as usize)?;
                (Store::Bytes(coding.text(&bytes).into_bytes()), Coding::Known(encoding_rs::UTF_8), 0)
            }
            _ => (store, coding, start as u64),
        };
        let head = store.read(start, 128 << 10)?;
        let by = sign(&head, name);
        let mut table = Self { store, coding, by, marks: Vec::new(), rows: 0, next: start, done: false, head: None, columns: 0, order: None, values: HashMap::new(), base: None };
        // Excel's way to say which sign it is.
        if head.starts_with(b"sep=") {
            table.next += cut(&head, 0, true, |_, _| {}).unwrap_or(0) as u64;
        }
        table.find_head()?;
        Ok(table)
    }

    /// One that was made here.
    pub fn made(bytes: Vec<u8>, by: u8, values: HashMap<(u32, u32), f64>) -> Result<Self> {
        let coding = Coding::Known(encoding_rs::UTF_8);
        let mut table = Self { store: Store::Bytes(bytes), coding, by, marks: Vec::new(), rows: 0, next: 0, done: false, head: None, columns: 0, order: None, values, base: None };
        table.find_head()?;
        Ok(table)
    }

    /// One of a database, whose columns have these names.
    pub fn of_base(base: super::base::Rows, head: Vec<String>) -> Self {
        let coding = Coding::Known(encoding_rs::UTF_8);
        let (columns, rows, done) = (head.len() as u32, base.rows, base.is_done());
        Self { store: Store::Bytes(Vec::new()), coding, by: 0, marks: Vec::new(), rows, next: 0, done, head: Some(head), columns, order: None, values: HashMap::new(), base: Some(Box::new(base)) }
    }

    /// The first row has names when none of them is a number, and all are there and differ.
    fn find_head(&mut self) -> Result<()> {
        let begin = self.next;
        let first = self.some(begin, 1, &|_| true)?;
        let Some((cells, next)) = first.first() else { return Ok(()) };
        let mut names: Vec<&str> = cells.iter().map(|c| c.trim()).collect();
        let good = names.iter().filter(|n| !n.is_empty()).count() * 2 > names.len() && names.iter().all(|n| number(n).is_none() && n.chars().count() < 100);
        names.retain(|n| !n.is_empty());
        names.sort();
        let many = names.len();
        names.dedup();
        self.columns = cells.len() as u32;
        if good && names.len() == many {
            self.next = *next;
            self.head = Some(cells.clone());
        }
        Ok(())
    }

    /// So many rows from a place on, and where each of them ends.
    fn some(&self, mut at: u64, count: usize, wanted: &dyn Fn(&[u8]) -> bool) -> Result<Vec<(Vec<String>, u64)>> {
        let mut out = Vec::new();
        let mut part = 16 << 10;
        while out.len() < count {
            let bytes = self.store.read(at, part)?;
            let end = at + bytes.len() as u64 >= self.store.long() || part >= 64 << 20;
            let (mut here, had) = (0, out.len());
            while out.len() < count && here < bytes.len() {
                let mut parts: Vec<(&[u8], bool)> = Vec::new();
                let next = cut(&bytes[here..], self.by, end, |cell, quoted| {
                    if parts.len() < COLUMNS {
                        parts.push((cell, quoted));
                    }
                });
                let Some(next) = next else { break };
                let cells = if wanted(&bytes[here..here + next]) { parts.into_iter().map(|(cell, quoted)| shown(cell, quoted, self.coding)).collect() } else { Vec::new() };
                here += next;
                out.push((cells, at + here as u64));
            }
            at += here as u64;
            if end || bytes.is_empty() {
                break;
            }
            // One row is longer than that.
            if out.len() == had {
                part *= 4;
            }
        }
        Ok(out)
    }

    pub fn known(&self) -> Known {
        let share = match &self.base {
            _ if self.done => 1.0,
            Some(base) => base.share().min(0.999),
            None => (self.next as f64 / self.store.long().max(1) as f64).min(0.999) as f32,
        };
        Known { rows: self.rows, lines: self.rows, share, done: self.done }
    }

    pub fn grow(&mut self, time: Duration) -> Result<()> {
        if let Some(base) = &mut self.base {
            base.grow(time);
            (self.rows, self.done) = (base.rows, base.is_done());
            return Ok(());
        }
        let begun = Instant::now();
        let mut part = 1 << 20;
        while !self.done {
            let bytes = self.store.read(self.next, part)?;
            let end = self.next + bytes.len() as u64 >= self.store.long() || part >= 64 << 20;
            let mut at = 0;
            while at < bytes.len() {
                let mut count = 0;
                let Some(next) = cut(&bytes[at..], self.by, end, |_, _| count += 1) else { break };
                if self.rows % STEP == 0 {
                    self.marks.push(self.next + at as u64);
                }
                self.columns = self.columns.max(count).min(COLUMNS as u32);
                self.rows += 1;
                at += next;
                if self.rows == u32::MAX {
                    self.done = true;
                    return Ok(());
                }
            }
            self.next += at as u64;
            if self.next >= self.store.long() || at == 0 && end {
                self.done = true;
            } else if at == 0 {
                part *= 4;
            }
            if begun.elapsed() >= time {
                break;
            }
        }
        Ok(())
    }

    /// Hands out rows as they lie in the file, until told to stop.
    fn walk(&mut self, from: u32, each: impl FnMut(u32, Vec<String>) -> bool) -> Result<()> {
        self.walk_some(from, &|_| true, each)
    }

    /// Rows that are not wanted come without their cells.
    fn walk_some(&mut self, from: u32, wanted: &dyn Fn(&[u8]) -> bool, mut each: impl FnMut(u32, Vec<String>) -> bool) -> Result<()> {
        if let Some(base) = &mut self.base {
            let walked = base.walk(from, each);
            (self.rows, self.done) = (base.rows, base.is_done());
            return walked;
        }
        while self.rows <= from && !self.done {
            self.grow(Duration::ZERO)?;
        }
        let Some(&at) = self.marks.get((from / STEP) as usize) else { return Ok(()) };
        let (mut at, mut row) = (at, from - from % STEP);
        loop {
            let some = self.some(at, STEP as usize, wanted)?;
            let count = some.len();
            for (cells, next) in some {
                at = next;
                if row >= from && !each(row, cells) {
                    return Ok(());
                }
                row += 1;
            }
            if count < STEP as usize {
                return Ok(());
            }
        }
    }

    /// Rows as they are shown, each with its number in the file.
    pub fn rows(&mut self, from: u32, count: u32) -> Result<Vec<(u32, Vec<String>)>> {
        let mut out = Vec::new();
        if let Some(order) = &self.order {
            let wanted: Vec<u32> = order.iter().skip(from as usize).take(count as usize).copied().collect();
            for row in wanted {
                self.walk(row, |row, cells| {
                    out.push((row, cells));
                    false
                })?;
            }
            return Ok(out);
        }
        self.walk(from, |row, cells| {
            out.push((row, cells));
            (out.len() as u32) < count
        })?;
        Ok(out)
    }

    /// By a column, from the smallest on or from the largest. Without one they are as in the file again.
    pub fn sort(&mut self, by: Option<(u32, bool)>) -> Result<()> {
        self.order = None;
        let Some((column, down)) = by else { return Ok(()) };
        while !self.done {
            self.grow(Duration::from_secs(1))?;
        }
        if self.rows > SORTED {
            return Err(Trouble::TooLarge);
        }
        // Numbers first, then words, and at the end what is empty.
        let mut keys: Vec<(u8, f64, Box<str>, u32)> = Vec::with_capacity(self.rows as usize);
        let values = std::mem::take(&mut self.values);
        let head = u32::from(self.head.is_some());
        let walked = self.walk(0, |row, mut cells| {
            let cell = if cells.len() > column as usize { cells.swap_remove(column as usize) } else { String::new() };
            keys.push(match values.get(&(row + head, column)).copied().or_else(|| number(&cell)) {
                _ if cell.trim().is_empty() => (2, 0.0, "".into(), row),
                Some(n) => (0, n, "".into(), row),
                None => {
                    let letters: Vec<char> = cell.trim().chars().take(200).collect();
                    (1, 0.0, fold::fold(&letters).0.into_iter().collect::<String>().into(), row)
                }
            });
            true
        });
        self.values = values;
        walked?;
        keys.sort_by(|a, b| {
            let way = a.1.total_cmp(&b.1).then_with(|| a.2.cmp(&b.2));
            let way = if a.0 == 2 || b.0 == 2 { a.0.cmp(&b.0) } else if down { a.0.cmp(&b.0).then(way).reverse() } else { a.0.cmp(&b.0).then(way) };
            way.then(a.3.cmp(&b.3))
        });
        self.order = Some(keys.into_iter().map(|k| k.3).collect());
        Ok(())
    }

    /// Cells that have these words, from a row on: the row as it is shown, and the column with the one after it.
    pub fn find(&mut self, asked: &[char], from: u32, most: usize, time: Duration) -> Result<(Vec<Hit>, u32)> {
        let begun = Instant::now();
        let (mut found, mut next) = (Vec::new(), from);
        let is_plain = !asked.is_empty() && asked.iter().all(|c| c.is_ascii_graphic());
        let plain = is_plain.then(|| memmem::Finder::new(asked.iter().collect::<String>().as_bytes()).into_owned());
        let has = |cells: &[String]| -> Vec<u32> {
            let is = |c: &String| match &plain {
                Some(finder) if c.is_ascii() => finder.find(c.to_ascii_lowercase().as_bytes()).is_some(),
                _ => !fold::places(asked, &c.chars().collect::<Vec<_>>()).is_empty(),
            };
            cells.iter().enumerate().filter(|(_, c)| is(c)).map(|(n, _)| n as u32).collect()
        };
        if self.order.is_some() {
            while found.len() < most && begun.elapsed() < time {
                let some = self.rows(next, 32)?;
                if some.is_empty() {
                    break;
                }
                for (_, cells) in some {
                    found.extend(has(&cells).into_iter().map(|c| (next, c, c + 1)));
                    next += 1;
                }
            }
            return Ok((found, next));
        }
        if self.base.is_some() {
            if found.len() < most {
                self.walk(from, |row, cells| {
                    next = row + 1;
                    found.extend(has(&cells).into_iter().map(|c| (row, c, c + 1)));
                    found.len() < most && begun.elapsed() < time
                })?;
            }
            return Ok((found, next));
        }
        // The longest part without a space or a quote. Where not even that is, nothing is, as in texts without a table.
        let needle: String = asked.split(|c| c.is_whitespace() || *c == '"').max_by_key(|w| w.len()).unwrap_or_default().iter().collect();
        let needle = memmem::Finder::new(needle.as_bytes()).into_owned();
        const MARKS: usize = 16;
        while found.len() < most && begun.elapsed() < time {
            let end = (next - next % STEP).saturating_add(MARKS as u32 * STEP);
            while self.rows <= end && !self.done {
                self.grow(Duration::ZERO)?;
            }
            if next >= self.rows {
                break;
            }
            let mark = (next / STEP) as usize;
            if let (Some(a), Some(b)) = (self.marks.get(mark), self.marks.get(mark + MARKS))
                && !needle.needle().is_empty()
                && b - a < 8 << 20
            {
                let mut some = self.store.read(*a, (b - a) as usize)?;
                if some.is_ascii() && (!needle.needle().is_ascii() || { some.make_ascii_lowercase(); needle.find(&some).is_none() }) {
                    next = end;
                    continue;
                }
            }
            let small = std::cell::RefCell::new(Vec::new());
            let wanted = |row: &[u8]| {
                if needle.needle().is_empty() || !row.is_ascii() {
                    return true;
                }
                let mut small = small.borrow_mut();
                small.clear();
                small.extend(row.iter().map(u8::to_ascii_lowercase));
                needle.find(&small).is_some()
            };
            self.walk_some(next, &wanted, |row, cells| {
                next = row + 1;
                found.extend(has(&cells).into_iter().map(|c| (row, c, c + 1)));
                found.len() < most && next != end && (row % 64 != 63 || begun.elapsed() < time)
            })?;
        }
        Ok((found, next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str, name: &str) -> Table {
        Table::new(Store::Bytes(text.as_bytes().to_vec()), Coding::Known(encoding_rs::UTF_8), 0, name).unwrap()
    }

    fn all(t: &mut Table) -> Vec<Vec<String>> {
        t.rows(0, 1000).unwrap().into_iter().map(|r| r.1).collect()
    }

    #[test]
    fn cells_are_parted_as_other_programs_do() {
        let mut t = table("Name,Text,Number\r\none,\"a, \"\"b\"\"\r\nc\",1\r\n5\" pipe,,2\r\n\"\",\"x\"y,3", "a.csv");
        assert_eq!(t.head.as_deref().unwrap(), ["Name", "Text", "Number"]);
        assert_eq!(all(&mut t), [["one", "a, \"b\"\r\nc", "1"], ["5\" pipe", "", "2"], ["", "\"x\"y", "3"]]);
        assert_eq!((t.known().rows, t.known().done, t.columns), (3, true, 3));
        for (text, by) in [("a;b\n1;2,5\n", b';'), ("a\tb\n1\t2\n", b'\t'), ("a|b\n1|2\n", b'|'), ("sep=;\na;b\n1;2", b';'), ("a,b", b','), ("one\ntwo\n", b',')] {
            assert_eq!(table(text, "a.csv").by, by, "{text}");
        }
        assert!(table("1,2\n3,4", "a.csv").head.is_none());
        let mut t = table("sep=;\na;b\n1;2", "a.csv");
        assert_eq!((t.head.clone().unwrap().len(), all(&mut t)), (2, vec![vec!["1".to_owned(), "2".into()]]));
        for text in ["", "\n", "\"", "a,\"", "\"a\"\r"] {
            all(&mut table(text, "a.csv"));
        }
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("نام,b\n۱,2".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let mut t = Table::new(Store::Bytes(wide), Coding::Known(encoding_rs::UTF_16LE), 2, "a.csv").unwrap();
        assert_eq!((t.head.clone().unwrap()[0].clone(), all(&mut t)[0][0].clone()), ("نام".to_owned(), "۱".to_owned()));
    }

    #[test]
    fn numbers_are_known_however_they_are_written() {
        for (text, n) in [("12", 12.0), (" -1.5 ", -1.5), ("1,234,567.8", 1234567.8), ("1.234.567,8", 1234567.8), ("12,5", 12.5), ("1,234", 1234.0), ("۱۲٫۵", 12.5), ("$3", 3.0), ("45%", 45.0), ("1e3", 1000.0)] {
            assert_eq!(number(text), Some(n), "{text}");
        }
        assert!(["", "a", "1a", "2024-01-02", "12:30", "-", "inf", "nan"].iter().all(|t| number(t).is_none()));
    }

    #[test]
    fn many_rows_are_sorted_and_found() {
        let text: String = "n,word\n".chars().chain((0..20_000).flat_map(|n| format!("{},{}\n", (n * 7919) % 20_000, if n == 777 { "the \"Cat\"" } else if n % 5 == 0 { "" } else { "dog" }).chars().collect::<Vec<_>>())).collect();
        let mut t = table(&text, "a.csv");
        assert_eq!(t.rows(19_999, 5).unwrap(), [(19_999, vec![((19_999 * 7919) % 20_000).to_string(), "dog".into()])]);
        let first = |t: &mut Table, from| t.rows(from, 1).unwrap().remove(0).1.remove(0);
        t.sort(Some((0, false))).unwrap();
        assert_eq!([first(&mut t, 0), first(&mut t, 9), first(&mut t, 19_999)], ["0", "9", "19999"]);
        t.sort(Some((0, true))).unwrap();
        assert_eq!(first(&mut t, 0), "19999");
        let (hits, next) = t.find(&fold::asked("cat"), 0, 9, Duration::from_secs(20)).unwrap();
        assert_eq!((hits, next), (vec![(19_999 - (777 * 7919) % 20_000, 1, 2)], 20_000));
        t.sort(Some((1, true))).unwrap();
        assert_eq!(t.rows(0, 1).unwrap()[0].0, 777, "the empty ones come last both ways");
        t.sort(None).unwrap();
        assert_eq!(t.find(&fold::asked("cat"), 0, 9, Duration::from_secs(20)).unwrap(), (vec![(777, 1, 2)], 20_000));
    }
}
