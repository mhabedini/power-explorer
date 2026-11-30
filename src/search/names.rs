//! The names of every file and folder of one drive, in memory. Names lie one after another in one
//! long text, so that a search is a single pass over it and no key press ever reads a disk.
//!
//! Each file has a number, on NTFS that of its record in the file table, and knows its folder by
//! that number. A folder can so be renamed without touching what is in it.

use super::text::{self, Query};
use memchr::memmem::Finder;
use std::collections::BinaryHeap;
use std::io::{Read, Write};
use std::path::Path;
use xxhash_rust::xxh3::Xxh3;

/// The folder at the top. On NTFS it always has this number.
pub const TOP: u32 = 5;
/// More than any real drive has, against a damaged one.
const MOST: u64 = 400_000_000;

const FOLDER: u32 = 1;
/// In a folder of Windows or of programs, where few people look for something.
const LOW: u32 = 2;
/// In the Recycle Bin, or where only Windows looks.
const HIDDEN: u32 = 4;
const GONE: u32 = 8;
/// Its place among the folders is known.
const PLACED: u32 = 16;
/// The name is shown as it is compared, so it is kept once.
const SAME: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Row {
    /// Where its name starts in the text.
    start: u32,
    /// Where the name with its capitals is.
    shown: u32,
    folder: u32,
    number: u32,
    flags: u32,
}

// Five plain numbers, with nothing between them.
unsafe impl bytemuck::Zeroable for Row {}
unsafe impl bytemuck::Pod for Row {}

#[derive(Default)]
pub struct Names {
    text: Vec<u8>,
    shown: Vec<u8>,
    /// In the order of their names in the text.
    rows: Vec<Row>,
    /// From the number of a file to its row, counted from one.
    slot: Vec<u32>,
    gone: usize,
}

/// A name that fits. Lower scores are better.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Hit {
    pub score: u32,
    row: u32,
}

/// Where the reading of a drive stands, saved with its names.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Mark {
    pub serial: u32,
    pub journal: u64,
    pub next: i64,
}

impl Names {
    pub fn len(&self) -> usize {
        self.rows.len() - self.gone
    }

    /// Adds a file or folder, or gives it another name or place.
    pub fn add(&mut self, number: u64, folder: u64, name: &str, is_folder: bool) {
        if number >= MOST || folder >= MOST || name.is_empty() || number == TOP as u64 {
            return;
        }
        let (number, folder) = (number as u32, folder as u32);
        if let Some(row) = self.row(number) {
            // The journal tells the same thing several times.
            if self.rows[row].folder == folder && self.name(row) == name {
                return;
            }
            self.remove(number as u64);
        }
        let folded = text::folded(name).replace('\0', " ");
        // Beyond what the places can count. Few drives come near.
        if self.text.len() + folded.len() > (u32::MAX - 2) as usize || self.shown.len() + name.len() > (u32::MAX - 2) as usize {
            return;
        }
        let shown = if folded == name { SAME } else { self.shown.len() as u32 };
        let flags = is_folder as u32 * FOLDER;
        self.rows.push(Row { start: self.text.len() as u32, shown, folder, number, flags });
        self.text.extend_from_slice(folded.as_bytes());
        self.text.push(0);
        if shown != SAME {
            self.shown.extend_from_slice(name.as_bytes());
            self.shown.push(0);
        }
        if self.slot.len() <= number as usize {
            self.slot.resize(number as usize + 1, 0);
        }
        self.slot[number as usize] = self.rows.len() as u32;
    }

    pub fn remove(&mut self, number: u64) {
        let Some(row) = u32::try_from(number).ok().and_then(|n| self.row(n)) else { return };
        self.rows[row].flags |= GONE;
        self.slot[number as usize] = 0;
        self.gone += 1;
    }

    fn row(&self, number: u32) -> Option<usize> {
        self.slot.get(number as usize).filter(|r| **r > 0).map(|r| *r as usize - 1)
    }

    pub fn has(&self, number: u32) -> bool {
        self.row(number).is_some()
    }

    pub fn is_folder(&self, number: u32) -> bool {
        self.row(number).is_some_and(|r| self.rows[r].flags & FOLDER != 0)
    }

    fn folded(&self, row: usize) -> &[u8] {
        let start = self.rows[row].start as usize;
        let end = self.rows.get(row + 1).map_or(self.text.len(), |r| r.start as usize) - 1;
        &self.text[start..end]
    }

    fn name(&self, row: usize) -> &str {
        let bytes = match self.rows[row].shown {
            SAME => self.folded(row),
            at => {
                let rest = &self.shown[at as usize..];
                &rest[..memchr::memchr(0, rest).unwrap_or(rest.len())]
            }
        };
        std::str::from_utf8(bytes).unwrap_or("")
    }

    /// The folders a row is in, from the inside out. `None` when they do not lead to the top.
    fn folders(&self, row: usize) -> Option<Vec<usize>> {
        let (mut all, mut at) = (Vec::new(), self.rows[row].folder);
        while at != TOP {
            // A damaged drive may have a ring of folders.
            if all.len() > 512 {
                return None;
            }
            let folder = self.row(at)?;
            all.push(folder);
            at = self.rows[folder].folder;
        }
        Some(all)
    }

    /// Finds out for everything new whether it is in a folder of Windows. A search needs that done.
    pub fn settle(&mut self) {
        for row in 0..self.rows.len() {
            if self.rows[row].flags & PLACED != 0 {
                continue;
            }
            // Up to the first folder that is known, then back down.
            let mut way = vec![row];
            let mut above = 0;
            while let Some(folder) = (way.len() < 512).then(|| self.row(self.rows[way[way.len() - 1]].folder)).flatten() {
                if self.rows[folder].flags & PLACED != 0 {
                    above = self.rows[folder].flags & (LOW | HIDDEN);
                    break;
                }
                way.push(folder);
            }
            for at in way.into_iter().rev() {
                let own = if self.rows[at].flags & FOLDER != 0 { sort(self.folded(at), self.rows[at].folder == TOP) } else { 0 };
                above |= own;
                self.rows[at].flags |= above | PLACED;
            }
        }
    }

    /// The best names for what was typed, the best first.
    pub fn find(&self, query: &Query, most: usize, threads: usize) -> Vec<Hit> {
        if query.is_empty() || most == 0 || self.rows.is_empty() {
            return Vec::new();
        }
        let part = self.rows.len().div_ceil(threads.clamp(1, 64)).max(20_000);
        let mut best: Vec<Hit> = std::thread::scope(|s| {
            let workers: Vec<_> = (0..self.rows.len())
                .step_by(part)
                .map(|from| s.spawn(move || self.find_in(from, (from + part).min(self.rows.len()), query, most)))
                .collect();
            workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
        });
        best.sort_unstable();
        best.truncate(most);
        best
    }

    fn find_in(&self, from: usize, to: usize, query: &Query, most: usize) -> Vec<Hit> {
        let base = self.rows[from].start as usize;
        let end = self.rows.get(to).map_or(self.text.len(), |r| r.start as usize);
        let hay = &self.text[base..end];
        // The longest word is the rarest, and is looked for in the whole text at once.
        let Some(rare) = query.words.iter().max_by_key(|w| w.len()) else { return Vec::new() };
        let finder = Finder::new(rare.as_bytes());
        let mut heap: BinaryHeap<Hit> = BinaryHeap::with_capacity(most + 1);
        let (mut row, mut at) = (from, 0);
        while let Some(found) = finder.find(&hay[at..]) {
            let place = (base + at + found) as u32;
            // Rows are in order, and the next one is mostly near.
            let mut step = 1;
            while row + step < to && self.rows[row + step].start <= place {
                step *= 2;
            }
            let (low, high) = (row + step / 2, (row + step).min(to));
            row = low + self.rows[low..high].partition_point(|r| r.start <= place) - 1;
            let next = self.rows.get(row + 1).map_or(self.text.len(), |r| r.start as usize);
            let flags = self.rows[row].flags;
            if flags & (GONE | HIDDEN) == 0
                && let Some(score) = self.score(row, query)
            {
                let score = score + if flags & LOW != 0 { 1000 } else { 0 } + if flags & FOLDER != 0 { 0 } else { 4 };
                let hit = Hit { score, row: row as u32 };
                if heap.len() < most {
                    heap.push(hit);
                } else if heap.peek().is_some_and(|worst| hit < *worst) {
                    heap.pop();
                    heap.push(hit);
                }
            }
            at = next - base;
            row += 1;
            if row >= to {
                break;
            }
        }
        heap.into_vec()
    }

    fn score(&self, row: usize, query: &Query) -> Option<u32> {
        let name = self.folded(row);
        let mut places = 0;
        for word in &query.words {
            places += text::place(name, word.as_bytes())?;
        }
        Some(query.finish(name, places))
    }

    /// What was found: its name, its folder without the drive, the number of that folder, and
    /// whether it is a folder itself.
    pub fn show(&self, hit: Hit) -> Option<(String, String, u32, bool)> {
        let row = hit.row as usize;
        let mut names: Vec<&str> = self.folders(row)?.into_iter().map(|f| self.name(f)).collect();
        names.reverse();
        let r = &self.rows[row];
        Some((self.name(row).to_owned(), names.join("\\"), r.folder, r.flags & FOLDER != 0))
    }

    /// Whether enough is gone that it is worth to begin a new text without it.
    pub fn is_worn(&self) -> bool {
        self.gone > 50_000 && self.gone * 4 > self.rows.len()
    }

    /// The same names without those that are gone.
    pub fn fresh(&self) -> Names {
        let mut new = Names::default();
        for (i, r) in self.rows.iter().enumerate().filter(|(_, r)| r.flags & GONE == 0) {
            new.add(r.number as u64, r.folder as u64, self.name(i), r.flags & FOLDER != 0);
        }
        new.settle();
        new.trim();
        new
    }

    /// Gives back the memory that was only needed while the list grew.
    pub fn trim(&mut self) {
        self.text.shrink_to_fit();
        self.shown.shrink_to_fit();
        self.rows.shrink_to_fit();
        self.slot.shrink_to_fit();
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.text.capacity() + self.shown.capacity() + self.rows.capacity() * size_of::<Row>() + self.slot.capacity() * 4
    }

    // --- The file it is kept in ---

    pub fn save(&self, to: &Path, mark: Mark) -> std::io::Result<()> {
        let mut fresh = to.to_owned().into_os_string();
        fresh.push(".new");
        let mut out = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&fresh)?);
        let mut sum = Xxh3::new();
        let mut put = |bytes: &[u8]| {
            sum.update(bytes);
            out.write_all(bytes)
        };
        put(MAGIC)?;
        put(&mark.serial.to_le_bytes())?;
        put(&mark.journal.to_le_bytes())?;
        put(&mark.next.to_le_bytes())?;
        for n in [self.text.len(), self.shown.len(), self.rows.len(), self.slot.len(), self.gone] {
            put(&(n as u64).to_le_bytes())?;
        }
        put(&self.text)?;
        put(&self.shown)?;
        put(bytemuck::cast_slice(&self.rows))?;
        put(bytemuck::cast_slice(&self.slot))?;
        let sum = sum.digest();
        out.write_all(&sum.to_le_bytes())?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(fresh, to)
    }

    /// `None` when there is none, or it is damaged. Then the drive is read again.
    pub fn load(from: &Path) -> Option<(Names, Mark)> {
        let file = std::fs::File::open(from).ok()?;
        let whole = file.metadata().ok()?.len();
        let mut file = std::io::BufReader::with_capacity(1 << 20, file);
        let mut sum = Xxh3::new();
        let mut head = [0u8; HEAD];
        file.read_exact(&mut head).ok()?;
        sum.update(&head);
        let number = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().unwrap());
        if &head[..8] != MAGIC {
            return None;
        }
        let mark = Mark { serial: u32::from_le_bytes(head[8..12].try_into().unwrap()), journal: number(12), next: number(20) as i64 };
        let [text, shown, rows, slot, gone] = [28, 36, 44, 52, 60].map(|at| number(at));
        // Before any memory is asked for.
        let size = [(text, 1), (shown, 1), (rows, size_of::<Row>() as u64), (slot, 4)].iter().try_fold(HEAD as u64 + 8, |all, (n, each)| all.checked_add(n.checked_mul(*each)?))?;
        if size != whole {
            return None;
        }
        let mut names = Names {
            text: vec![0; text as usize],
            shown: vec![0; shown as usize],
            rows: vec![bytemuck::Zeroable::zeroed(); rows as usize],
            slot: vec![0; slot as usize],
            gone: gone as usize,
        };
        for part in [&mut names.text[..], &mut names.shown[..], bytemuck::cast_slice_mut(&mut names.rows), bytemuck::cast_slice_mut(&mut names.slot)] {
            file.read_exact(part).ok()?;
            sum.update(part);
        }
        let mut told = [0u8; 8];
        file.read_exact(&mut told).ok()?;
        (u64::from_le_bytes(told) == sum.digest()).then_some((names, mark))
    }
}

const MAGIC: &[u8; 8] = b"WTNAMES1";
const HEAD: usize = 68;

/// What a folder of this name means for all that is in it.
fn sort(name: &[u8], at_top: bool) -> u32 {
    let Ok(name) = std::str::from_utf8(name) else { return 0 };
    match name {
        "$recycle.bin" | "system volume information" | "$extend" if at_top => HIDDEN,
        "windows" | "windows.old" | "program files" | "program files (x86)" | "programdata" | "recovery" | "$windows.~bt"
        | "$windows.~ws" | "$winreagent" | "boot" | "efi" | "perflogs" | "msocache"
            if at_top =>
        {
            LOW
        }
        "appdata" | "node_modules" | ".git" | ".cargo" | ".rustup" | ".gradle" | ".nuget" | ".vscode" | ".cache" | ".npm" | ".m2"
        | "__pycache__" | "site-packages" => LOW,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Names {
        let mut n = Names::default();
        // What is inside may come before its folder.
        n.add(40, 30, "Holiday film 2160p.mkv", false);
        n.add(30, TOP as u64, "Films", true);
        n.add(31, TOP as u64, "Windows", true);
        n.add(41, 31, "holiday.dll", false);
        n.add(32, TOP as u64, "$Recycle.Bin", true);
        n.add(42, 32, "holiday old.txt", false);
        n.add(43, TOP as u64, "گزارش كلي.pdf", false);
        n.settle();
        n
    }

    fn found(n: &Names, typed: &str) -> Vec<String> {
        n.find(&Query::new(typed), 10, 4).into_iter().filter_map(|h| n.show(h)).map(|(name, folder, ..)| format!("{folder}|{name}")).collect()
    }

    #[test]
    fn names_are_found_with_their_folders() {
        let n = small();
        // Those of Windows go last, and the Recycle Bin is left out.
        assert_eq!(found(&n, "holiday"), ["Films|Holiday film 2160p.mkv", "Windows|holiday.dll"]);
        assert_eq!(found(&n, "2160 hol"), ["Films|Holiday film 2160p.mkv"]);
        assert_eq!(found(&n, "کلی"), ["|گزارش كلي.pdf"]);
        assert!(found(&n, "nothing").is_empty() && found(&n, "").is_empty());
    }

    #[test]
    fn changes_are_followed() {
        let mut n = small();
        // A folder with a new name keeps what is in it.
        n.add(30, TOP as u64, "Movies", true);
        assert_eq!(found(&n, "2160"), ["Movies|Holiday film 2160p.mkv"]);
        n.settle();
        // The same told twice changes nothing.
        let before = n.rows.len();
        n.add(30, TOP as u64, "Movies", true);
        assert_eq!(n.rows.len(), before);
        n.remove(40);
        assert!(found(&n, "2160").is_empty());
        // The number is used again for another file.
        n.add(40, 31, "new.txt", false);
        n.settle();
        assert_eq!(found(&n, "new"), ["Windows|new.txt"]);
        // What is in a folder that is gone is not shown.
        n.remove(31);
        assert!(found(&n, "new").is_empty());
        let fresh = n.fresh();
        assert_eq!((fresh.gone, fresh.len()), (0, n.len()));
        assert_eq!(found(&fresh, "کلی"), found(&n, "کلی"));
    }

    #[test]
    fn a_ring_of_folders_does_not_hang() {
        let mut n = Names::default();
        n.add(50, 51, "one", true);
        n.add(51, 50, "two", true);
        n.settle();
        assert!(found(&n, "one").is_empty());
        n.add(u64::MAX, 5, "far", false);
        assert_eq!(n.len(), 2);
    }

    #[test]
    fn a_saved_list_comes_back_whole_or_not_at_all() {
        let folder = crate::scratch::Scratch::new("names");
        let file = folder.join("names.bin");
        let n = small();
        let mark = Mark { serial: 7, journal: 8, next: 9 };
        n.save(&file, mark).unwrap();
        let (back, at) = Names::load(&file).unwrap();
        assert_eq!((at, found(&back, "holiday")), (mark, found(&n, "holiday")));
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[90] ^= 1;
        std::fs::write(&file, &bytes).unwrap();
        assert!(Names::load(&file).is_none());
        std::fs::write(&file, &bytes[..bytes.len() - 5]).unwrap();
        assert!(Names::load(&file).is_none());
    }

    /// A million made-up names, in memory only.
    #[test]
    #[ignore = "measures the speed, needs an optimised build"]
    fn a_million_names() {
        const WORDS: [&str; 16] = ["Report", "holiday", "IMG", "final", "Sentimental", "Value", "2160p", "invoice", "system", "driver", "config", "Music", "chapter", "backup", "گزارش", "project"];
        const ENDS: [&str; 8] = ["dll", "js", "png", "txt", "MP4", "mkv", "pdf", "json"];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let started = std::time::Instant::now();
        let mut n = Names::default();
        for i in 0..1_000_000u64 {
            let folder = i % 10 == 0;
            let above = if i < 100 { TOP as u64 } else { 100 + dice(i as usize / 10) as u64 * 10 };
            let name = format!("{} {}{}.{}", WORDS[dice(16)], WORDS[dice(16)], dice(100_000), ENDS[dice(8)]);
            n.add(100 + i, if above >= 100 + i { TOP as u64 } else { above }, &name, folder);
        }
        n.settle();
        n.trim();
        println!("filled in {:?}, {} MB", started.elapsed(), n.bytes() >> 20);
        let threads = std::thread::available_parallelism().map_or(4, |t| t.get()).min(8);
        for typed in ["s", "se", "sentimental", "value 2160", "report 77 pdf", "گزارش", "zzqx"] {
            let q = Query::new(typed);
            let mut times: Vec<_> = (0..20)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(n.find(&q, 200, threads));
                    t.elapsed()
                })
                .collect();
            times.sort();
            println!("{typed:<16} {:?} in the middle, {:?} at worst", times[10], times[19]);
        }
    }
}
