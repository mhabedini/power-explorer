//! Comics: archives with one picture for each page. The engine of the archives takes them out, and they are shown like the
//! pages of a PDF, so that all of its ways to turn, zoom and jump are there.

use super::kind::Kind;
use super::pdf::{Chapter, Lead, MOST_PAGES, Plan};
use super::shot::Shot;
use super::web::{Token, Tokens, decoded, local, unescaped};
use super::{Result, Trouble, picture};
use crate::archives::open::{Archive, Body};
use crate::archives::seven::com::result;
use crate::archives::stream::{Source, lock};
use crate::archives::unpack::{Take, extract};
use crate::archives::{self, Answer, Entry, Question, Talk};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// So much of the packed pictures stays in memory. The others are taken out again when they are looked at.
const KEPT: usize = 256 << 20;
/// No picture of a page is larger than this.
const LARGEST: usize = 256 << 20;
/// Nor all of them together.
const ALL: u64 = 16 << 30;

/// Nobody is asked anything here.
struct Quiet;

impl Talk for Quiet {
    fn goes_on(&self) -> bool {
        true
    }
    fn progress(&self, _: u64, _: u64) {}
    fn at(&self, _: &str) {}
    fn ask(&self, _: Question) -> Answer {
        Answer::No
    }
}

fn trouble(why: archives::Trouble) -> Trouble {
    match why {
        archives::Trouble::NeedsPassword | archives::Trouble::WrongPassword => Trouble::Locked,
        archives::Trouble::NoEngine => Trouble::Unknown,
        archives::Trouble::Gone => Trouble::Missing,
        _ => Trouble::Damaged,
    }
}

#[derive(Default)]
struct Basket {
    /// What is written now.
    now: Arc<Mutex<Vec<u8>>>,
    all: AtomicU64,
    done: Mutex<Vec<(u32, i32, Vec<u8>)>>,
    each: Option<Box<dyn Fn(u32, i32, Vec<u8>) + Send + Sync>>,
}

struct Into(Arc<Mutex<Vec<u8>>>);

impl Write for Into {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut now = lock(&self.0);
        if now.len() + data.len() > LARGEST {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        now.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Take for Basket {
    fn take(&self, _: u32) -> std::io::Result<Option<Box<dyn Write + Send>>> {
        lock(&self.now).clear();
        Ok(Some(Box::new(Into(self.now.clone()))))
    }

    fn taken(&self, index: u32, how: i32) {
        let bytes = std::mem::take(&mut *lock(&self.now));
        self.all.fetch_add(bytes.len() as u64, Relaxed);
        match &self.each {
            Some(each) => each(index, how, bytes),
            None => lock(&self.done).push((index, how, bytes)),
        }
    }

    fn progress(&self, _: u64, _: u64) {}

    fn goes_on(&self) -> bool {
        self.all.load(Relaxed) < ALL
    }
}

struct Sheet {
    index: u32,
    path: String,
    /// It needs the password.
    locked: bool,
    /// As it is packed in the picture. Empty when it has to be taken out again.
    bytes: Arc<Vec<u8>>,
    /// Its width and height, held as it is meant.
    size: Option<[u32; 2]>,
}

/// One that was read, and how large it was wanted.
struct Ready {
    page: u32,
    most: u32,
    size: [u32; 2],
    pixels: Vec<u8>,
}

pub struct Comic {
    archive: Archive,
    pages: Vec<Sheet>,
    info: Option<u32>,
    said: Vec<u8>,
    ready: VecDeque<Ready>,
}

fn compared(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('\\'), b.split('\\'));
    loop {
        match (a.next(), b.next()) {
            (Some(a), Some(b)) => match crate::media::library::natural(a, b) {
                Ordering::Equal => {}
                other => return other,
            },
            (a, b) => return a.is_some().cmp(&b.is_some()),
        }
    }
}

/// Other computers leave files beside the pictures that are named like them.
fn is_page(entry: &Entry) -> bool {
    let name = entry.path.rsplit('\\').next().unwrap_or_default();
    !entry.dir && super::is_picture(name) && !name.starts_with("._") && !entry.path.split('\\').any(|p| p == "__MACOSX") && entry.size != Some(0)
}

fn open(source: Box<dyn Source>, name: &str, password: &str) -> Result<Comic> {
    let talk: Arc<dyn Talk> = Arc::new(Quiet);
    let archive = Archive::from_source(source, name, Some(password).filter(|p| !p.is_empty()), &talk).map_err(trouble)?;
    if !matches!(archive.body(), Body::Seven(_)) {
        return Err(Trouble::Damaged);
    }
    let mut pages = Vec::new();
    let mut info = None;
    for entry in archive.entries().map_err(trouble)? {
        if is_page(&entry) {
            pages.push(Sheet { index: entry.index, locked: entry.locked, path: entry.path, bytes: Arc::default(), size: None });
        } else if entry.path.eq_ignore_ascii_case("ComicInfo.xml") && entry.size.is_none_or(|s| s < 4 << 20) {
            info = Some(entry.index);
        }
    }
    if pages.is_empty() {
        return Err(Trouble::Damaged);
    }
    if pages.len() > MOST_PAGES {
        return Err(Trouble::TooLarge);
    }
    pages.sort_by(|a, b| compared(&a.path, &b.path));
    Ok(Comic { archive, pages, info, said: Vec::new(), ready: VecDeque::new() })
}

impl Comic {
    pub fn open(source: Box<dyn Source>, name: &str, password: &str) -> Result<Self> {
        let mut comic = open(source, name, password)?;
        comic.look_through()?;
        Ok(comic)
    }

    fn extract(&self, items: &[u32], basket: Arc<Basket>) {
        if let Body::Seven(reader) = self.archive.body() {
            // Each file tells itself how it went.
            let _ = extract(&reader.0, Some(items), false, self.archive.password.as_deref(), basket, &self.archive.wrong);
        }
    }

    /// Takes everything out once, as most archives are only fast in their own order, and learns the sizes.
    fn look_through(&mut self) -> Result<()> {
        let mut items: Vec<u32> = self.pages.iter().map(|p| p.index).chain(self.info).collect();
        items.sort_unstable();
        type Seen = (HashMap<u32, (i32, Option<[u32; 2]>, Vec<u8>)>, usize);
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let into = seen.clone();
        let each = move |index: u32, how: i32, bytes: Vec<u8>| {
            let size = size(&bytes);
            let mut seen = lock(&into);
            let keep = seen.1 + bytes.len() <= KEPT;
            seen.1 += if keep { bytes.len() } else { 0 };
            seen.0.insert(index, (how, size, if keep { bytes } else { Vec::new() }));
        };
        self.extract(&items, Arc::new(Basket { each: Some(Box::new(each)), ..Default::default() }));
        let mut seen = std::mem::take(&mut lock(&seen).0);
        let mut any = false;
        let mut refused = false;
        for page in &mut self.pages {
            let Some((how, size, bytes)) = seen.remove(&page.index) else {
                refused |= page.locked;
                continue;
            };
            any |= size.is_some();
            refused |= how == result::PASSWORD || page.locked && matches!(how, result::DATA | result::CRC);
            (page.size, page.bytes) = (size, Arc::new(bytes));
        }
        // With a wrong password everything comes out as nonsense, or nothing at all.
        if !any && refused {
            return Err(Trouble::Locked);
        }
        self.said = self.info.and_then(|i| seen.remove(&i)).map(|s| s.2).unwrap_or_default();
        if any { Ok(()) } else { Err(Trouble::Damaged) }
    }

    fn bytes(&self, page: u32) -> Result<Arc<Vec<u8>>> {
        let sheet = self.pages.get(page as usize).ok_or(Trouble::Missing)?;
        if !sheet.bytes.is_empty() {
            return Ok(sheet.bytes.clone());
        }
        let basket = Arc::new(Basket::default());
        self.extract(&[sheet.index], basket.clone());
        let done = lock(&basket.done).pop();
        match done {
            Some((_, how, _)) if how == result::PASSWORD => Err(Trouble::Locked),
            Some((_, how, bytes)) if bytes.is_empty() && how != result::OK => Err(if sheet.locked { Trouble::Locked } else { Trouble::Damaged }),
            Some((.., bytes)) => Ok(Arc::new(bytes)),
            None => Err(if sheet.locked { Trouble::Locked } else { Trouble::Damaged }),
        }
    }

    pub fn plan(&self) -> Plan {
        let said = said(&self.said);
        let get = |name: &str| said.get(name).cloned().unwrap_or_default();
        let title = match (get("Title"), get("Series"), get("Number")) {
            (title, series, number) if !series.is_empty() => {
                let first = if number.is_empty() { series } else { format!("{series} {number}") };
                if title.is_empty() { first } else { format!("{first}: {title}") }
            }
            (title, ..) => title,
        };
        Plan { title, author: get("Writer"), pages: sizes(&self.pages.iter().map(|p| p.size).collect::<Vec<_>>()), chapters: self.chapters(), comic: Some(self.archive.layers.last().map(|l| l.format.clone()).unwrap_or_default()) }
    }

    /// Folders are the chapters, when there is more than one.
    fn chapters(&self) -> Vec<Chapter> {
        let mut out: Vec<Chapter> = Vec::new();
        let mut last = None;
        for (n, page) in (0..).zip(&self.pages) {
            let folder = page.path.rsplit_once('\\').map_or("", |p| p.0);
            if last != Some(folder) {
                last = Some(folder);
                if !folder.is_empty() {
                    out.push(Chapter { name: folder.rsplit('\\').next().unwrap_or(folder).to_owned(), deep: 0, to: Some(Lead::Page(n, 0.0)) });
                }
            }
        }
        if out.len() > 1 { out } else { Vec::new() }
    }

    /// A part of a page, as for a PDF.
    pub fn draw(&mut self, page: u32, whole: [u32; 2], part: [u32; 4]) -> Result<Vec<u8>> {
        const MOST: u32 = 16_384;
        /// Those that were read stay for the next part of them.
        const READY: usize = 200 << 20;
        let [_, _, w, h] = part;
        if w == 0 || h == 0 || w.max(h) > MOST || whole.contains(&0) {
            return Err(Trouble::TooLarge);
        }
        let most = whole[0].max(whole[1]);
        let at = self.ready.iter().position(|r| r.page == page && (r.most == most || r.most < most && r.size[0].max(r.size[1]) < r.most));
        let ready = match at.and_then(|at| self.ready.remove(at)) {
            Some(ready) => ready,
            None => {
                let read = picture::read(&self.bytes(page)?, "", None, most)?;
                Ready { page, most, size: read.head.size, pixels: read.pixels }
            }
        };
        let out = stretched(&ready.pixels, ready.size, whole, part);
        self.ready.push_front(ready);
        let mut sum = 0;
        self.ready.retain(|r| {
            let first = sum == 0;
            sum += r.pixels.len();
            first || sum <= READY
        });
        out
    }

    /// After something went wrong.
    pub fn forget(&mut self) {
        self.ready.clear();
    }
}

/// The picture of the first page alone.
pub fn front(source: Box<dyn Source>, name: &str) -> Result<Vec<u8>> {
    let comic = open(source, name, "")?;
    comic.bytes(0).map(Arc::unwrap_or_clone)
}

/// A part of a picture, as if all of it had `whole` points. On white, as paper is.
fn stretched(from: &[u8], size: [u32; 2], whole: [u32; 2], [x, y, w, h]: [u32; 4]) -> Result<Vec<u8>> {
    let [wide, high] = size.map(|n| n as usize);
    if wide == 0 || high == 0 || from.len() < wide * high * 4 {
        return Err(Trouble::Damaged);
    }
    // Between which two points each one lies, and how near to the second, of 256.
    let line = |from: u32, count: u32, own: usize, whole: u32| -> Vec<(usize, usize, u32)> {
        (from..from + count).map(|n| {
            let at = ((f64::from(n) + 0.5) * own as f64 / f64::from(whole) - 0.5).clamp(0.0, (own - 1) as f64);
            let first = at as usize;
            (first, (first + 1).min(own - 1), ((at - first as f64) * 256.0) as u32)
        }).collect()
    };
    let columns = line(x, w, wide, whole[0]);
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for (above, below, down) in line(y, h, high, whole[1]) {
        let (above, below) = (&from[above * wide * 4..][..wide * 4], &from[below * wide * 4..][..wide * 4]);
        for (left, right, far) in &columns {
            let mix = |n: usize| {
                let one = |row: &[u8]| u32::from(row[left * 4 + n]) * (256 - far) + u32::from(row[right * 4 + n]) * far;
                (one(above) * (256 - down) + one(below) * down + (1 << 15)) >> 16
            };
            let white = 255 - mix(3).min(255);
            out.extend([0, 1, 2].map(|n| (mix(n) + white).min(255) as u8));
            out.push(255);
        }
    }
    Ok(out)
}

/// The sizes on paper. All pages are as high as the others, or as wide when they are strips to roll down.
fn sizes(all: &[Option<[u32; 2]>]) -> Vec<[f32; 2]> {
    const HIGH: f32 = 792.0;
    const WIDE: f32 = 560.0;
    let share = |s: &[u32; 2]| (s[1] as f32 / s[0].max(1) as f32).clamp(0.02, 100.0);
    let mut shares: Vec<f32> = all.iter().flatten().map(share).collect();
    shares.sort_by(f32::total_cmp);
    let usual = shares.get(shares.len() / 2).copied().unwrap_or(1.5);
    all.iter().map(|s| {
        let share = s.as_ref().map_or(usual, share);
        if usual > 2.2 { [WIDE, WIDE * share] } else { [HIGH / share, HIGH] }
    }).collect()
}

/// Width and height of a picture, from its first bytes when these are of a kind that says so.
fn size(bytes: &[u8]) -> Option<[u32; 2]> {
    let kind = Kind::of(bytes, "")?;
    let small = |at: usize| Some(u32::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)));
    let large = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let found = match kind {
        Kind::Jpeg => jpeg_size(bytes).map(|s| if Shot::read(bytes, kind).held >= 5 { [s[1], s[0]] } else { s }),
        Kind::Png if bytes.get(12..16) == Some(b"IHDR") => large(16).zip(large(20)).map(|s| [s.0, s.1]),
        Kind::Gif => small(6).zip(small(8)).map(|s| [s.0, s.1]),
        Kind::WebP => match bytes.get(12..16) {
            Some(b"VP8 ") => small(26).zip(small(28)).map(|s| [s.0 & 0x3FFF, s.1 & 0x3FFF]),
            Some(b"VP8L") => bytes.get(21..25).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).map(|n| [(n & 0x3FFF) + 1, (n >> 14 & 0x3FFF) + 1]),
            Some(b"VP8X") => bytes.get(24..30).map(|b| [u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1, u32::from_le_bytes([b[3], b[4], b[5], 0]) + 1]),
            _ => None,
        },
        _ => None,
    };
    found.filter(|s| !s.contains(&0)).or_else(|| picture::read(&Arc::new(bytes.to_vec()), "", None, 16).ok().map(|p| p.head.full))
}

fn jpeg_size(bytes: &[u8]) -> Option<[u32; 2]> {
    let mut at = 2;
    loop {
        while *bytes.get(at)? == 0xFF && *bytes.get(at + 1)? == 0xFF {
            at += 1;
        }
        let (mark, kind) = (*bytes.get(at)?, *bytes.get(at + 1)?);
        if mark != 0xFF || kind == 0xDA {
            return None;
        }
        let short = |n: usize| Some(u32::from(u16::from_be_bytes([*bytes.get(at + n)?, *bytes.get(at + n + 1)?])));
        if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            return Some([short(7)?, short(5)?]);
        }
        at += if matches!(kind, 0x01 | 0xD0..=0xD8) { 2 } else { 2 + short(2)?.max(2) as usize };
    }
}

/// What some programs write beside the pictures: title, series, writer.
fn said(bytes: &[u8]) -> HashMap<String, String> {
    let text = decoded(bytes, encoding_rs::WINDOWS_1252);
    let mut out = HashMap::new();
    let mut now = "";
    for token in Tokens::new(&text) {
        match token {
            Token::Open(name, _, closed) => now = if closed { "" } else { local(name) },
            Token::Close(_) => now = "",
            Token::Text(words) | Token::Raw(words) if matches!(now, "Title" | "Series" | "Number" | "Writer") => {
                out.insert(now.to_owned(), unescaped(words).trim().chars().take(200).collect());
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    /// The codecs of Windows want this of each thread.
    fn with_codecs() {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }

    pub fn png(size: [u32; 2], color: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut to = png::Encoder::new(&mut out, size[0], size[1]);
        to.set_color(png::ColorType::Rgba);
        let mut to = to.write_header().unwrap();
        to.write_image_data(&color.repeat((size[0] * size[1]) as usize)).unwrap();
        to.finish().unwrap();
        out
    }

    pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            to.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            to.write_all(bytes).unwrap();
        }
        to.finish().unwrap().into_inner()
    }

    /// One with the password "گذر 1". Also its names may be hidden.
    pub fn packed(to: &std::path::Path, files: &[(&str, &[u8])], password: bool, hide_names: bool) {
        use crate::archives::make::{Kind as Packed, Making, Order, make};
        let folder = to.with_extension("parts");
        std::fs::create_dir_all(&folder).unwrap();
        let sources = files.iter().map(|(name, bytes)| {
            let file = folder.join(name);
            std::fs::write(&file, bytes).unwrap();
            file
        }).collect();
        let kind = if to.extension().is_some_and(|e| e == "cbt") { Packed::Tar } else { Packed::SevenZip };
        let making = Making { kind, password: password.then(|| "گذر 1".into()), hide_names, ..Default::default() };
        let talk: Arc<dyn Talk> = Arc::new(Quiet);
        make(&Order { to: to.into(), sources, making, same: Default::default(), delete_after: false, test: false }, &talk).unwrap();
    }

    /// A RAR of the older kind that packs nothing.
    fn rar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let crc32 = |bytes: &[u8]| !bytes.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        let block = |rest: Vec<u8>| [&(crc32(&rest) as u16).to_le_bytes()[..], &rest].concat();
        let mut rar = b"Rar!\x1a\x07\0".to_vec();
        rar.extend(block([&[0x73, 0, 0, 13, 0][..], &[0; 6]].concat()));
        for (name, bytes) in files {
            let mut head = vec![0x74, 0, 0x80, 32 + name.len() as u8, 0];
            head.extend((bytes.len() as u32).to_le_bytes());
            head.extend((bytes.len() as u32).to_le_bytes());
            head.push(2);
            head.extend(crc32(bytes).to_le_bytes());
            head.extend([0, 0, 0x21, 0x50, 20, 0x30, name.len() as u8, 0, 0x20, 0, 0, 0]);
            head.extend(name.as_bytes());
            rar.extend(block(head));
            rar.extend(*bytes);
        }
        rar.extend([0xC4, 0x3D, 0x7B, 0, 0x40, 7, 0]);
        rar
    }

    #[test]
    fn a_cbr_is_read() {
        with_codecs();
        let (red, blue) = (png([20, 30], [255, 0, 0, 255]), png([20, 30], [0, 0, 255, 255]));
        let file = rar(&[("10.png", &blue), ("9.png", &red)]);
        let mut comic = Comic::open(Box::new(std::io::Cursor::new(file)), "a.cbr", "").unwrap();
        assert_eq!(comic.plan().pages.len(), 2);
        assert_eq!(comic.draw(0, [20, 30], [3, 3, 1, 1]).unwrap(), [255, 0, 0, 255]);
        assert_eq!(comic.draw(1, [20, 30], [3, 3, 1, 1]).unwrap(), [0, 0, 255, 255]);
    }

    #[test]
    fn other_archives_and_passwords_work_too() {
        with_codecs();
        let folder = crate::scratch::Scratch::new("viewer comics");
        let pages: Vec<(String, Vec<u8>)> = (1..12).map(|n| (format!("{n}.png"), png([20, 30], [n * 20, 0, 0, 255]))).collect();
        let pages: Vec<(&str, &[u8])> = pages.iter().map(|p| (p.0.as_str(), &p.1[..])).collect();
        let open = |name: &str, password: &str| Comic::open(Box::new(std::fs::File::open(folder.join(name)).unwrap()), name, password);
        for (name, password, hidden) in [("a.cb7", false, false), ("b.cbt", false, false), ("c.cb7", true, false), ("d.cb7", true, true)] {
            packed(&folder.join(name), &pages, password, hidden);
            if password {
                assert_eq!((open(name, "").err(), open(name, "no").err()), (Some(Trouble::Locked), Some(Trouble::Locked)), "{name}");
            }
            let mut comic = open(name, if password { "گذر 1" } else { "" }).unwrap();
            assert_eq!(comic.plan().pages.len(), 11, "{name}");
            assert_eq!(comic.draw(9, [20, 30], [3, 3, 1, 1]).unwrap(), [200, 0, 0, 255], "{name}");
            // Those that are not kept in memory are taken out again.
            comic.pages.iter_mut().for_each(|p| p.bytes = Arc::default());
            assert_eq!(comic.draw(1, [20, 30], [3, 3, 1, 1]).unwrap(), [40, 0, 0, 255], "{name}");
        }
    }

    fn of(bytes: Vec<u8>) -> Result<Comic> {
        Comic::open(Box::new(Cursor::new(bytes)), "a.cbz", "")
    }

    #[test]
    fn pages_come_in_the_order_of_people() {
        with_codecs();
        let (red, blue, wide) = (png([20, 30], [255, 0, 0, 255]), png([40, 60], [0, 0, 255, 255]), png([60, 45], [0, 255, 0, 128]));
        let info = b"<?xml version='1.0'?><ComicInfo><Series>Cat &amp; Dog</Series><Number>3</Number><Title>Rain</Title><Writer>A. B.</Writer></ComicInfo>";
        let mut comic = of(zip(&[("Two/page 10.png", &wide), ("One/page 9.png", &blue), ("One/page 2.png", &red), ("__MACOSX/One/._page 2.png", b"x"), ("notes.txt", b"x"), ("ComicInfo.xml", info)])).unwrap();
        let plan = comic.plan();
        assert_eq!((plan.title.as_str(), plan.author.as_str(), plan.comic.as_deref()), ("Cat & Dog 3: Rain", "A. B.", Some("zip")));
        assert_eq!(plan.pages, [[528.0, 792.0], [528.0, 792.0], [1056.0, 792.0]]);
        assert_eq!(plan.chapters.iter().map(|c| (c.name.as_str(), c.to.clone().unwrap())).collect::<Vec<_>>(), [("One", Lead::Page(0, 0.0)), ("Two", Lead::Page(2, 0.0))]);
        assert_eq!(comic.draw(0, [200, 300], [100, 100, 2, 1]).unwrap(), [255, 0, 0, 255, 255, 0, 0, 255]);
        assert_eq!(comic.draw(1, [4, 6], [0, 0, 1, 1]).unwrap(), [0, 0, 255, 255]);
        let half = comic.draw(2, [60, 45], [0, 0, 1, 1]).unwrap();
        assert!((126..=128).contains(&half[0]) && half[1] >= 254 && half[3] == 255, "{half:?}");
        assert!(comic.draw(9, [4, 6], [0, 0, 1, 1]).is_err() && comic.draw(0, [4, 6], [0, 0, 0, 1]).is_err());
        assert_eq!(front(Box::new(Cursor::new(zip(&[("b.png", &red), ("a.png", &blue)]))), "x.cbz").unwrap(), blue);
    }

    #[test]
    fn damaged_ones_show_what_is_left() {
        with_codecs();
        let red = png([20, 30], [255, 0, 0, 255]);
        let mut comic = of(zip(&[("1.png", &red), ("2.png", b"no picture"), ("3.jpg", &red)])).unwrap();
        assert_eq!(comic.plan().pages.len(), 3);
        assert!(comic.draw(1, [20, 30], [0, 0, 20, 30]).is_err() && comic.draw(2, [20, 30], [0, 0, 20, 30]).is_ok());
        assert_eq!(of(zip(&[("a.txt", b"x")])).err(), Some(Trouble::Damaged));
        assert!(of(b"nothing of it".to_vec()).is_err() && of(Vec::new()).is_err());
        let whole = zip(&[("1.png", &red), ("2.png", &red)]);
        for long in 0..whole.len() {
            let _ = of(whole[..long].to_vec());
        }
    }

    #[test]
    fn strips_are_all_as_wide() {
        assert_eq!(sizes(&[Some([800, 8000]), None, Some([800, 4000])]), [[560.0, 5600.0], [560.0, 5600.0], [560.0, 2800.0]]);
        assert_eq!(sizes(&[None]), [[528.0, 792.0]]);
    }

    #[test]
    fn sizes_are_read_from_the_first_bytes() {
        assert_eq!(size(&png([7, 9], [0; 4])), Some([7, 9]));
        assert_eq!(jpeg_size(b"\xFF\xD8\xFF\xE0\0\x04ab\xFF\xFF\xC2\0\x11\x08\0\x10\0\x20"), Some([32, 16]));
        assert_eq!(size(b"GIF89a\x05\0\x06\0"), Some([5, 6]));
        assert_eq!((jpeg_size(b"\xFF\xD8"), size(b"")), (None, None));
    }
}
