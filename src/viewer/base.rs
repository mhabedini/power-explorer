//! Databases of SQLite. The file is read as it lies there, by a reader that knows no way to write, and only the parts that
//! are looked at. What a program has written but not yet put in its place lies in a second file, and is read too.

use super::office::{About, Sort};
use super::table::{COLUMNS, Table, shown};
use super::text::{Coding, Store};
use super::{Result, Trouble};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const HEAD: &[u8; 16] = b"SQLite format 3\0";
/// So much is read at once, as neighbours are often wanted next.
const PART: usize = 128 << 10;
/// More tables are left out.
const TABLES: usize = 5000;

pub fn is_one(head: &[u8]) -> bool {
    head.starts_with(HEAD)
}

fn two(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?).into())
}

fn four(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A number of one to nine bytes, and the place behind it.
fn number(b: &[u8], mut at: usize) -> Option<(u64, usize)> {
    let mut n = 0u64;
    for _ in 0..8 {
        let one = *b.get(at)?;
        at += 1;
        n = n << 7 | u64::from(one & 0x7F);
        if one < 0x80 {
            return Some((n, at));
        }
    }
    Some((n << 8 | u64::from(*b.get(at)?), at + 1))
}

struct Pages {
    store: Store,
    /// The second file, and where in it the newest version of a page lies.
    newer: Option<(Store, HashMap<u32, u64>)>,
    size: usize,
    /// Some programs keep a few bytes at the end of each page for themselves.
    usable: usize,
    count: u32,
    kept: Vec<(u64, Vec<u8>)>,
}

impl Pages {
    fn page(&mut self, n: u32) -> Result<Vec<u8>> {
        if n == 0 {
            return Err(Trouble::Damaged);
        }
        let whole = |b: Vec<u8>, size| if b.len() == size { Ok(b) } else { Err(Trouble::Damaged) };
        if let Some((store, at)) = self.newer.as_ref().and_then(|(s, all)| Some((s, all.get(&n)?))) {
            return whole(store.read(*at, self.size)?, self.size);
        }
        let at = u64::from(n - 1) * self.size as u64;
        let part = at / PART as u64;
        let from = (at % PART as u64) as usize;
        let place = match self.kept.iter().position(|k| k.0 == part) {
            Some(place) => place,
            None => {
                // One in use has a few bytes that nobody may read, where no page lies.
                let Ok(bytes) = self.store.read(part * PART as u64, PART) else { return whole(self.store.read(at, self.size)?, self.size) };
                if self.kept.len() >= 32 {
                    self.kept.remove(0);
                }
                self.kept.push((part, bytes));
                self.kept.len() - 1
            }
        };
        let last = self.kept.remove(place);
        let page = last.1.get(from..from + self.size).map(<[u8]>::to_vec).ok_or(Trouble::Damaged);
        self.kept.push(last);
        page
    }
}

/// The pages in the second file. One that was not written to its end does not count, nor what stands behind it.
fn newer(store: Store, size: usize) -> Option<(Store, HashMap<u32, u64>, u32)> {
    let head = store.read(0, 32).ok()?;
    let first = four(&head, 0)?;
    if first & !1 != 0x377F_0682 || four(&head, 8)? as usize != size {
        return None;
    }
    let add = |mut sum: (u32, u32), bytes: &[u8]| {
        for pair in bytes.chunks_exact(8) {
            let one = |at: usize| {
                let b: [u8; 4] = pair[at..at + 4].try_into().expect("four bytes");
                if first & 1 == 1 { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
            };
            sum.0 = sum.0.wrapping_add(one(0)).wrapping_add(sum.1);
            sum.1 = sum.1.wrapping_add(one(4)).wrapping_add(sum.0);
        }
        sum
    };
    let mut sum = add((0, 0), head.get(..24)?);
    if (four(&head, 24)?, four(&head, 28)?) != sum {
        return None;
    }
    let (mut all, mut waiting, mut count) = (HashMap::new(), Vec::new(), 0);
    let mut at = 32u64;
    while let Ok(frame) = store.read(at, 24 + size) {
        if frame.len() < 24 + size || frame[8..16] != head[16..24] {
            break;
        }
        sum = add(add(sum, &frame[..8]), &frame[24..]);
        if (four(&frame, 16)?, four(&frame, 20)?) != sum {
            break;
        }
        waiting.push((four(&frame, 0)?, at + 24));
        // With this one, all before it are valid.
        let pages = four(&frame, 4)?;
        if pages > 0 {
            all.extend(waiting.drain(..));
            count = pages;
        }
        at += 24 + size as u64;
    }
    (!all.is_empty()).then_some((store, all, count))
}

/// The bytes of a row. What has no room in a page goes on in others, one after the other.
struct Row {
    here: Vec<u8>,
    /// Where `here` begins in the row.
    at: usize,
    next: u32,
}

impl Row {
    /// Some of its bytes. They can only be read from the first to the last.
    fn take(&mut self, pages: &mut Pages, from: usize, long: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut from = from;
        let end = from + long;
        while from < end {
            if from >= self.at + self.here.len() {
                self.at += self.here.len();
                if self.next == 0 {
                    return Err(Trouble::Damaged);
                }
                let page = pages.page(self.next)?;
                self.next = four(&page, 0).unwrap_or(0);
                self.here = page.get(4..pages.usable).ok_or(Trouble::Damaged)?.to_vec();
                continue;
            }
            let here = from.checked_sub(self.at).ok_or(Trouble::Damaged)?;
            let some = &self.here[here..(end - self.at).min(self.here.len())];
            out.extend(some);
            from += some.len();
        }
        Ok(out)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Column {
    name: String,
    /// Its numbers are never whole ones.
    broken: bool,
    /// What it is in rows that are older than the column.
    usual: String,
    /// It is the number of the row, and not kept a second time.
    is_row: bool,
}

/// What the words that made a table say of it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shape {
    columns: Vec<Column>,
    /// Where each column lies in a row, which is another order in some tables.
    order: Vec<usize>,
    /// Rows have no number, and are kept by their first cells.
    bare: bool,
}

/// The words and signs of SQL. The second is whether it was in quotes, and so is no word of the language.
fn words(sql: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let all: Vec<char> = sql.chars().collect();
    let mut at = 0;
    while at < all.len() {
        let c = all[at];
        let is = |n: usize, c: char| all.get(n) == Some(&c);
        match c {
            _ if c.is_whitespace() => at += 1,
            '-' if is(at + 1, '-') => while at < all.len() && all[at] != '\n' { at += 1 },
            '/' if is(at + 1, '*') => {
                at += 2;
                while at < all.len() && !(all[at] == '*' && is(at + 1, '/')) { at += 1 }
                at += 2;
            }
            '"' | '\'' | '`' | '[' => {
                let end = if c == '[' { ']' } else { c };
                let mut word = String::new();
                at += 1;
                while let Some(&one) = all.get(at) {
                    at += 1;
                    if one == end {
                        if c == '[' || !is(at, end) { break }
                        at += 1;
                    }
                    word.push(one);
                }
                out.push((word, true));
            }
            _ if c.is_alphanumeric() || matches!(c, '_' | '$' | '.') || c as u32 > 0x7F => {
                let from = at;
                while all.get(at).is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.') || *c as u32 > 0x7F && !c.is_whitespace()) { at += 1 }
                out.push((all[from..at].iter().collect(), false));
            }
            _ => {
                out.push((c.into(), false));
                at += 1;
            }
        }
    }
    out
}

/// The parts between commas, of the words within the brackets that begin at `at`. And the place behind these.
fn parts(all: &[(String, bool)], at: usize) -> (Vec<&[(String, bool)]>, usize) {
    let mut out = Vec::new();
    let (mut deep, mut from) = (0, at + 1);
    for (n, (word, quoted)) in all.iter().enumerate().skip(at) {
        match word.as_str() {
            _ if *quoted => {}
            "(" => deep += 1,
            ")" => {
                deep -= 1;
                if deep == 0 {
                    out.push(&all[from..n]);
                    return (out, n + 1);
                }
            }
            "," if deep == 1 => {
                out.push(&all[from..n]);
                from = n + 1;
            }
            _ => {}
        }
    }
    (out, all.len())
}

fn shape(sql: &str) -> Shape {
    let all = words(sql);
    let open = all.iter().position(|w| *w == ("(".to_owned(), false)).unwrap_or(all.len());
    let (defined, behind) = parts(&all, open);
    let is = |w: &(String, bool), name: &str| !w.1 && w.0.eq_ignore_ascii_case(name);
    let mut keys: Vec<String> = Vec::new();
    // Those that are worked out each time are in no row.
    let mut kept: Vec<(Column, bool)> = Vec::new();
    let mut key_is_whole = false;
    for def in defined {
        let Some(first) = def.first() else { continue };
        if ["constraint", "primary", "unique", "check", "foreign"].iter().any(|w| is(first, w)) {
            if let Some(n) = def.iter().position(|w| is(w, "primary")).filter(|n| def.get(n + 2).is_some_and(|w| is(w, "("))) {
                keys = parts(def, n + 2).0.into_iter().filter_map(|p| Some(p.first()?.0.clone())).collect();
                key_is_whole = keys.len() == 1;
            }
            continue;
        }
        let ends = ["constraint", "primary", "not", "null", "unique", "check", "default", "collate", "references", "generated", "as"];
        let end = def.iter().skip(1).position(|w| ends.iter().any(|e| is(w, e))).map_or(def.len(), |n| n + 1);
        let kind = def[1..end].iter().map(|w| w.0.to_uppercase()).collect::<Vec<_>>().join(" ");
        let mut column = Column { name: first.0.clone(), ..Default::default() };
        column.broken = !kind.contains("INT") && ["REAL", "FLOA", "DOUB"].iter().any(|k| kind.contains(k)) && !["CHAR", "CLOB", "TEXT", "BLOB"].iter().any(|k| kind.contains(k));
        column.is_row = kind == "INTEGER";
        let find = |name: &str| def.iter().skip(end).position(|w| is(w, name)).map(|n| n + end);
        if let Some(n) = find("primary") {
            keys = vec![first.0.clone()];
            key_is_whole = !def.get(n + 2).is_some_and(|w| is(w, "desc"));
        }
        if let Some(n) = find("default") {
            let sign = def.get(n + 1).map(|w| w.0.as_str()).filter(|w| matches!(*w, "-" | "+"));
            column.usual = match def.get(n + 1 + usize::from(sign.is_some())) {
                Some(w) if is(w, "(") || is(w, "null") => String::new(),
                Some(w) => format!("{}{}", sign.filter(|s| *s == "-").unwrap_or_default(), w.0),
                None => String::new(),
            };
        }
        let worked = def.iter().enumerate().skip(end).any(|(n, w)| is(w, "as") && def.get(n + 1).is_some_and(|w| is(w, "("))) && find("stored").is_none();
        kept.push((column, !worked));
    }
    let bare = all[behind.min(all.len())..].windows(2).any(|w| is(&w[0], "without") && is(&w[1], "rowid"));
    let mut columns: Vec<Column> = kept.into_iter().filter(|c| c.1).map(|c| c.0).collect();
    for column in &mut columns {
        column.is_row &= !bare && key_is_whole && keys.iter().any(|k| k.eq_ignore_ascii_case(&column.name));
    }
    let mut order: Vec<usize> = (0..columns.len()).collect();
    if bare {
        let mut first: Vec<usize> = Vec::new();
        for key in &keys {
            if let Some(n) = columns.iter().position(|c| c.name.eq_ignore_ascii_case(key)).filter(|n| !first.contains(n)) {
                first.push(n);
            }
        }
        let rest: Vec<usize> = order.iter().copied().filter(|n| !first.contains(n)).collect();
        for (at, column) in first.into_iter().chain(rest).enumerate() {
            order[column] = at;
        }
    }
    Shape { columns, order, bare }
}

/// Rows that lie in one place: those of a page, or a single one between two pages.
struct Place {
    page: u32,
    first: u32,
    only: Option<usize>,
}

/// What is still to be looked at, and how deep below the first page it is.
struct Todo {
    page: u32,
    only: Option<usize>,
    deep: u8,
}

/// The rows of one table.
pub struct Rows {
    pages: Pages,
    coding: Coding,
    shape: Shape,
    places: Vec<Place>,
    todo: Vec<Todo>,
    /// Of the first page, those that are looked at already and all of them.
    top: (u32, u32),
    seen: u32,
    pub rows: u32,
}

impl Rows {
    pub fn is_done(&self) -> bool {
        self.todo.is_empty()
    }

    pub fn share(&self) -> f32 {
        self.top.0 as f32 / self.top.1.max(1) as f32
    }

    pub fn grow(&mut self, time: Duration) {
        let begun = Instant::now();
        while let Some(one) = self.todo.pop() {
            self.look(one);
            if begun.elapsed() >= time {
                break;
            }
        }
    }

    fn look(&mut self, one: Todo) {
        // One that is broken may lead back to itself.
        self.seen += 1;
        if self.seen > self.pages.count.saturating_mul(4).max(1000) || self.rows > u32::MAX - 100_000 {
            self.todo.clear();
            return;
        }
        if one.deep == 1 {
            self.top.0 += 1;
        }
        if one.only.is_some() {
            self.places.push(Place { page: one.page, first: self.rows, only: one.only });
            self.rows += 1;
            return;
        }
        // A page that cannot be read does not keep the others from being seen.
        let Ok(page) = self.pages.page(one.page) else { return };
        let start = if one.page == 1 { 100 } else { 0 };
        let count = two(&page, start + 3).unwrap_or(0).min(self.pages.size / 2);
        match page[start] {
            13 | 10 if count > 0 => {
                self.places.push(Place { page: one.page, first: self.rows, only: None });
                self.rows += count as u32;
            }
            kind @ (5 | 2) if one.deep < 40 => {
                let deep = one.deep + 1;
                let mut below = Vec::new();
                for n in 0..count {
                    let Some(left) = two(&page, start + 12 + n * 2).and_then(|at| four(&page, at)) else { break };
                    below.push(Todo { page: left, only: None, deep });
                    if kind == 2 {
                        below.push(Todo { page: one.page, only: Some(n), deep });
                    }
                }
                below.extend(four(&page, start + 8).map(|right| Todo { page: right, only: None, deep }));
                if one.deep == 0 {
                    self.top = (0, below.len() as u32);
                }
                self.todo.extend(below.into_iter().rev());
            }
            _ => {}
        }
    }

    /// Hands out rows as they lie in the file, until told to stop.
    pub fn walk(&mut self, from: u32, mut each: impl FnMut(u32, Vec<String>) -> bool) -> Result<()> {
        while self.rows <= from && !self.is_done() {
            self.grow(Duration::ZERO);
        }
        let Some(mut n) = self.places.partition_point(|p| p.first <= from).checked_sub(1) else { return Ok(()) };
        loop {
            while n >= self.places.len() && !self.is_done() {
                self.grow(Duration::ZERO);
            }
            let Some(place) = self.places.get(n) else { return Ok(()) };
            let (number, first, only) = (place.page, place.first, place.only);
            let end = self.places.get(n + 1).map_or(self.rows, |p| p.first);
            let page = self.pages.page(number).unwrap_or_default();
            for row in from.max(first)..end {
                let cells = self.cells(number, &page, only.unwrap_or((row - first) as usize)).unwrap_or_default();
                if !each(row, cells) {
                    return Ok(());
                }
            }
            n += 1;
        }
    }

    fn cells(&mut self, number: u32, page: &[u8], n: usize) -> Option<Vec<String>> {
        let (id, mut row) = cell(&self.pages, number, page, n)?;
        let kept = kept(&mut row, &mut self.pages, self.shape.columns.len()).ok()?;
        // What lies further back can only be read later.
        let mut out = vec![String::new(); self.shape.columns.len()];
        let mut by: Vec<usize> = (0..out.len()).collect();
        by.sort_unstable_by_key(|n| self.shape.order[*n]);
        for n in by {
            let column = &self.shape.columns[n];
            out[n] = match kept.get(self.shape.order[n]) {
                Some((0, _, _)) if column.is_row => id.to_string(),
                Some((kind, at, long)) => value(&mut row, &mut self.pages, *kind, *at, *long, self.coding, column.broken).unwrap_or_default(),
                None => column.usual.clone(),
            };
        }
        Some(out)
    }
}

/// The number of a row, and where its bytes are.
fn cell(pages: &Pages, number_of_page: u32, page: &[u8], n: usize) -> Option<(i64, Row)> {
    let start = if number_of_page == 1 { 100 } else { 0 };
    let kind = *page.get(start)?;
    let mut at = two(page, start + if kind > 8 { 8 } else { 12 } + n * 2)?;
    if kind == 2 {
        at += 4;
    }
    let (long, next) = number(page, at)?;
    let long = usize::try_from(long).ok().filter(|l| *l < 1 << 31)?;
    at = next;
    let mut id = 0;
    if kind == 13 {
        (id, at) = number(page, at)?;
    }
    let room = pages.usable;
    let least = (room.checked_sub(12)? * 32 / 255).checked_sub(23)?;
    let most = if kind == 13 { room - 35 } else { (room - 12) * 64 / 255 - 23 };
    let here = if long <= most { long } else {
        let some = least + (long - least) % (room - 4);
        if some <= most { some } else { least }
    };
    let next = if here < long { four(page, at + here)? } else { 0 };
    Some((id as i64, Row { here: page.get(at..at + here)?.to_vec(), at: 0, next }))
}

/// What kind each cell of a row has, where it begins and how long it is.
fn kept(row: &mut Row, pages: &mut Pages, most: usize) -> Result<Vec<(u64, usize, usize)>> {
    let first = row.take(pages, 0, row.here.len().min(9))?;
    let (long, mut at) = number(&first, 0).ok_or(Trouble::Damaged)?;
    let long = usize::try_from(long).ok().filter(|l| *l <= 1 << 20).ok_or(Trouble::Damaged)?;
    let head = row.take(pages, 0, long)?;
    let mut out = Vec::new();
    let mut place = long;
    while at < long && out.len() < most {
        let (kind, next) = number(&head, at).ok_or(Trouble::Damaged)?;
        at = next;
        let long = match kind {
            0 | 8..=11 => 0,
            1..=4 => kind as usize,
            5 => 6,
            6 | 7 => 8,
            _ => usize::try_from((kind - 12) / 2).ok().filter(|l| *l < 1 << 31).ok_or(Trouble::Damaged)?,
        };
        out.push((kind, place, long));
        place += long;
    }
    Ok(out)
}

fn value(row: &mut Row, pages: &mut Pages, kind: u64, at: usize, long: usize, coding: Coding, broken: bool) -> Result<String> {
    let float = |n: f64| {
        let size = n.abs();
        if n.is_finite() && size != 0.0 && !(1e-5..1e16).contains(&size) { format!("{n:e}") } else { format!("{n:?}") }
    };
    let whole = |n: i64| if broken { float(n as f64) } else { n.to_string() };
    Ok(match kind {
        0 => String::new(),
        8 | 9 => whole(kind as i64 - 8),
        1..=6 => {
            let bytes = row.take(pages, at, long)?;
            let first = if bytes[0] & 0x80 != 0 { -1i64 } else { 0 };
            whole(bytes.iter().fold(first, |n, b| n << 8 | i64::from(*b)))
        }
        7 => float(f64::from_be_bytes(row.take(pages, at, 8)?.try_into().map_err(|_| Trouble::Damaged)?)),
        10 | 11 => String::new(),
        // Bytes without a meaning here: how many they are, and what they seem to be.
        _ if kind % 2 == 0 => {
            let head = row.take(pages, at, long.min(16))?;
            let known = [(&b"\x89PNG"[..], "PNG"), (b"\xFF\xD8\xFF", "JPEG"), (b"GIF8", "GIF"), (b"RIFF", "RIFF"), (b"%PDF", "PDF"), (b"PK\x03\x04", "ZIP"), (b"\x1F\x8B", "GZIP"), (b"bplist", "PLIST"), (HEAD, "SQLite")];
            let known = known.iter().find(|k| head.starts_with(k.0)).map(|k| format!("{}, ", k.1)).unwrap_or_default();
            let size = if long < 1024 { format!("{long} B") } else { crate::files::size_text(long as u64) };
            format!("[{known}{size}]")
        }
        _ => shown(&row.take(pages, at, long.min(8192))?, false, coding),
    })
}

/// Opens one of its tables. `near` is the second file, if there is one.
pub fn open(store: Store, near: Option<Store>, wish: Option<u32>) -> Result<(Table, About)> {
    let head = store.read(0, 100)?;
    if head.len() < 100 {
        return Err(Trouble::Damaged);
    }
    let size = match two(&head, 16) { Some(1) => 65536, Some(n) if n >= 512 && n.is_power_of_two() => n, _ => return Err(Trouble::Damaged) };
    let usable = size - usize::from(head[20]);
    if usable < 480 {
        return Err(Trouble::Damaged);
    }
    let coding = Coding::Known(match four(&head, 56) {
        Some(2) => encoding_rs::UTF_16LE,
        Some(3) => encoding_rs::UTF_16BE,
        _ => encoding_rs::UTF_8,
    });
    let mut count = u32::try_from(store.long() / size as u64).unwrap_or(u32::MAX);
    let newer = near.and_then(|n| newer(n, size)).map(|(s, all, pages)| {
        count = count.max(pages);
        (s, all)
    });
    let pages = Pages { store, newer, size, usable, count, kept: Vec::new() };

    // The first page has a table of the tables.
    let named = |name: &str| Column { name: name.into(), ..Default::default() };
    let columns = vec![named("type"), named("name"), named("tbl_name"), named("rootpage"), named("sql")];
    let all = Shape { order: (0..columns.len()).collect(), columns, bare: false };
    let first = |page: u32| vec![Todo { page, only: None, deep: 0 }];
    let mut rows = Rows { pages, coding, shape: all, places: Vec::new(), todo: first(1), top: (0, 0), seen: 0, rows: 0 };
    rows.pages.page(1)?;
    let mut found: Vec<(String, u32, String)> = Vec::new();
    let mut others = 0;
    let mut places = Vec::new();
    rows.walk(0, |_, cells| {
        places.push(cells);
        places.len() < 100_000
    })?;
    // How a wide table was made is longer than a cell that is shown.
    for (n, cells) in places.into_iter().enumerate() {
        let [kind, name, _, page, _] = &cells[..] else { continue };
        if found.len() >= TABLES {
            break;
        }
        match (kind.as_str(), page.parse::<u32>().unwrap_or(0)) {
            ("table", page) if page > 0 && !name.starts_with("sqlite_") => found.push((name.clone(), page, rows.made_by(n as u32).unwrap_or_default())),
            ("table", 0) | ("view", _) => others += 1,
            _ => {}
        }
    }
    if found.is_empty() {
        return Err(Trouble::Empty);
    }
    found.sort_by_cached_key(|f| f.0.to_lowercase());
    let mut has_rows = |page: u32| {
        (rows.places, rows.todo, rows.seen, rows.rows) = (Vec::new(), first(page), 0, 0);
        while rows.rows == 0 && !rows.is_done() {
            rows.grow(Duration::ZERO);
        }
        rows.rows > 0
    };
    // The first one with something in it.
    let sheet = match wish {
        Some(n) => (n as usize).min(found.len() - 1),
        None => found.iter().take(200).position(|f| has_rows(f.1)).unwrap_or(0),
    };
    let mut shape = shape(&found[sheet].2);
    shape.columns.truncate(COLUMNS);
    shape.order.truncate(COLUMNS);
    let head = shape.columns.iter().map(|c| c.name.clone()).collect();
    let about = About { sort: Sort::Base, format: "SQLite".into(), sheets: found.iter().map(|f| f.0.clone()).collect(), sheet: sheet as u32, hidden: others, ..Default::default() };
    let mut rows = Rows { pages: rows.pages, coding, shape, places: Vec::new(), todo: first(found[sheet].1), top: (0, 0), seen: 0, rows: 0 };
    rows.grow(Duration::ZERO);
    Ok((Table::of_base(rows, head), about))
}

impl Rows {
    /// All of the words that made a table.
    fn made_by(&mut self, n: u32) -> Option<String> {
        const MOST: usize = 4 << 20;
        let place = &self.places[self.places.partition_point(|p| p.first <= n).checked_sub(1)?];
        let (number, first) = (place.page, place.first);
        let page = self.pages.page(number).ok()?;
        let (_, mut row) = cell(&self.pages, number, &page, (n - first) as usize)?;
        let (kind, at, long) = *kept(&mut row, &mut self.pages, 5).ok()?.get(4)?;
        let bytes = if kind > 12 { row.take(&mut self.pages, at, long.min(MOST)).ok()? } else { Vec::new() };
        Some(self.coding.text(&bytes))
    }
}

#[cfg(test)]
pub mod tests;
