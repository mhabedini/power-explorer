//! Opens an archive: finds its kind by what is in it, looks through the layers of a `.tar.gz` or a
//! `.deb`, finds the other parts, and lists the files.

use super::seven::com::*;
use super::seven::{self, Format, Lib};
use super::stream::*;
use super::{Entry, Keys, Link, Listing, Result, Talk, Trouble, unlock};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_core::{BSTR, HRESULT, Interface, implement};

/// So much of the beginning tells most formats. An ISO has its mark after 32 KB.
const HEAD: usize = 40 << 10;
/// How far into a program an archive in it is looked for.
const SEARCH: u64 = 8 << 20;
/// A `.deb` has four layers, from `ar` to `tar`.
const LAYERS: usize = 6;

/// Kinds of files that 7-Zip does not know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Own {
    Lz4,
    Brotli,
}

impl Own {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lz4 => "lz4",
            Self::Brotli => "brotli",
        }
    }

    fn read(self, from: Parts) -> Box<dyn Read + Send> {
        match self {
            Self::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(from)),
            Self::Brotli => Box::new(brotli_decompressor::Decompressor::new(from, 1 << 16)),
        }
    }
}

pub enum Body {
    Seven(Free<IInArchive>),
    /// One file, packed by one of ours.
    Own(Own),
}

pub struct Layer {
    pub format: String,
    pub body: Body,
}

/// An archive that is open.
pub struct Archive {
    pub path: PathBuf,
    /// All files that belong to it.
    pub parts: Vec<PathBuf>,
    pub size: u64,
    pub layers: Vec<Layer>,
    pub meter: Meter,
    pub wrong: Wrong,
    pub password: Option<String>,
    /// The password was needed for opening it.
    pub hidden: bool,
    /// What a single packed file in it is called.
    pub inner: String,
    trouble: Option<Trouble>,
}

// --- What 7-Zip asks while it opens ---

#[implement(IArchiveOpenCallback, IArchiveOpenVolumeCallback, ICryptoGetTextPassword)]
struct Opening {
    /// `None` for an archive in another one, which has no files beside it.
    folder: Option<PathBuf>,
    name: String,
    password: Option<String>,
    asked: Arc<AtomicBool>,
    found: Arc<Mutex<Vec<PathBuf>>>,
    meter: Meter,
    wrong: Wrong,
    talk: Arc<dyn Talk>,
}

impl Opening_Impl {
    fn goes_on(&self) -> HRESULT {
        if self.talk.goes_on() { OK } else { ABORT }
    }
}

impl IArchiveOpenCallback_Impl for Opening_Impl {
    unsafe fn SetTotal(&self, _: *const u64, _: *const u64) -> HRESULT {
        self.goes_on()
    }

    unsafe fn SetCompleted(&self, _: *const u64, _: *const u64) -> HRESULT {
        self.goes_on()
    }
}

impl IArchiveOpenVolumeCallback_Impl for Opening_Impl {
    unsafe fn GetProperty(&self, id: u32, value: *mut Value) -> HRESULT {
        if id == prop::NAME {
            unsafe { Value::text(&self.name).give(value) };
        }
        OK
    }

    unsafe fn GetStream(&self, name: *const u16, stream: *mut Pointer) -> HRESULT {
        unsafe { *stream = std::ptr::null_mut() };
        let Some(folder) = &self.folder else { return FALSE };
        let name = unsafe { windows_core::PCWSTR(name).to_string() }.unwrap_or_default();
        // A part lies beside the first one and nowhere else.
        if name.is_empty() || name.contains(['/', '\\', ':', '*', '?']) || name == ".." {
            return FALSE;
        }
        let path = folder.join(name);
        if !path.is_file() {
            return FALSE;
        }
        match Parts::open(std::slice::from_ref(&path), &self.meter) {
            Ok(parts) => {
                lock(&self.found).push(path);
                unsafe { *stream = input(Box::new(parts), &self.wrong).into_raw() };
                OK
            }
            Err(e) => {
                lock(&self.wrong).get_or_insert(e);
                FALSE
            }
        }
    }
}

impl ICryptoGetTextPassword_Impl for Opening_Impl {
    unsafe fn CryptoGetTextPassword(&self, password: *mut *const u16) -> HRESULT {
        self.asked.store(true, Relaxed);
        let Some(own) = &self.password else { return ABORT };
        unsafe { *password = BSTR::from(own.as_str()).into_raw() };
        OK
    }
}

// --- Which part, which format ---

/// 7-Zip reads the comment of a ZIP with the letters of this computer's language. Most programs
/// write UTF-8 there.
fn in_utf8(comment: String) -> String {
    use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
    let wide: Vec<u16> = comment.encode_utf16().collect();
    let mut bytes = vec![0; wide.len() * 4];
    let size = unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut bytes), windows::core::PCSTR::null(), None) };
    bytes.truncate(size.max(0) as usize);
    String::from_utf8(bytes).ok().filter(|t| !t.is_empty()).unwrap_or(comment)
}

/// The ending in small letters, without the dot.
pub fn ending(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The number at the end of a word, and what is before it.
fn numbered(word: &str) -> Option<(&str, u32)> {
    let digits = word.len() - word.bytes().rev().take_while(u8::is_ascii_digit).count();
    Some((&word[..digits], word[digits..].parse().ok()?))
}

/// The files to read for the archive that `path` belongs to, beginning with the first. Those of a
/// RAR or a CAB find each other by themselves.
pub fn parts_of(path: &Path) -> Vec<PathBuf> {
    let ending = ending(path);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    // name.001, name.002: one file that was cut into pieces.
    if ending.len() >= 3 && ending.bytes().all(|b| b.is_ascii_digit()) {
        let width = ending.len();
        let part = |n: u32| path.with_file_name(format!("{stem}.{n:0width$}"));
        let all: Vec<PathBuf> = (1..).map(part).take_while(|p| p.is_file()).collect();
        if all.iter().any(|p| p.file_name() == path.file_name()) {
            let volumes = std::fs::File::open(&all[0]).is_ok_and(|mut f| {
                let mut head = [0; 6];
                f.read_exact(&mut head).is_ok() && &head == b"Rar!\x1a\x07"
            });
            return if volumes { all[..1].to_vec() } else { all };
        }
    }
    let there = |name: String| Some(path.with_file_name(name)).filter(|p| p.is_file());
    let first = match ending.as_str() {
        "rar" | "exe" => {
            let part = stem.to_lowercase();
            numbered(&part).filter(|(before, n)| before.ends_with(".part") && *n > 1).and_then(|(before, _)| {
                let width = part.len() - before.len();
                let first = format!("{}{:0width$}", &stem[..before.len()], 1);
                there(format!("{first}.{}", path.extension()?.to_string_lossy())).or_else(|| there(format!("{first}.exe")))
            })
        }
        e if e.len() == 3 && e[1..].bytes().all(|b| b.is_ascii_digit()) => match e.as_bytes()[0] {
            b'r'..=b'y' => there(format!("{stem}.rar")),
            b'z' => there(format!("{stem}.zip")).or_else(|| there(format!("{stem}.zipx"))),
            _ => None,
        },
        _ => None,
    };
    vec![first.unwrap_or_else(|| path.to_owned())]
}

/// What is left of a name without the ending that the layer put there: `a.tar.gz` holds `a.tar`.
pub fn without_ending(name: &str) -> String {
    let Some((stem, ending)) = name.rsplit_once('.').filter(|(s, _)| !s.is_empty()) else { return format!("{name}~") };
    match ending.to_lowercase().as_str() {
        "tgz" | "tbz" | "tbz2" | "txz" | "tzst" | "tlz" | "taz" | "tpz" | "tbr" | "tlz4" => format!("{stem}.tar"),
        _ => stem.to_owned(),
    }
}

/// Formats that are tried for this content, the likely ones first. The number is how far the beginning
/// is looked for.
fn candidates<'a>(lib: &'a Lib, head: &[u8], tail: &[u8], ending: &str) -> Vec<(&'a Format, u64)> {
    let named = |f: &Format| f.endings.iter().any(|e| e == ending);
    // Of a disc with both the newer list of files is complete. A disk image has its table first.
    let rank = |f: &Format| match f.name.as_str() {
        "Udf" | "GPT" => 0,
        "NTFS" => 1,
        _ if named(f) => 2,
        "PE" | "ELF" | "MachO" | "Mub" | "TE" | "FAT" | "SWF" | "FLV" => 4,
        _ => 3,
    };
    let mut sure: Vec<&Format> = lib.formats.iter().filter(|f| f.fits(head) == Some(true) && f.marked()).collect();
    sure.sort_by_key(|f| rank(f));
    let program = sure.iter().any(|f| matches!(f.name.as_str(), "PE" | "ELF" | "MachO"));
    let mut all: Vec<(&Format, u64)> = Vec::new();
    let mut add = |f: &'a Format, search: u64| {
        if !all.iter().any(|(g, s)| g.name == f.name && *s >= search) {
            all.push((f, search));
        }
    };
    let by_name = |name: &str| lib.format(name);
    // Some have their mark at the end.
    for (mark, name) in [(b"koly", "Dmg"), (b"cone", "VHD")] {
        if tail.starts_with(mark) {
            by_name(name).into_iter().for_each(|f| add(f, 0));
        }
    }
    if program {
        for name in ["7z", "Rar5", "Rar", "zip", "Nsis"] {
            by_name(name).into_iter().for_each(|f| add(f, SEARCH));
        }
    }
    sure.into_iter().for_each(|f| add(f, 0));
    if head.get(510..512) == Some(&[0x55, 0xAA]) {
        by_name("MBR").into_iter().for_each(|f| add(f, 0));
    }
    let never = ["Split", "Hash", "Base64", "IHex", "COFF", "TE"];
    lib.formats.iter().filter(|f| named(f) && !never.contains(&f.name.as_str())).for_each(|f| add(f, 0));
    // Something may stand before it.
    if !program {
        for name in ["7z", "Rar5", "Rar", "zip"] {
            by_name(name).into_iter().for_each(|f| add(f, SEARCH));
        }
    }
    all
}

/// Formats that hold one packed file. What is in it may be an archive again.
fn holds_one(format: &str) -> bool {
    matches!(format, "gzip" | "bzip2" | "xz" | "zstd" | "lzma" | "lzma86" | "Z")
}

fn read_ends(source: &mut dyn Source) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    source.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    source.take(HEAD as u64).read_to_end(&mut head)?;
    let size = source.seek(SeekFrom::End(0))?;
    let mut tail = Vec::new();
    if size >= 512 {
        source.seek(SeekFrom::End(-512))?;
        source.take(512).read_to_end(&mut tail)?;
    }
    source.seek(SeekFrom::Start(0))?;
    Ok((head, tail))
}

/// The packed file of an archive with only one, read forwards.
fn unpacked(archive: &IInArchive) -> Rewind {
    let archive = Free(archive.clone());
    Rewind::new(Box::new(move || {
        let archive = archive.again();
        Ok(Box::new(piped(move |feed| {
            let archive = archive.again();
            super::unpack::into_feed(&archive.0, 0, feed);
        })))
    }))
}

// --- Opening ---

impl Archive {
    /// Opens it, and asks for a password when its names are hidden.
    pub fn open(path: &Path, keys: &Keys, talk: &Arc<dyn Talk>) -> Result<Self> {
        if !path.is_file() {
            return Err(Trouble::Gone);
        }
        let lib = seven::find().ok_or(Trouble::NoEngine)?;
        let (mut archive, password) = unlock(path, keys, talk, |password| Self::try_open(lib, path, password, talk))?;
        archive.password = password;
        Ok(archive)
    }

    fn try_open(lib: &Lib, path: &Path, password: Option<&str>, talk: &Arc<dyn Talk>) -> Result<Self> {
        let parts = parts_of(path);
        let meter = Meter::default();
        let mut source = Parts::open(&parts, &meter)?;
        let size = source.size();
        let first = parts[0].clone();
        let mut name = first.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if parts.len() > 1 {
            name = without_ending(&name);
        }
        let mut archive = Self {
            path: first.clone(),
            parts: parts.clone(),
            size,
            layers: Vec::new(),
            meter: meter.clone(),
            wrong: Wrong::default(),
            password: None,
            hidden: false,
            inner: String::new(),
            trouble: None,
        };
        let (head, mut tail) = read_ends(&mut source)?;
        let folder = first.parent().map(Path::to_owned);
        let own = if head.starts_with(&[0x04, 0x22, 0x4D, 0x18]) {
            Some(Own::Lz4)
        } else if matches!(ending(Path::new(&name)).as_str(), "br" | "tbr") {
            Some(Own::Brotli)
        } else {
            None
        };
        let mut head = head;
        let mut source: Box<dyn Source> = Box::new(source);
        if let Some(own) = own {
            archive.layers.push(Layer { format: own.name().into(), body: Body::Own(own) });
            archive.inner = without_ending(&name);
            let mut tar = Rewind::new(Box::new(move || Ok(own.read(Parts::open(&parts, &meter)?))));
            head.clear();
            tar.by_ref().take(HEAD as u64).read_to_end(&mut head).map_err(|_| Trouble::Damaged)?;
            tar.seek(SeekFrom::Start(0))?;
            if !is_bundle(lib, &head) {
                return Ok(archive);
            }
            (source, name, tail) = (Box::new(tar), archive.inner.clone(), Vec::new());
        }
        Self::through(lib, archive, source, name, (head, tail), folder, password, talk)
    }

    /// One that is no file with a place, but open already. It has no other parts.
    pub fn from_source(mut source: Box<dyn Source>, name: &str, password: Option<&str>, talk: &Arc<dyn Talk>) -> Result<Self> {
        let lib = seven::find().ok_or(Trouble::NoEngine)?;
        let ends = read_ends(&mut *source)?;
        let size = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        let archive = Self {
            path: name.into(),
            parts: Vec::new(),
            size,
            layers: Vec::new(),
            meter: Meter::default(),
            wrong: Wrong::default(),
            password: password.map(str::to_owned),
            hidden: false,
            inner: String::new(),
            trouble: None,
        };
        Self::through(lib, archive, source, name.to_owned(), ends, None, password, talk)
    }

    /// Goes from the outer layer to the innermost. `beside` is where its other parts lie.
    #[allow(clippy::too_many_arguments)]
    fn through(lib: &Lib, mut archive: Self, mut source: Box<dyn Source>, mut name: String, (mut head, mut tail): (Vec<u8>, Vec<u8>), beside: Option<PathBuf>, password: Option<&str>, talk: &Arc<dyn Talk>) -> Result<Self> {
        while archive.layers.len() < LAYERS {
            let outer = archive.layers.is_empty();
            let folder = beside.clone().filter(|_| outer);
            // Behind a stream that only goes forwards nothing is searched.
            let tries: Vec<_> = if archive.layers.last().is_some_and(|l| holds_one(&l.format) || matches!(l.body, Body::Own(_))) {
                bundles(lib).map(|f| (f, 0)).collect()
            } else {
                candidates(lib, &head, &tail, &ending(Path::new(&name)))
            };
            let input = input(source, &archive.wrong);
            let asked = Arc::new(AtomicBool::new(false));
            let mut opened = None;
            let mut first_trouble = None;
            for (format, search) in tries {
                let found = Arc::new(Mutex::new(Vec::new()));
                let call: IArchiveOpenCallback = Opening {
                    folder: folder.clone(),
                    name: name.clone(),
                    password: password.map(str::to_owned),
                    asked: asked.clone(),
                    found: found.clone(),
                    meter: archive.meter.clone(),
                    wrong: archive.wrong.clone(),
                    talk: talk.clone(),
                }
                .into();
                let Some(reader) = lib.reader(format) else { continue };
                let done = unsafe {
                    let _ = input.Seek(0, 0, std::ptr::null_mut());
                    reader.Open(input.as_raw(), &search, call.as_raw())
                };
                if !talk.goes_on() {
                    return Err(Trouble::Stopped);
                }
                let flags = property(&reader, prop::ERROR_FLAGS).as_number().unwrap_or(0);
                const HIDDEN_HEADERS: u64 = 1 << 2;
                if asked.load(Relaxed) && (done != OK || flags & HIDDEN_HEADERS != 0) {
                    return Err(if password.is_some() { Trouble::WrongPassword } else { Trouble::NeedsPassword });
                }
                if done == OK {
                    archive.hidden |= asked.load(Relaxed);
                    if outer {
                        archive.parts.extend(lock(&found).drain(..));
                    }
                    opened = Some((format, reader));
                    break;
                }
                if let Some(e) = lock(&archive.wrong).take() {
                    first_trouble.get_or_insert(Trouble::of(&e));
                }
            }
            let Some((format, reader)) = opened else {
                // What is in it is no archive. Then it is shown as the file it is.
                return if outer { Err(first_trouble.unwrap_or(Trouble::NotAnArchive)) } else { Ok(archive) };
            };
            archive.trouble = archive.trouble.take().or_else(|| trouble_of(&reader));
            let single = holds_one(&format.name);
            archive.layers.push(Layer { format: format.name.clone(), body: Body::Seven(Free(reader.clone())) });
            let next: Option<(Box<dyn Source>, String)> = if single {
                let given = item(&reader, 0, prop::PATH).as_text().filter(|n| !n.is_empty());
                archive.inner = given.map(|n| n.rsplit(['\\', '/']).next().unwrap_or(&n).to_owned()).unwrap_or_else(|| without_ending(&name));
                let mut inner = unpacked(&reader);
                head.clear();
                // A damaged one still shows its file.
                let _ = inner.by_ref().take(HEAD as u64).read_to_end(&mut head);
                tail.clear();
                let _ = inner.seek(SeekFrom::Start(0));
                is_bundle(lib, &head).then(|| (Box::new(inner) as Box<dyn Source>, archive.inner.clone()))
            } else {
                let main = property(&reader, prop::MAIN).as_number().map(|n| n as u32);
                main.and_then(|index| {
                    let inner_name = item(&reader, index, prop::PATH).as_text().unwrap_or_default();
                    let get: IInArchiveGetStream = reader.cast().ok()?;
                    let mut raw = std::ptr::null_mut();
                    let mut inner = unsafe {
                        let done = get.GetStream(index, &mut raw);
                        Inner::take(raw).filter(|_| done == OK)?
                    };
                    (head, tail) = read_ends(&mut inner).ok()?;
                    // Only what is surely an archive, not by its name alone.
                    let sure = lib.formats.iter().any(|f| f.marked() && f.fits(&head) == Some(true)) || head.get(510..512) == Some(&[0x55, 0xAA]);
                    sure.then(|| (Box::new(inner) as Box<dyn Source>, inner_name))
                })
            };
            match next {
                Some((next, inner_name)) => (source, name) = (next, inner_name),
                None => break,
            }
        }
        Ok(archive)
    }

    /// The innermost archive, whose files are shown.
    pub fn body(&self) -> &Body {
        &self.layers.last().expect("an open archive has a layer").body
    }

    /// Unpacks what one of our own holds.
    pub fn read_own(&self, own: Own) -> std::io::Result<Box<dyn Read + Send>> {
        Ok(own.read(Parts::open(&self.parts, &self.meter)?))
    }

    /// It holds one packed file and no list.
    pub fn is_single(&self) -> bool {
        let last = self.layers.last().unwrap();
        matches!(last.body, Body::Own(_)) || holds_one(&last.format)
    }

    /// Whether 7-Zip can write it anew with changes.
    pub fn changes(&self) -> bool {
        let writes = |l: &Layer| seven::find().and_then(|lib| lib.format(&l.format)).is_some_and(|f| f.writes);
        let last = self.layers.last().unwrap();
        self.parts.len() == 1 && self.trouble.is_none() && !self.is_single() && writes(last) && match self.layers.len() {
            1 => true,
            2 => last.format == "tar" && packer_of(&self.layers[0].format).is_some(),
            _ => false,
        }
    }

    pub fn entries(&self) -> Result<Vec<Entry>> {
        let Body::Seven(Free(reader)) = self.body() else {
            return Ok(vec![Entry { path: self.inner.clone(), packed: Some(self.size), method: self.layers[0].format.clone(), ..Entry::default() }]);
        };
        let mut count = 0;
        unsafe { reader.GetNumberOfItems(&mut count) }.ok().map_err(|_| Trouble::Damaged)?;
        let single = self.is_single();
        let mut all = Vec::with_capacity(count as usize);
        for index in 0..count {
            let get = |id| item(reader, index, id);
            // Streams beside a file, and notes that a file was deleted, are no files.
            if [prop::IS_STREAM, prop::IS_ANTI, prop::IS_DELETED].iter().any(|id| get(*id).as_bool() == Some(true)) {
                continue;
            }
            let path = if single { self.inner.clone() } else { get(prop::PATH).as_text().unwrap_or_else(|| self.inner.clone()) };
            let posix = get(prop::POSIX).as_number();
            let soft = get(prop::LINK).as_text().filter(|l| !l.is_empty()).map(Link::Soft);
            let hard = || [prop::HARD_LINK, prop::COPY_LINK].iter().find_map(|id| get(*id).as_text().filter(|l| !l.is_empty())).map(Link::Hard);
            let attributes = get(prop::ATTRIB).as_number().unwrap_or(0) as u32;
            // Some only say it by the rights, as Unix has them: 0o120000 is a link.
            let mode = posix.or((attributes & 0x8000 != 0).then_some(u64::from(attributes >> 16))).unwrap_or(0) & 0o170_000;
            all.push(Entry {
                index,
                dir: get(prop::IS_DIR).as_bool().unwrap_or(false),
                size: get(prop::SIZE).as_number(),
                packed: get(prop::PACKED).as_number(),
                time: get(prop::CHANGED).as_time(),
                crc: get(prop::CRC).as_number().map(|n| n as u32),
                locked: get(prop::ENCRYPTED).as_bool().unwrap_or(false),
                method: get(prop::METHOD).as_text().unwrap_or_default(),
                link: soft.or_else(hard).or_else(|| (mode == 0o120_000).then(|| Link::Soft(String::new()))),
                block: get(prop::BLOCK).as_number(),
                attributes,
                path,
            });
        }
        Ok(all)
    }

    pub fn listing(&self) -> Result<Listing> {
        let solid = match self.body() {
            Body::Seven(Free(reader)) => property(reader, prop::SOLID).as_bool().unwrap_or(false),
            Body::Own(_) => false,
        };
        let comment = self.layers.iter().find_map(|l| match &l.body {
            // That of a WIM is a list for programs.
            Body::Seven(_) if l.format == "wim" => None,
            Body::Seven(Free(reader)) => property(reader, prop::COMMENT).as_text().filter(|c| !c.trim().is_empty()).map(|c| if l.format == "zip" { in_utf8(c) } else { c }),
            Body::Own(_) => None,
        });
        Ok(Listing {
            entries: self.entries()?,
            formats: self.layers.iter().map(|l| l.format.clone()).collect(),
            parts: self.parts.clone(),
            size: self.parts.iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum(),
            solid,
            hidden: self.hidden,
            comment: comment.unwrap_or_default(),
            changes: self.changes(),
            trouble: self.trouble.clone(),
            password: self.password.clone(),
            from_web: super::names::zone_of(&self.path).is_some(),
        })
    }
}

/// The formats that make one file of many, without packing it.
fn bundles(lib: &Lib) -> impl Iterator<Item = &Format> {
    ["tar", "Cpio"].into_iter().filter_map(|n| lib.format(n))
}

fn is_bundle(lib: &Lib, head: &[u8]) -> bool {
    bundles(lib).any(|f| f.fits(head) == Some(true))
}

/// Which formats around a `.tar` can be made again.
pub fn packer_of(format: &str) -> Option<&'static str> {
    ["gzip", "bzip2", "xz", "zstd"].into_iter().find(|f| *f == format)
}

pub fn property(of: &IInArchive, id: u32) -> Value {
    let mut value = Value::default();
    let _ = unsafe { of.GetArchiveProperty(id, &mut value) };
    value
}

pub fn item(of: &IInArchive, index: u32, id: u32) -> Value {
    let mut value = Value::default();
    let _ = unsafe { of.GetProperty(index, id, &mut value) };
    value
}

/// It opened, but 7-Zip has something to say.
fn trouble_of(reader: &IInArchive) -> Option<Trouble> {
    let flags = property(reader, prop::ERROR_FLAGS).as_number().unwrap_or(0) | property(reader, prop::WARNING_FLAGS).as_number().unwrap_or(0);
    let text = property(reader, prop::ERROR).as_text().unwrap_or_default();
    if let Some(name) = text.split("Missing volume : ").nth(1) {
        return Some(Trouble::PartMissing(name.lines().next().unwrap_or_default().trim().to_owned()));
    }
    match flags {
        // Something behind the archive is harmless.
        f if f & !(1 << 6) == 0 => None,
        f if f & (1 << 5) != 0 => Some(Trouble::CutOff),
        f if f & (1 << 7 | 1 << 8) != 0 => Some(Trouble::Method(String::new())),
        _ => Some(Trouble::Damaged),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_part_leads_to_the_first() {
        let folder = crate::scratch::Scratch::new("archive first part");
        let make = |names: &[&str]| names.iter().for_each(|n| std::fs::write(folder.join(n), "x").unwrap());
        make(&["a.7z.001", "a.7z.002", "a.7z.003", "a.7z.005", "b.part01.rar", "b.part02.rar", "c.rar", "c.r00", "c.r01", "d.zip", "d.z01", "e.part1.exe", "e.part2.rar", "lonely.r00", "photo.123"]);
        let of = |name: &str| parts_of(&folder.join(name)).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(of("a.7z.002"), ["a.7z.001", "a.7z.002", "a.7z.003"]);
        assert_eq!(of("a.7z.001").len(), 3);
        assert_eq!(of("a.7z.005"), ["a.7z.005"], "a hole before it");
        assert_eq!(of("b.part02.rar"), ["b.part01.rar"]);
        assert_eq!((of("c.r01"), of("c.rar")), (vec!["c.rar".to_owned()], vec!["c.rar".to_owned()]));
        assert_eq!((of("d.z01"), of("d.zip")), (vec!["d.zip".to_owned()], vec!["d.zip".to_owned()]));
        assert_eq!(of("e.part2.rar"), ["e.part1.exe"]);
        assert_eq!((of("lonely.r00"), of("photo.123")), (vec!["lonely.r00".to_owned()], vec!["photo.123".to_owned()]));
        // As RAR may also call its parts, each is an archive of its own.
        std::fs::write(folder.join("f.001"), b"Rar!\x1a\x07\x01\x00").unwrap();
        make(&["f.002"]);
        assert_eq!(of("f.002"), ["f.001"]);
    }

    #[test]
    fn endings_come_off() {
        for (name, inner) in [("a.tar.gz", "a.tar"), ("a.tgz", "a.tar"), ("notes.txt.xz", "notes.txt"), ("noending", "noending~"), (".gz", ".gz~")] {
            assert_eq!(without_ending(name), inner);
        }
    }
}
