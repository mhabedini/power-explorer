//! Makes archives and changes them. A new one is written under another name first and takes its
//! place only when it is whole, so a failure never costs the old one.

use super::names::{self, long};
use super::open::{Archive, Body, item, packer_of};
use super::seven::com::*;
use super::seven::{self, Lib};
use super::stream::*;
use super::unpack::{self, Report, find_password, ticks};
use super::{Answer, Entry, Keys, Question, Result, Same, Talk, Trouble};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Error, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows_core::{BSTR, HRESULT, Interface, implement};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    SevenZip,
    Zip,
    Tar,
    Gz,
    Bz2,
    Xz,
    Zst,
    Wim,
    /// Only through WinRAR.
    Rar,
}

impl Kind {
    pub const ALL: [Self; 9] = [Self::SevenZip, Self::Zip, Self::Rar, Self::Tar, Self::Gz, Self::Bz2, Self::Xz, Self::Zst, Self::Wim];

    pub fn name(self) -> &'static str {
        match self {
            Self::SevenZip => "7z",
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::Gz => "GZ",
            Self::Bz2 => "BZ2",
            Self::Xz => "XZ",
            Self::Zst => "ZST",
            Self::Wim => "WIM",
            Self::Rar => "RAR",
        }
    }

    /// Without the dot. Several files are put in a `.tar` where the format holds only one.
    pub fn ending(self, several: bool) -> &'static str {
        match self {
            Self::SevenZip => "7z",
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::Gz => if several { "tar.gz" } else { "gz" },
            Self::Bz2 => if several { "tar.bz2" } else { "bz2" },
            Self::Xz => if several { "tar.xz" } else { "xz" },
            Self::Zst => if several { "tar.zst" } else { "zst" },
            Self::Wim => "wim",
            Self::Rar => "rar",
        }
    }

    pub fn holds_one(self) -> bool {
        matches!(self, Self::Gz | Self::Bz2 | Self::Xz | Self::Zst)
    }

    pub fn methods(self) -> &'static [Method] {
        match self {
            Self::SevenZip => &[Method::Lzma2, Method::Lzma, Method::Ppmd, Method::BZip2],
            Self::Zip => &[Method::Deflate, Method::Deflate64, Method::BZip2, Method::Lzma],
            _ => &[],
        }
    }

    pub fn has_level(self) -> bool {
        !matches!(self, Self::Tar | Self::Wim)
    }

    pub fn has_password(self) -> bool {
        matches!(self, Self::SevenZip | Self::Zip | Self::Rar)
    }

    pub fn hides_names(self) -> bool {
        matches!(self, Self::SevenZip | Self::Rar)
    }

    pub fn has_solid(self) -> bool {
        matches!(self, Self::SevenZip | Self::Rar)
    }

    pub fn has_comment(self) -> bool {
        matches!(self, Self::Zip | Self::Rar)
    }

    /// The part that unpacks itself knows 7z without BZip2, and WinRAR has its own.
    pub fn has_sfx(self, method: Method) -> bool {
        self == Self::Rar || self == Self::SevenZip && method != Method::BZip2
    }

    pub fn has_dictionary(self, method: Method) -> bool {
        match self {
            Self::SevenZip | Self::Xz | Self::Rar => true,
            Self::Zip => method == Method::Lzma,
            _ => false,
        }
    }

    pub fn has_threads(self) -> bool {
        !matches!(self, Self::Tar | Self::Wim | Self::Gz)
    }

    /// Which one an archive is, for making it anew.
    pub fn of(formats: &[String]) -> Option<Self> {
        let first = formats.first()?.as_str();
        Some(match first {
            "7z" => Self::SevenZip,
            "zip" => Self::Zip,
            "tar" => Self::Tar,
            "gzip" => Self::Gz,
            "bzip2" => Self::Bz2,
            "xz" => Self::Xz,
            "zstd" => Self::Zst,
            "wim" => Self::Wim,
            "Rar" | "Rar5" => Self::Rar,
            _ => return None,
        })
    }

    fn format(self) -> Option<&'static str> {
        Some(match self {
            Self::SevenZip => "7z",
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::Gz => "gzip",
            Self::Bz2 => "bzip2",
            Self::Xz => "xz",
            Self::Wim => "wim",
            Self::Zst | Self::Rar => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    #[default]
    Lzma2,
    Lzma,
    Ppmd,
    BZip2,
    Deflate,
    Deflate64,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lzma2 => "LZMA2",
            Self::Lzma => "LZMA",
            Self::Ppmd => "PPMd",
            Self::BZip2 => "BZip2",
            Self::Deflate => "Deflate",
            Self::Deflate64 => "Deflate64",
        }
    }
}

/// How an archive is made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Making {
    pub kind: Kind,
    pub method: Method,
    /// 0 only stores, 9 packs as small as it can.
    pub level: u8,
    /// In MB. `None` leaves it to the level.
    pub dictionary: Option<u32>,
    pub solid: bool,
    /// `None`: as many as the computer has.
    pub threads: Option<u32>,
    pub hide_names: bool,
    /// The size of each part in bytes.
    pub split: Option<u64>,
    pub sfx: bool,
    pub comment: String,
    /// For RAR: so many percent more, with which WinRAR can mend it later.
    pub recovery: u8,
    /// Never saved with a preset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl Default for Making {
    fn default() -> Self {
        Self {
            kind: Kind::SevenZip,
            method: Method::Lzma2,
            level: 5,
            dictionary: None,
            solid: true,
            threads: None,
            hide_names: false,
            split: None,
            sfx: false,
            comment: String::new(),
            recovery: 0,
            password: None,
        }
    }
}

impl Making {
    /// Takes out what this kind cannot do, and puts in a method it has.
    pub fn mended(mut self) -> Self {
        let methods = self.kind.methods();
        if !methods.contains(&self.method) {
            self.method = methods.first().copied().unwrap_or_default();
        }
        self.level = self.level.min(9);
        self.dictionary = self.dictionary.filter(|_| self.kind.has_dictionary(self.method)).map(|d| d.clamp(1, 1536));
        self.threads = self.threads.filter(|_| self.kind.has_threads()).map(|t| t.clamp(1, 256));
        self.password = self.password.filter(|p| !p.is_empty() && self.kind.has_password());
        self.hide_names &= self.kind.hides_names() && self.password.is_some();
        self.sfx &= self.kind.has_sfx(self.method);
        // A program in parts would not start.
        self.split = self.split.filter(|_| !self.sfx).map(|s| s.max(1 << 16));
        if !self.kind.has_comment() {
            self.comment.clear();
        }
        self
    }

    /// Why this password cannot be used, if so.
    pub fn password_trouble(&self) -> Option<&'static str> {
        let plain = |p: &String| p.bytes().all(|b| (b' '..=b'~').contains(&b));
        let password = self.password.as_ref().filter(|_| self.kind.has_password())?;
        match self.kind {
            Kind::Zip if !plain(password) || password.len() > 99 => Some("A ZIP can only have a password with English letters, digits and signs. A 7z can have any."),
            Kind::Rar if !plain(password) => Some("WinRAR takes only passwords with English letters, digits and signs here."),
            _ => None,
        }
    }

    /// The settings as 7-Zip names them.
    fn properties(&self) -> Vec<(&'static str, Value)> {
        let mut all = Vec::new();
        let threads = |all: &mut Vec<_>| {
            if let Some(n) = self.threads {
                all.push(("mt", Value::small(n)));
            }
        };
        let level = Value::small(self.level.into());
        let dictionary = self.dictionary.map(|d| Value::text(&format!("{d}m")));
        match self.kind {
            Kind::SevenZip => {
                all.push(("x", level));
                all.push(("0", Value::text(if self.level == 0 { "Copy" } else { self.method.name() })));
                if let Some(size) = dictionary.filter(|_| self.level > 0) {
                    all.push((if self.method == Method::Ppmd { "0mem" } else { "0d" }, size));
                }
                all.push(("s", Value::text(if self.solid { "on" } else { "off" })));
                if self.password.is_some() {
                    all.push(("he", Value::text(if self.hide_names { "on" } else { "off" })));
                }
                threads(&mut all);
            }
            Kind::Zip => {
                all.push(("x", level));
                all.push(("m", Value::text(if self.level == 0 { "Copy" } else { self.method.name() })));
                if let Some(size) = dictionary.filter(|_| self.level > 0) {
                    all.push(("d", size));
                }
                // Names in any language, for every program.
                all.push(("cu", Value::text("on")));
                if self.password.is_some() {
                    all.push(("em", Value::text("AES256")));
                }
                threads(&mut all);
            }
            Kind::Gz | Kind::Bz2 | Kind::Xz => {
                all.push(("x", Value::small(self.level.max(1).into())));
                all.extend(dictionary.map(|size| ("d", size)));
                threads(&mut all);
            }
            _ => {}
        }
        all
    }
}

// --- What goes in ---

/// One file or folder of the new archive.
#[derive(Clone, Debug, Default)]
struct Item {
    /// With `\` between the folders.
    name: String,
    /// On the drive. A new folder has none.
    source: Option<PathBuf>,
    dir: bool,
    size: u64,
    changed: u64,
    created: u64,
    read: u64,
    attributes: u32,
    /// Its number in the old archive.
    old: Option<u32>,
    renamed: bool,
}

impl Item {
    fn of(name: String, source: &Path, about: &std::fs::Metadata) -> Self {
        Self {
            name,
            source: Some(source.to_owned()),
            dir: about.is_dir(),
            size: if about.is_dir() { 0 } else { about.len() },
            changed: about.last_write_time(),
            created: about.creation_time(),
            read: about.last_access_time(),
            // Folder, read-only, hidden, system, to be saved.
            attributes: about.file_attributes() & 0x37,
            ..Self::default()
        }
    }
}

/// Everything below these files and folders, each folder before what is in it.
fn gather(sources: &[(PathBuf, String)], but: &[PathBuf], report: &mut Report, talk: &Arc<dyn Talk>) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    let mut names = HashSet::new();
    let but: Vec<String> = but.iter().map(|p| names::short(p).to_string_lossy().to_lowercase()).collect();
    for (source, name) in sources {
        let source = std::path::absolute(source)?;
        // Files of the same name from two folders.
        let name = names::free(Path::new(name), |n| names.contains(&n.to_string_lossy().to_lowercase())).to_string_lossy().into_owned();
        names.insert(name.to_lowercase());
        let mut waiting = vec![(long(&source), name)];
        while let Some((path, name)) = waiting.pop() {
            if !talk.goes_on() {
                return Err(Trouble::Stopped);
            }
            if but.contains(&names::short(&path).to_string_lossy().to_lowercase()) {
                continue;
            }
            let link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
            let about = match std::fs::metadata(&path) {
                // A link to a folder may lead back here and never end.
                Ok(m) if m.is_dir() && link => {
                    report.left_out.push(name);
                    continue;
                }
                Ok(m) => m,
                Err(e) => {
                    report.bad.push((name, Trouble::of(&e)));
                    continue;
                }
            };
            if about.is_dir() {
                match std::fs::read_dir(&path) {
                    Ok(inside) => {
                        let mut inside: Vec<_> = inside.flatten().map(|e| (e.path(), format!("{name}\\{}", e.file_name().to_string_lossy()))).collect();
                        inside.sort_by(|a, b| b.1.cmp(&a.1));
                        waiting.extend(inside);
                    }
                    Err(e) => report.bad.push((name.clone(), Trouble::of(&e))),
                }
            }
            items.push(Item::of(name, &path, &about));
        }
    }
    Ok(items)
}

// --- What 7-Zip asks while it packs ---

/// Counts what is read, so that the sources tell how far it is.
struct Counted {
    from: Box<dyn Read + Send>,
    /// Exactly so many bytes come, also when the file changes meanwhile.
    left: u64,
    read: Arc<AtomicU64>,
    talk: Arc<dyn Talk>,
    all: u64,
}

impl Read for Counted {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if !self.talk.goes_on() {
            return Err(ErrorKind::Interrupted.into());
        }
        let most = into.len().min(self.left.min(1 << 30) as usize);
        if most == 0 {
            return Ok(0);
        }
        let mut n = self.from.read(&mut into[..most])?;
        if n == 0 {
            into[..most].fill(0);
            n = most;
        }
        self.left -= n as u64;
        let done = self.read.fetch_add(n as u64, Relaxed) + n as u64;
        self.talk.progress(done.min(self.all), self.all);
        Ok(n)
    }
}

struct Packing {
    items: Vec<Item>,
    /// The archive that is changed.
    old: Option<Free<IInArchive>>,
    password: Option<String>,
    talk: Arc<dyn Talk>,
    /// Of all new files.
    all: u64,
    read: Arc<AtomicU64>,
    report: Mutex<Report>,
    wrong: Wrong,
    /// Files that could not be opened.
    lost: AtomicU64,
    /// Instead of a file: what another one writes.
    tap: Mutex<Option<Box<dyn Read + Send>>>,
}

unsafe impl Sync for Packing {}

impl Packing {
    /// What came of it. 7-Zip does not ask for files that are empty, so they are counted here.
    fn report(&self) -> Report {
        let mut report = std::mem::take(&mut *lock(&self.report));
        report.files = self.items.iter().filter(|i| i.source.is_some() && !i.dir).count() as u64 - self.lost.load(Relaxed);
        report
    }
}

#[implement(IArchiveUpdateCallback, ICryptoGetTextPassword, ICryptoGetTextPassword2)]
struct Updating {
    of: Arc<Packing>,
    total: AtomicU64,
}

impl Updating_Impl {
    fn goes_on(&self) -> HRESULT {
        if self.of.talk.goes_on() { OK } else { ABORT }
    }
}

impl IProgress_Impl for Updating_Impl {
    unsafe fn SetTotal(&self, total: u64) -> HRESULT {
        self.total.store(total, Relaxed);
        self.goes_on()
    }

    unsafe fn SetCompleted(&self, done: *const u64) -> HRESULT {
        // A change copies most of the old archive. Only 7-Zip knows how far that is.
        if self.of.old.is_some() && !done.is_null() {
            self.of.talk.progress(unsafe { *done }, self.total.load(Relaxed));
        }
        self.goes_on()
    }
}

impl IArchiveUpdateCallback_Impl for Updating_Impl {
    unsafe fn GetUpdateItemInfo(&self, index: u32, new_data: *mut i32, new_props: *mut i32, old: *mut u32) -> HRESULT {
        let Some(item) = self.of.items.get(index as usize) else { return INVALID };
        unsafe {
            if !new_data.is_null() {
                *new_data = item.old.is_none().into();
            }
            if !new_props.is_null() {
                *new_props = (item.old.is_none() || item.renamed).into();
            }
            if !old.is_null() {
                *old = item.old.unwrap_or(u32::MAX);
            }
        }
        OK
    }

    unsafe fn GetProperty(&self, index: u32, id: u32, value: *mut Value) -> HRESULT {
        let Some(item) = self.of.items.get(index as usize) else { return INVALID };
        let given = match (id, item.old, &self.of.old) {
            (prop::PATH, ..) => Value::text(&item.name),
            // Everything else stays as it was.
            (_, Some(old), Some(Free(reader))) => super::open::item(reader, old, id),
            (prop::IS_DIR, ..) => Value::yes(item.dir),
            (prop::IS_ANTI | prop::IS_STREAM, ..) => Value::yes(false),
            (prop::SIZE, ..) => Value::large(item.size),
            (prop::ATTRIB, ..) => Value::small(item.attributes),
            (prop::CHANGED, ..) if item.changed > 0 => Value::time(item.changed),
            (prop::CREATED, ..) if item.created > 0 => Value::time(item.created),
            (prop::READ, ..) if item.read > 0 => Value::time(item.read),
            _ => Value::default(),
        };
        unsafe { given.give(value) };
        OK
    }

    unsafe fn GetStream(&self, index: u32, stream: *mut Pointer) -> HRESULT {
        unsafe { *stream = std::ptr::null_mut() };
        let of = &self.of;
        if !of.talk.goes_on() {
            return ABORT;
        }
        let Some(item) = of.items.get(index as usize) else { return INVALID };
        if let Some(tap) = lock(&of.tap).take() {
            unsafe { *stream = input_once(tap, &of.wrong).into_raw() };
            return OK;
        }
        of.talk.at(&item.name);
        let Some(source) = item.source.as_ref().filter(|_| !item.dir) else { return OK };
        match File::open(source) {
            Ok(file) => {
                let mut report = lock(&of.report);
                report.bytes += item.size;
                if file.metadata().is_ok_and(|m| m.len() != item.size) {
                    report.bad.push((item.name.clone(), Trouble::Windows("It changed while it was read.".into())));
                }
                let from = Counted { from: Box::new(file), left: item.size, read: of.read.clone(), talk: of.talk.clone(), all: of.all };
                unsafe { *stream = input_once(Box::new(from), &of.wrong).into_raw() };
                OK
            }
            Err(e) => {
                // It is left out, and the others go on.
                lock(&of.report).bad.push((item.name.clone(), Trouble::of(&e)));
                of.read.fetch_add(item.size, Relaxed);
                of.lost.fetch_add(1, Relaxed);
                FALSE
            }
        }
    }

    unsafe fn SetOperationResult(&self, _: i32) -> HRESULT {
        self.goes_on()
    }
}

impl ICryptoGetTextPassword_Impl for Updating_Impl {
    unsafe fn CryptoGetTextPassword(&self, password: *mut *const u16) -> HRESULT {
        unsafe { *password = BSTR::from(self.of.password.as_deref().unwrap_or_default()).into_raw() };
        OK
    }
}

impl ICryptoGetTextPassword2_Impl for Updating_Impl {
    unsafe fn CryptoGetTextPassword2(&self, is_set: *mut i32, password: *mut *const u16) -> HRESULT {
        unsafe {
            *is_set = self.of.password.is_some().into();
            *password = BSTR::from(self.of.password.as_deref().unwrap_or_default()).into_raw();
        }
        OK
    }
}

fn set(writer: &IOutArchive, properties: &[(&str, Value)]) -> Result<()> {
    if properties.is_empty() {
        return Ok(());
    }
    let setter: ISetProperties = writer.cast().map_err(|_| Trouble::Cannot)?;
    let names: Vec<Vec<u16>> = properties.iter().map(|(n, _)| crate::win::wide(n)).collect();
    let names: Vec<*const u16> = names.iter().map(|n| n.as_ptr()).collect();
    let values: Vec<Value> = properties.iter().map(|(_, v)| v.clone()).collect();
    unsafe { setter.SetProperties(names.as_ptr(), values.as_ptr(), names.len() as u32) }.ok().map_err(|_| Trouble::Cannot)
}

fn went(done: HRESULT, wrong: &Wrong, talk: &Arc<dyn Talk>) -> Result<()> {
    if !talk.goes_on() {
        return Err(Trouble::Stopped);
    }
    match (done, lock(wrong).take()) {
        (OK, _) => Ok(()),
        (_, Some(e)) => Err(Trouble::of(&e)),
        (ABORT, None) => Err(Trouble::Stopped),
        (NO_MEMORY, None) => Err(Trouble::Windows("There is not enough memory. Choose a smaller dictionary.".into())),
        (NOT_BUILT | INVALID, None) => Err(Trouble::Cannot),
        (code, None) => Err(Trouble::Windows(code.message())),
    }
}

/// Writes with one of 7-Zip's formats.
fn write(writer: &IOutArchive, stream: Pointer, packing: &Arc<Packing>) -> Result<()> {
    let call: IArchiveUpdateCallback = Updating { of: packing.clone(), total: AtomicU64::new(0) }.into();
    let done = unsafe { writer.UpdateItems(stream, packing.items.len() as u32, call.as_raw()) };
    went(done, &packing.wrong, &packing.talk)
}

/// A file that begins with something else, for archives that unpack themselves.
struct Behind {
    file: Box<dyn Target>,
    start: u64,
}

impl Write for Behind {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.file.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Behind {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = if let SeekFrom::Start(n) = to { SeekFrom::Start(self.start + n) } else { to };
        self.file.seek(to)?.checked_sub(self.start).ok_or_else(|| ErrorKind::InvalidInput.into())
    }
}

impl Target for Behind {
    fn cut(&mut self, size: u64) -> io::Result<()> {
        self.file.cut(self.start + size)
    }
}

/// Lets go of a file only when both 7-Zip and who gave it have.
struct Shared(Arc<Mutex<Box<dyn Target>>>);

impl Write for Shared {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        lock(&self.0).write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        lock(&self.0).flush()
    }
}

impl Seek for Shared {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        lock(&self.0).seek(to)
    }
}

impl Target for Shared {
    fn cut(&mut self, size: u64) -> io::Result<()> {
        lock(&self.0).cut(size)
    }
}

/// How large a `.tar` of these becomes, for the progress.
fn tar_size(items: &[Item]) -> u64 {
    items.iter().map(|i| 512 + i.size.next_multiple_of(512)).sum::<u64>() + 1024
}

/// Packs what `from` writes into one file of a format that holds only one.
fn pack_one(lib: &Lib, making: &Making, name: &str, size: u64, from: Box<dyn Read + Send>, to: Box<dyn Target>, talk: &Arc<dyn Talk>) -> Result<()> {
    if making.kind == Kind::Zst {
        return zstd_pack(making, size, from, to, talk);
    }
    let format = making.kind.format().and_then(|f| lib.format(f)).ok_or(Trouble::Cannot)?;
    let writer = lib.writer(format).ok_or(Trouble::Cannot)?;
    set(&writer, &making.properties())?;
    let packing = Arc::new(Packing {
        items: vec![Item { name: name.to_owned(), size, changed: ticks(std::time::SystemTime::now()), attributes: 0x20, ..Item::default() }],
        old: None,
        password: None,
        talk: talk.clone(),
        all: size,
        read: Arc::default(),
        report: Mutex::default(),
        wrong: Wrong::default(),
        lost: AtomicU64::new(0),
        tap: Mutex::new(Some(from)),
    });
    let out = output(to, &packing.wrong);
    write(&writer, out.as_raw(), &packing)
}

fn zstd_pack(making: &Making, size: u64, mut from: Box<dyn Read + Send>, to: Box<dyn Target>, talk: &Arc<dyn Talk>) -> Result<()> {
    // From 1 to 19. More needs more memory for unpacking than others allow.
    let level = [1, 1, 3, 5, 7, 9, 12, 15, 17, 19][making.level.min(9) as usize];
    let threads = making.threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get() as u32));
    let mut packer = zstd::Encoder::new(to, level)?;
    packer.include_checksum(true)?;
    if threads > 1 && size > 1 << 22 {
        packer.multithread(threads.min(64))?;
    }
    let mut piece = vec![0; 1 << 18];
    loop {
        if !talk.goes_on() {
            return Err(Trouble::Stopped);
        }
        match from.read(&mut piece)? {
            0 => break,
            n => packer.write_all(&piece[..n])?,
        }
    }
    packer.finish()?.flush()?;
    Ok(())
}

// --- Making ---

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub to: PathBuf,
    pub sources: Vec<PathBuf>,
    pub making: Making,
    /// If there is a file of that name.
    #[serde(default)]
    pub same: Same,
    /// The files go to the Recycle Bin once the archive has been tested.
    #[serde(default)]
    pub delete_after: bool,
    /// Reads the archive again when it is made.
    #[serde(default)]
    pub test: bool,
}

/// The name in the archive of each source: its own.
fn top_names(sources: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let name = |p: &PathBuf| {
        let own = p.file_name().map(|n| n.to_string_lossy().into_owned());
        // A whole drive has only its letter.
        own.unwrap_or_else(|| p.to_string_lossy().chars().filter(|c| c.is_alphanumeric()).collect())
    };
    sources.iter().map(|s| (s.clone(), name(s))).collect()
}

/// Asks when there is such a file already. `None` leaves it.
fn place(to: &Path, same: Same, size: Option<u64>, talk: &Arc<dyn Talk>) -> Result<Option<PathBuf>> {
    let Ok(there) = std::fs::metadata(to) else { return Ok(Some(to.to_owned())) };
    let mut same = same;
    if same == Same::Ask {
        let question = Question::Exists { path: names::short(to), old: (there.len(), there.last_write_time()), new: (size, None) };
        match talk.ask(question) {
            Answer::Same(answer, _) => same = answer,
            _ => return Err(Trouble::Stopped),
        }
    }
    Ok(match same {
        Same::Replace if there.is_file() => Some(to.to_owned()),
        Same::Both => Some(names::free(to, Path::exists)),
        Same::Replace => return Err(Trouble::Windows("A folder has the name of the file.".into())),
        _ => None,
    })
}

/// The name under which something is written until it is whole.
fn aside(to: &Path, word: &str) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(format!(".{word}-{}", std::process::id()));
    name.into()
}

/// Deletes half files when it is dropped before [`Half::keep`].
struct Half(Arc<Mutex<Vec<PathBuf>>>);

impl Half {
    fn keep(self) {
        lock(&self.0).clear();
    }
}

impl Drop for Half {
    fn drop(&mut self) {
        for path in lock(&self.0).drain(..) {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn make(order: &Order, talk: &Arc<dyn Talk>) -> Result<Report> {
    let making = order.making.clone().mended();
    if let Some(why) = making.password_trouble() {
        return Err(Trouble::Windows(why.into()));
    }
    if making.kind == Kind::Rar {
        return super::rar::make(order, &making, talk);
    }
    let lib = seven::find().ok_or(Trouble::NoEngine)?;
    let mut to = std::path::absolute(&order.to)?;
    let first = if making.split.is_some() { Splitter::part(&to, 1) } else { to.clone() };
    let Some(place) = place(&first, order.same, None, talk)? else {
        return Ok(Report { to, skipped: 1, ..Report::default() });
    };
    if place != first {
        to = if making.split.is_some() { names::free(&to, |p| Splitter::part(p, 1).exists()) } else { place };
    }
    let mut report = Report::default();
    let items = gather(&top_names(&order.sources), std::slice::from_ref(&to), &mut report, talk)?;
    if items.is_empty() {
        return Err(report.bad.pop().map_or(Trouble::Gone, |(_, t)| t));
    }
    let made = Arc::new(Mutex::new(Vec::new()));
    let half = Half(made.clone());
    let fresh = aside(&long(&to), "making");
    let mut target: Box<dyn Target> = match making.split {
        Some(most) => Box::new(Splitter::new(&fresh, most, &made)),
        None => {
            let file = File::options().read(true).write(true).create_new(true).open(&fresh)?;
            lock(&made).push(fresh.clone());
            Box::new(file)
        }
    };
    if making.sfx {
        let stub = std::fs::read(lib.folder.join(seven::SFX)).map_err(|_| Trouble::NoEngine)?;
        target.write_all(&stub)?;
        target = Box::new(Behind { file: target, start: stub.len() as u64 });
    }
    // A name that promises a TAR gets one, also for a single file.
    let tar = super::open::without_ending(&order.to.file_name().unwrap_or_default().to_string_lossy()).to_lowercase().ends_with(".tar");
    let done = write_new(lib, &making, tar, items, target, report, talk)?;
    let mut report = done;
    // Under their real names now. The numbers stay.
    let from: Vec<PathBuf> = lock(&made).clone();
    let end = |path: &Path| path.to_string_lossy()[fresh.to_string_lossy().len()..].to_owned();
    for path in &from {
        let mut name = long(&to).into_os_string();
        name.push(end(path));
        std::fs::rename(path, name)?;
    }
    half.keep();
    let first = if making.split.is_some() { Splitter::part(&to, 1) } else { to.clone() };
    // Parts of an older one that was longer would be read as belonging to this one.
    if making.split.is_some() {
        let old: Vec<String> = (from.len() + 1..).map(|n| Splitter::part(&to, n)).take_while(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()).collect();
        crate::win::recycle(&old).map_err(Trouble::Windows)?;
    }
    if order.test || order.delete_after {
        let keys = Keys { given: making.password.clone(), saved: Vec::new() };
        let tested = unpack::test(&first, &keys, talk)?;
        report.bad.extend(tested.bad);
    }
    if order.delete_after && report.bad.is_empty() && report.left_out.is_empty() {
        let sources: Vec<String> = order.sources.iter().filter_map(|s| std::path::absolute(s).ok()).map(|s| s.to_string_lossy().into_owned()).collect();
        crate::win::recycle(&sources).map_err(Trouble::Windows)?;
    }
    report.to = first;
    Ok(report)
}

/// Writes a new archive with these files. `tar`: also a single file goes into a TAR first, where the
/// format only packs one.
fn write_new(lib: &'static Lib, making: &Making, tar: bool, items: Vec<Item>, target: Box<dyn Target>, report: Report, talk: &Arc<dyn Talk>) -> Result<Report> {
    let single = making.kind.holds_one();
    let one = single && !tar && items.len() == 1 && !items[0].dir;
    let all: u64 = items.iter().map(|i| i.size).sum();
    let packing = |items| Packing {
        items,
        old: None,
        password: making.password.clone(),
        talk: talk.clone(),
        all,
        read: Arc::default(),
        report: Mutex::new(report.clone()),
        wrong: Wrong::default(),
        lost: AtomicU64::new(0),
        tap: Mutex::new(None),
    };
    if one {
        let item = &items[0];
        talk.at(&item.name);
        let source = item.source.as_ref().ok_or(Trouble::Gone)?;
        let from = Counted { from: Box::new(File::open(source)?), left: item.size, read: Arc::default(), talk: talk.clone(), all };
        pack_one(lib, making, &item.name, item.size, Box::new(from), target, talk)?;
        return Ok(Report { files: 1, bytes: all, ..report });
    }
    if single {
        let size = tar_size(&items);
        let packing = Arc::new(packing(items));
        let from = tarred(lib, &packing)?;
        pack_one(lib, making, "archive.tar", size, Box::new(from), target, talk)?;
        return Ok(packing.report());
    }
    let format = making.kind.format().and_then(|f| lib.format(f)).ok_or(Trouble::Cannot)?;
    let writer = lib.writer(format).ok_or(Trouble::Cannot)?;
    set(&writer, &making.properties())?;
    let packing = Arc::new(packing(items));
    let target = Arc::new(Mutex::new(target));
    let out = output(Box::new(Shared(target.clone())), &packing.wrong);
    write(&writer, out.as_raw(), &packing)?;
    if making.kind == Kind::Zip && !making.comment.is_empty() {
        comment(&mut **lock(&target), &making.comment)?;
    }
    Ok(packing.report())
}

/// A new ZIP ends with the length of its comment, which is 0 yet.
fn comment(zip: &mut dyn Target, text: &str) -> io::Result<()> {
    let mut end = text.len().min(0xFFFF);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    zip.seek(SeekFrom::End(-2))?;
    zip.write_all(&(end as u16).to_le_bytes())?;
    zip.write_all(&text.as_bytes()[..end])
}

/// A `.tar` that is made while it is read.
fn tarred(lib: &'static Lib, packing: &Arc<Packing>) -> Result<Tap> {
    let format = lib.format("tar").ok_or(Trouble::Cannot)?;
    let writer = match &packing.old {
        Some(Free(reader)) => reader.cast().map_err(|_| Trouble::Cannot)?,
        None => lib.writer(format).ok_or(Trouble::Cannot)?,
    };
    let (writer, packing) = (Free::<IOutArchive>(writer), packing.clone());
    Ok(piped(move |feed| {
        let writer = writer.again();
        let feed = Arc::new(Mutex::new(Some(feed)));
        struct Through(Arc<Mutex<Option<Feed>>>);
        impl Write for Through {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                lock(&self.0).as_mut().ok_or(ErrorKind::BrokenPipe)?.write(data)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let done = {
            let out = output_once(Box::new(Through(feed.clone())), &packing.wrong);
            write(&writer.0, out.as_raw(), &packing)
        };
        let feed = lock(&feed).take();
        if let Some(feed) = feed {
            feed.end(done.map_err(|t| match t {
                Trouble::Stopped => ErrorKind::Interrupted.into(),
                Trouble::NoRoom => Error::from_raw_os_error(112),
                t => Error::other(t.text()),
            }));
        }
    }))
}

// --- Changing ---

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    /// Paths in the archive. A folder goes with all that is in it.
    #[serde(default)]
    pub delete: Vec<String>,
    /// Old and new path.
    #[serde(default)]
    pub rename: Vec<(String, String)>,
    /// A file or folder of the drive, and its path in the archive.
    #[serde(default)]
    pub add: Vec<(PathBuf, String)>,
    #[serde(default)]
    pub new_folders: Vec<String>,
}

/// `path` is `folder` or in it. Then what comes behind.
fn within<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    path.strip_prefix(folder).filter(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
}

pub fn change(path: &Path, changes: &Changes, keys: &Keys, talk: &Arc<dyn Talk>) -> Result<Report> {
    let lib = seven::find().ok_or(Trouble::NoEngine)?;
    let mut archive = Archive::open(path, keys, talk)?;
    if archive.layers[0].format.starts_with("Rar") {
        return super::rar::change(&archive, changes, talk);
    }
    if !archive.changes() {
        return Err(Trouble::Cannot);
    }
    let entries = archive.entries()?;
    if !changes.add.is_empty() || archive.layers[0].format == "7z" {
        find_password(&mut archive, &entries, keys, talk)?;
    }
    let mut report = Report::default();
    let (items, expected) = changed_items(&archive, &entries, changes, &mut report, talk)?;

    let (Body::Seven(Free(reader)), Body::Seven(Free(outer))) = (archive.body(), &archive.layers[0].body) else { return Err(Trouble::Cannot) };
    let making = Making {
        kind: Kind::of(&archive.layers.iter().map(|l| l.format.clone()).collect::<Vec<_>>()).ok_or(Trouble::Cannot)?,
        hide_names: archive.hidden,
        password: archive.password.clone(),
        ..Making::default()
    }
    .mended();
    if let Some(why) = making.password_trouble().filter(|_| !changes.add.is_empty()) {
        return Err(Trouble::Windows(why.into()));
    }
    let all = items.iter().filter(|i| i.old.is_none()).map(|i| i.size).sum();
    let size = tar_size(&items) + entries.iter().filter_map(|e| e.size).sum::<u64>();
    let packing = Arc::new(Packing {
        items,
        old: Some(Free(reader.clone())),
        password: archive.password.clone(),
        talk: talk.clone(),
        all,
        read: Arc::default(),
        report: Mutex::new(report),
        wrong: Wrong::default(),
        lost: AtomicU64::new(0),
        tap: Mutex::new(None),
    });
    let place = long(&std::path::absolute(&archive.path)?);
    let fresh = aside(&place, "changing");
    let half = Half(Arc::new(Mutex::new(vec![fresh.clone()])));
    let file: Box<dyn Target> = Box::new(File::options().read(true).write(true).create_new(true).open(&fresh)?);
    if archive.layers.len() == 1 {
        let writer: IOutArchive = outer.cast().map_err(|_| Trouble::Cannot)?;
        let new_data = packing.items.iter().any(|i| i.old.is_none() && !i.dir);
        // For a 7z the method also counts for what is packed together with a deleted file.
        if new_data || making.kind == Kind::SevenZip {
            set(&writer, &making.properties())?;
        }
        let out = output(file, &packing.wrong);
        write(&writer, out.as_raw(), &packing)?;
    } else {
        packer_of(&archive.layers[0].format).ok_or(Trouble::Cannot)?;
        let from = tarred(lib, &packing)?;
        pack_one(lib, &making, &archive.inner, size, Box::new(from), file, talk)?;
    }
    let mut report = packing.report();
    let password = archive.password.clone();
    // Lets go of the old file.
    drop((packing, archive));
    check(&fresh, &place, &expected, password.as_deref(), &report, talk)?;
    half.keep();
    swap(&fresh, &place)?;
    report.to = names::short(&place);
    report.password = password;
    Ok(report)
}

/// What is to be in the archive after the change: name, size and checksum where they are known.
type Expected = Vec<(String, Option<u64>, Option<u32>)>;

fn changed_items(archive: &Archive, entries: &[Entry], changes: &Changes, report: &mut Report, talk: &Arc<dyn Talk>) -> Result<(Vec<Item>, Expected)> {
    let Body::Seven(Free(reader)) = archive.body() else { return Err(Trouble::Cannot) };
    let but = [archive.path.clone()];
    let mut new = gather(&changes.add, &but, report, talk)?;
    let now = ticks(std::time::SystemTime::now());
    new.extend(changes.new_folders.iter().map(|name| Item { name: name.clone(), dir: true, changed: now, created: now, attributes: 0x10, ..Item::default() }));
    let replaced: HashSet<String> = new.iter().map(|i| i.name.to_lowercase()).collect();
    let mut count = 0;
    unsafe { reader.GetNumberOfItems(&mut count) }.ok().map_err(|_| Trouble::Damaged)?;
    let known: std::collections::HashMap<u32, &Entry> = entries.iter().map(|e| (e.index, e)).collect();
    let (mut items, mut expected) = (Vec::new(), Expected::new());
    let mut left = HashSet::new();
    for index in 0..count {
        // Also what the list does not show, as streams of a file.
        let entry = known.get(&index).copied();
        let path = entry.map_or_else(|| item(reader, index, prop::PATH).as_text().unwrap_or_default(), |e| e.path.clone());
        let file = if entry.is_some() { path.as_str() } else { path.split(':').next().unwrap_or(&path) };
        if changes.delete.iter().any(|d| within(file, d).is_some()) {
            continue;
        }
        // A folder that is there already stays as it is.
        if replaced.contains(&file.to_lowercase()) {
            if entry.is_none_or(|e| !e.dir) {
                continue;
            }
            left.insert(file.to_lowercase());
        }
        let to = changes.rename.iter().find_map(|(from, to)| within(&path, from).map(|rest| format!("{to}{rest}")));
        let name = to.clone().unwrap_or(path);
        if let Some(e) = entry {
            expected.push((name.clone(), e.size.filter(|_| !e.dir), e.crc));
        }
        items.push(Item { name, dir: entry.is_some_and(|e| e.dir), old: Some(index), renamed: to.is_some(), ..Item::default() });
    }
    new.retain(|i| !i.dir || !left.contains(&i.name.to_lowercase()));
    let taken: HashSet<String> = items.iter().map(|i| i.name.to_lowercase()).collect();
    if taken.len() < items.len() && !changes.rename.is_empty() {
        let mut seen = HashSet::new();
        let twice = items.iter().filter(|i| i.renamed).any(|i| !seen.insert(i.name.to_lowercase()) || items.iter().any(|o| !o.renamed && o.name.to_lowercase() == i.name.to_lowercase()));
        if twice {
            return Err(Trouble::Windows("There is a file with this name already.".into()));
        }
    }
    expected.extend(new.iter().map(|i| (i.name.clone(), None, None)));
    items.extend(new);
    Ok((items, expected))
}

/// Opens the new archive and looks whether everything is in it.
fn check(fresh: &Path, old: &Path, expected: &Expected, password: Option<&str>, report: &Report, talk: &Arc<dyn Talk>) -> Result<()> {
    // The name helps where the content says nothing.
    let probe = Archive::open(fresh, &Keys { given: password.map(str::to_owned), saved: Vec::new() }, talk);
    // An empty archive cannot always be opened again.
    let entries = match probe {
        Ok(a) => a.entries()?,
        Err(_) if expected.is_empty() => Vec::new(),
        Err(t) => return Err(t),
    };
    let lower = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let there: std::collections::HashMap<String, &Entry> = entries.iter().map(|e| (lower(&e.path), e)).collect();
    let whole = expected.iter().all(|(name, size, crc)| {
        let skipped = || report.bad.iter().any(|(n, _)| n == name);
        there.get(&lower(name)).map_or_else(skipped, |e| size.is_none_or(|s| e.size.is_none_or(|n| n == s)) && crc.is_none_or(|c| e.crc.is_none_or(|n| n == c)))
    });
    let _ = old;
    if whole { Ok(()) } else { Err(Trouble::Windows("The new archive was not whole. The old one stays as it was.".into())) }
}

/// The new archive takes the place of the old one, which goes to the Recycle Bin.
pub fn swap(fresh: &Path, place: &Path) -> Result<()> {
    let zone = names::zone_of(place);
    let name = place.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let time = crate::win::local_time(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())).replace(':', "-");
    let ending = place.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let before = names::free(&place.with_file_name(format!("{name} (before {time}){ending}")), Path::exists);
    std::fs::rename(place, &before)?;
    if let Err(e) = std::fs::rename(fresh, place) {
        std::fs::rename(&before, place)?;
        return Err(Trouble::of(&e));
    }
    if let Some(zone) = zone {
        let _ = names::mark(place, zone);
    }
    if has_bin(place) {
        crate::win::recycle(&[names::short(&before).to_string_lossy().into_owned()]).map_err(Trouble::Windows)
    } else {
        std::fs::remove_file(&before).map_err(|e| Trouble::of(&e))
    }
}

/// Sticks and drives of other computers have no Recycle Bin.
pub fn has_bin(path: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const FIXED: u32 = 3;
    let path = names::short(path);
    let root = path.ancestors().last().map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe { GetDriveTypeW(windows::core::PCWSTR(crate::win::wide(&root).as_ptr())) == FIXED }
}

// --- Another format, and saving what is left ---

/// A part of the whole work, for the progress.
struct Phase {
    talk: Arc<dyn Talk>,
    from: f64,
    to: f64,
}

impl Talk for Phase {
    fn goes_on(&self) -> bool {
        self.talk.goes_on()
    }

    fn progress(&self, done: u64, all: u64) {
        const WHOLE: f64 = 1_000_000.0;
        let share = if all == 0 { 0.0 } else { (done as f64 / all as f64).min(1.0) };
        self.talk.progress(((self.from + share * (self.to - self.from)) * WHOLE) as u64, WHOLE as u64);
    }

    fn at(&self, name: &str) {
        self.talk.at(name);
    }

    fn ask(&self, what: Question) -> Answer {
        self.talk.ask(what)
    }
}

/// A folder for a while, which goes with all that is in it. It is made here and nobody else uses it.
struct Workshop(PathBuf);

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Convert {
    pub archive: PathBuf,
    pub to: PathBuf,
    pub making: Making,
    #[serde(default)]
    pub same: Same,
    #[serde(default)]
    pub keys: Keys,
    /// It is damaged. What cannot be read is left out.
    #[serde(default)]
    pub rescue: bool,
}

pub fn convert(order: &Convert, talk: &Arc<dyn Talk>) -> Result<Report> {
    let Some(to) = place(&std::path::absolute(&order.to)?, order.same, None, talk)? else {
        return Ok(Report { to: order.to.clone(), skipped: 1, ..Report::default() });
    };
    let shop = Workshop(aside(&long(&to), "work"));
    std::fs::create_dir(&shop.0)?;
    let phase = |from, to| -> Arc<dyn Talk> { Arc::new(Phase { talk: talk.clone(), from, to }) };
    let taken = unpack::unpack(&unpack::Order { archive: order.archive.clone(), to: names::short(&shop.0), items: None, base: String::new(), own_folder: false, same: Same::Both, keep_damaged: false, keys: order.keys.clone() }, &phase(0.0, 0.4))?;
    if !order.rescue && let Some((_, trouble)) = taken.bad.first() {
        return Err(trouble.clone());
    }
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&shop.0)?.flatten().map(|e| e.path()).collect();
    sources.sort();
    if sources.is_empty() {
        return Err(Trouble::Damaged);
    }
    let made = make(&Order { to: to.clone(), sources, making: order.making.clone(), same: Same::Replace, delete_after: false, test: true }, &phase(0.4, 1.0))?;
    if let Some(zone) = names::zone_of(&order.archive) {
        let _ = names::mark(&made.to, zone);
    }
    let bad = taken.bad.into_iter().chain(made.bad).collect();
    Ok(Report { bad, left_out: taken.left_out, copied: taken.copied, password: taken.password, ..made })
}

/// Saves what can be read into a new archive beside the old one.
pub fn repair(archive: &Path, keys: &Keys, talk: &Arc<dyn Talk>) -> Result<Report> {
    if let Some(mended) = super::rar::repair(archive, talk)? {
        return Ok(mended);
    }
    let first = super::open::parts_of(archive).remove(0);
    let ending = super::open::ending(&first);
    let kind = match ending.as_str() {
        "7z" | "001" => Kind::SevenZip,
        "tar" => Kind::Tar,
        _ => Kind::Zip,
    };
    let folder = first.parent().unwrap_or(Path::new(""));
    let to = names::free(&folder.join(format!("{} (repaired).{}", unpack::own_name(&first), kind.ending(true))), Path::exists);
    convert(&Convert { archive: first, to, making: Making { kind, ..Making::default() }.mended(), same: Same::Both, keys: keys.clone(), rescue: true }, talk)
}
