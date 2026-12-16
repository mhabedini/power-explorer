//! Takes files out of an archive, tests them, and tries passwords.

use super::names::{self, clean, long};
use super::open::{Archive, Body};
use super::seven::com::*;
use super::stream::*;
use super::{Answer, Entry, Keys, Link, Question, Result, Same, Talk, Trouble, unlock};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Write};
use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use windows_core::{BSTR, HRESULT, Interface, implement};

// --- What 7-Zip asks while it unpacks ---

/// Who gets the files of an archive.
pub trait Take: Send + Sync {
    /// Where the next file goes. `None` leaves it out.
    fn take(&self, index: u32) -> std::io::Result<Option<Box<dyn Write + Send>>>;
    /// How it ended, by the numbers of [`result`].
    fn taken(&self, index: u32, how: i32);
    fn progress(&self, done: u64, all: u64);
    fn goes_on(&self) -> bool;
}

#[implement(IArchiveExtractCallback, ICryptoGetTextPassword)]
struct Extracting {
    take: Arc<dyn Take>,
    password: Option<String>,
    wrong: Wrong,
    all: AtomicU64,
    /// The file that is worked on, when it is one that was asked for.
    now: Mutex<Option<u32>>,
}

impl IProgress_Impl for Extracting_Impl {
    unsafe fn SetTotal(&self, total: u64) -> HRESULT {
        self.all.store(total, Relaxed);
        if self.take.goes_on() { OK } else { ABORT }
    }

    unsafe fn SetCompleted(&self, done: *const u64) -> HRESULT {
        if !done.is_null() {
            self.take.progress(unsafe { *done }, self.all.load(Relaxed));
        }
        if self.take.goes_on() { OK } else { ABORT }
    }
}

const TO_EXTRACT: i32 = 0;
const TO_TEST: i32 = 1;

impl IArchiveExtractCallback_Impl for Extracting_Impl {
    unsafe fn GetStream(&self, index: u32, stream: *mut Pointer, mode: i32) -> HRESULT {
        unsafe { *stream = std::ptr::null_mut() };
        *lock(&self.now) = None;
        if !self.take.goes_on() {
            return ABORT;
        }
        if mode != TO_EXTRACT && mode != TO_TEST {
            return OK;
        }
        match self.take.take(index) {
            Ok(None) if mode == TO_EXTRACT => OK,
            Ok(to) => {
                *lock(&self.now) = Some(index);
                if let Some(to) = to.filter(|_| mode == TO_EXTRACT) {
                    unsafe { *stream = output_once(to, &self.wrong).into_raw() };
                }
                OK
            }
            Err(e) => {
                lock(&self.wrong).get_or_insert(e);
                ABORT
            }
        }
    }

    unsafe fn PrepareOperation(&self, _: i32) -> HRESULT {
        OK
    }

    unsafe fn SetOperationResult(&self, result: i32) -> HRESULT {
        if let Some(index) = lock(&self.now).take() {
            self.take.taken(index, result);
        }
        if self.take.goes_on() { OK } else { ABORT }
    }
}

impl ICryptoGetTextPassword_Impl for Extracting_Impl {
    unsafe fn CryptoGetTextPassword(&self, password: *mut *const u16) -> HRESULT {
        // An empty one is wrong too, but then 7-Zip says so for each file and goes on with the others.
        unsafe { *password = BSTR::from(self.password.as_deref().unwrap_or_default()).into_raw() };
        OK
    }
}

/// Goes through the files with these numbers, which are in order, or through all.
pub fn extract(archive: &IInArchive, items: Option<&[u32]>, test: bool, password: Option<&str>, take: Arc<dyn Take>, wrong: &Wrong) -> HRESULT {
    let call: IArchiveExtractCallback =
        Extracting { take, password: password.map(str::to_owned), wrong: wrong.clone(), all: AtomicU64::new(0), now: Mutex::new(None) }.into();
    let (list, count) = items.map_or((std::ptr::null(), u32::MAX), |i| (i.as_ptr(), i.len() as u32));
    unsafe { archive.Extract(list, count, test.into(), call.as_raw()) }
}

/// Sends one file through a pipe.
pub fn into_feed(archive: &IInArchive, index: u32, feed: Feed) {
    struct Passing(Arc<Mutex<Option<Feed>>>, AtomicU64);
    struct End(Arc<Mutex<Option<Feed>>>);
    impl Write for End {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).as_mut().ok_or(ErrorKind::BrokenPipe)?.write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Take for Passing {
        fn take(&self, _: u32) -> std::io::Result<Option<Box<dyn Write + Send>>> {
            Ok(Some(Box::new(End(self.0.clone()))))
        }
        fn taken(&self, _: u32, how: i32) {
            self.1.store(how as u64, Relaxed);
        }
        fn progress(&self, _: u64, _: u64) {}
        fn goes_on(&self) -> bool {
            true
        }
    }
    let feed = Arc::new(Mutex::new(Some(feed)));
    let (passing, wrong) = (Arc::new(Passing(feed.clone(), AtomicU64::new(0))), Wrong::default());
    let done = extract(archive, Some(&[index]), false, None, passing.clone(), &wrong);
    let how = passing.1.load(Relaxed) as i32;
    let feed = lock(&feed).take();
    if let Some(feed) = feed {
        feed.end(match how {
            _ if done != OK => Err(lock(&wrong).take().unwrap_or_else(|| Error::other("damaged"))),
            result::OK | result::AFTER_END => Ok(()),
            result::END => Err(ErrorKind::UnexpectedEof.into()),
            _ => Err(Error::other("damaged")),
        });
    }
}

pub fn trouble(how: i32, locked: bool) -> Option<Trouble> {
    match how {
        result::OK | result::AFTER_END => None,
        result::METHOD => Some(Trouble::Method(String::new())),
        result::UNAVAILABLE => Some(Trouble::PartMissing(String::new())),
        result::PASSWORD => Some(Trouble::WrongPassword),
        // A wrong password looks just like damage.
        result::DATA | result::CRC if locked => Some(Trouble::WrongPassword),
        result::END => Some(Trouble::CutOff),
        _ => Some(Trouble::Damaged),
    }
}

/// How the whole went, when 7-Zip gave up in the middle.
fn gave_up(done: HRESULT, wrong: &Wrong, talk: &Arc<dyn Talk>) -> Result<()> {
    if !talk.goes_on() {
        return Err(Trouble::Stopped);
    }
    if let Some(e) = lock(wrong).take() {
        return Err(Trouble::of(&e));
    }
    match done {
        OK => Ok(()),
        NO_MEMORY => Err(Trouble::Windows("There is not enough memory.".into())),
        ABORT => Err(Trouble::Stopped),
        _ => Err(Trouble::Damaged),
    }
}

// --- Passwords ---

/// More than this is not unpacked only to see whether a password is right.
const ENOUGH: u64 = 16 << 20;

/// Finds the password for what is in the archive, when its files have one.
pub fn find_password(archive: &mut Archive, entries: &[Entry], keys: &Keys, talk: &Arc<dyn Talk>) -> Result<()> {
    let Body::Seven(Free(reader)) = archive.body() else { return Ok(()) };
    // Of files that are packed together only the first is quick to reach.
    let mut blocks = HashSet::new();
    let quick = entries.iter().filter(|e| e.locked && !e.dir && e.size != Some(0)).filter(|e| e.block.is_none_or(|b| blocks.insert(b)));
    let Some(probe) = quick.min_by_key(|e| e.size.unwrap_or(u64::MAX)) else { return Ok(()) };
    let keys = Keys { given: archive.password.clone().or_else(|| keys.given.clone()), saved: keys.saved.clone() };

    struct Probe(AtomicU64, Mutex<Option<i32>>, Arc<dyn Talk>);
    struct Count(Arc<Probe>);
    impl Write for Count {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            match self.0.0.fetch_add(data.len() as u64, Relaxed) {
                n if n > ENOUGH => Err(ErrorKind::Interrupted.into()),
                _ => Ok(data.len()),
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct Shared(Arc<Probe>);
    impl Take for Shared {
        fn take(&self, _: u32) -> std::io::Result<Option<Box<dyn Write + Send>>> {
            Ok(Some(Box::new(Count(self.0.clone()))))
        }
        fn taken(&self, _: u32, how: i32) {
            *lock(&self.0.1) = Some(how);
        }
        fn progress(&self, _: u64, _: u64) {}
        fn goes_on(&self) -> bool {
            self.0.2.goes_on()
        }
    }
    let ((), password) = unlock(&archive.path, &keys, talk, |password| {
        let probed = Arc::new(Probe(AtomicU64::new(0), Mutex::new(None), talk.clone()));
        let password = password.ok_or(Trouble::NeedsPassword)?;
        // What counts is what `probed` saw.
        let _ = extract(reader, Some(&[probe.index]), false, Some(password), Arc::new(Shared(probed.clone())), &Wrong::default());
        if !talk.goes_on() {
            return Err(Trouble::Stopped);
        }
        let how = *lock(&probed.1);
        match how {
            _ if probed.0.load(Relaxed) > ENOUGH => Ok(()),
            // Other troubles come up again when the files are really unpacked.
            Some(how) if trouble(how, true) == Some(Trouble::WrongPassword) => Err(Trouble::WrongPassword),
            _ => Ok(()),
        }
    })?;
    archive.password = password;
    Ok(())
}

// --- Unpacking ---

/// What is to be unpacked, and how.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    pub archive: PathBuf,
    pub to: PathBuf,
    /// The numbers of the files, or all.
    pub items: Option<Vec<u32>>,
    /// This folder of the archive is the top. Its own name is left out.
    #[serde(default)]
    pub base: String,
    /// In a folder with the name of the archive, unless everything already is in one.
    #[serde(default)]
    pub own_folder: bool,
    #[serde(default)]
    pub same: Same,
    /// Damaged files stay, for what can still be used of them.
    #[serde(default)]
    pub keep_damaged: bool,
    #[serde(default)]
    pub keys: Keys,
}

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The folder or file to show.
    pub to: PathBuf,
    pub files: u64,
    pub bytes: u64,
    /// Files that did not come out whole.
    pub bad: Vec<(String, Trouble)>,
    /// Links that lead out of the folder, or to a folder.
    pub left_out: Vec<String>,
    /// Names that Windows cannot have, or that led outside.
    pub renamed: u64,
    pub skipped: u64,
    /// Links that became copies.
    pub copied: u64,
    pub password: Option<String>,
}

/// What more than this grows out of an archive is asked about.
const MUCH: u64 = 1 << 30;
const TIMES: u64 = 100;
const MANY: u64 = 200_000;

/// Counts what is really written, as an archive may lie about it.
struct Guard {
    written: AtomicU64,
    most: AtomicU64,
    packed: u64,
    files: AtomicU64,
    talk: Arc<dyn Talk>,
}

impl Guard {
    fn add(&self, bytes: u64) -> std::io::Result<()> {
        let now = self.written.fetch_add(bytes, Relaxed) + bytes;
        if now > self.most.load(Relaxed) {
            let question = Question::Grows { packed: self.packed, bytes: None, files: self.files.load(Relaxed) };
            if self.talk.ask(question) != Answer::Yes {
                return Err(ErrorKind::Interrupted.into());
            }
            self.most.store(u64::MAX, Relaxed);
        }
        Ok(())
    }
}

enum Sink {
    File(Arc<File>, Arc<Guard>),
    /// Where a link leads.
    Text(Arc<Mutex<Vec<u8>>>),
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::File(file, guard) => {
                guard.add(data.len() as u64)?;
                (&**file).write_all(data)?;
            }
            Self::Text(text) => {
                let mut text = lock(text);
                if text.len() < 1 << 15 {
                    text.extend_from_slice(data);
                }
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A file that is being written.
struct Now {
    index: u32,
    /// Where it is written, and where it is to be.
    at: PathBuf,
    to: PathBuf,
    file: Option<Arc<File>>,
    text: Option<Arc<Mutex<Vec<u8>>>>,
}

struct State {
    same: Same,
    now: Option<Now>,
    report: Report,
    /// Folders that are there and are no links.
    folders: HashSet<PathBuf>,
    /// The files of this run in small letters, by their path in the archive and on the drive.
    placed: HashMap<String, PathBuf>,
    made: HashSet<String>,
    links: Vec<(String, Link)>,
    folder_times: Vec<(PathBuf, u64)>,
}

struct Unpacker {
    root: PathBuf,
    base: String,
    entries: HashMap<u32, Entry>,
    zone: Option<u8>,
    keep_damaged: bool,
    guard: Arc<Guard>,
    talk: Arc<dyn Talk>,
    /// For archives in others, how far the outermost was read says more.
    outer: Option<(Meter, u64)>,
    state: Mutex<State>,
}

fn system_time(ticks: u64) -> SystemTime {
    const TO_1970: u64 = 116_444_736_000_000_000;
    let since = |t: u64| Duration::new(t / 10_000_000, (t % 10_000_000) as u32 * 100);
    match ticks.checked_sub(TO_1970) {
        Some(after) => SystemTime::UNIX_EPOCH + since(after),
        None => SystemTime::UNIX_EPOCH.checked_sub(since(TO_1970 - ticks)).unwrap_or(SystemTime::UNIX_EPOCH),
    }
}

pub fn ticks(time: SystemTime) -> u64 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => 116_444_736_000_000_000 + d.as_nanos() as u64 / 100,
        Err(e) => 116_444_736_000_000_000u64.saturating_sub(e.duration().as_nanos() as u64 / 100),
    }
}

fn set_attributes(path: &Path, attributes: u32) {
    use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW};
    let name = crate::win::wide(&path.to_string_lossy());
    let _ = unsafe { SetFileAttributesW(windows::core::PCWSTR(name.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attributes)) };
}

fn small(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

impl Unpacker {
    /// The folder and all above it up to the chosen one. None of them may be a link to elsewhere.
    fn folder(&self, state: &mut State, path: &Path) -> std::io::Result<()> {
        if path == self.root || state.folders.contains(path) {
            return Ok(());
        }
        let Some(above) = path.parent().filter(|p| p.starts_with(&self.root)) else {
            return Err(Error::new(ErrorKind::InvalidInput, "outside of the folder"));
        };
        self.folder(state, above)?;
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_symlink() => return Err(Error::other("A folder on the way is a link to another place.")),
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(Error::other("A file has the name of the folder.")),
            Err(_) => std::fs::create_dir(path)?,
        }
        state.folders.insert(path.to_owned());
        Ok(())
    }

    /// The path of an entry without the folder that is the top.
    fn below<'a>(&self, path: &'a str) -> &'a str {
        let inside = path.get(..self.base.len()).filter(|p| !self.base.is_empty() && *p == self.base).and(path.get(self.base.len()..));
        inside.map_or(path, |p| p.trim_start_matches(['\\', '/']))
    }

    fn begin(&self, index: u32) -> std::io::Result<Option<Sink>> {
        let Some(entry) = self.entries.get(&index) else { return Ok(None) };
        self.talk.at(&entry.path);
        let mut state = lock(&self.state);
        let state = &mut *state;
        let Some((below, changed)) = clean(self.below(&entry.path)) else {
            // The folder itself.
            if !entry.dir {
                state.report.bad.push((entry.path.clone(), Trouble::Windows("It has no name that can be used.".into())));
            }
            return Ok(None);
        };
        state.report.renamed += u64::from(changed);
        let mut to = self.root.join(&below);
        let bad = |state: &mut State, e: Error| {
            let trouble = Trouble::of(&e);
            // A full drive ends it all. The rest may still work.
            if trouble == Trouble::NoRoom {
                return Err(e);
            }
            state.report.bad.push((entry.path.clone(), trouble));
            Ok(None)
        };
        if entry.dir {
            if let Err(e) = self.folder(state, &to) {
                return bad(state, e);
            }
            state.folder_times.extend(entry.time.map(|t| (to, t)));
            return Ok(None);
        }
        if let Some(link) = &entry.link {
            match link {
                // Where it leads is written in the file.
                Link::Soft(to) if to.is_empty() => {}
                link => {
                    state.links.push((entry.path.clone(), link.clone()));
                    return Ok(None);
                }
            }
            let text = Arc::new(Mutex::new(Vec::new()));
            state.now = Some(Now { index, at: PathBuf::new(), to, file: None, text: Some(text.clone()) });
            return Ok(Some(Sink::Text(text)));
        }
        if let Err(e) = to.parent().map_or(Ok(()), |above| self.folder(state, above)) {
            return bad(state, e);
        }
        let mut at = to.clone();
        if state.made.contains(&small(&to)) {
            // Two files of the archive with the same name for Windows.
            to = names::free(&to, |p| state.made.contains(&small(p)) || p.exists());
            at = to.clone();
        } else if let Ok(there) = std::fs::symlink_metadata(&to) {
            if there.is_dir() {
                return bad(state, Error::other("A folder has the name of the file."));
            }
            let mut same = state.same;
            if same == Same::Ask {
                let time = there.modified().map_or(0, ticks);
                let question = Question::Exists { path: names::short(&to), old: (there.len(), time), new: (entry.size, entry.time) };
                match self.talk.ask(question) {
                    Answer::Same(answer, for_all) => {
                        same = answer;
                        if for_all {
                            state.same = answer;
                        }
                    }
                    _ => return Err(ErrorKind::Interrupted.into()),
                }
            }
            match same {
                Same::Replace => {
                    // The old one stays until the new one is whole.
                    let mut name = to.clone().into_os_string();
                    name.push(format!(".unpacking-{}", std::process::id()));
                    at = name.into();
                }
                Same::Both => {
                    to = names::free(&to, |p| state.made.contains(&small(p)) || p.symlink_metadata().is_ok());
                    at = to.clone();
                }
                _ => {
                    state.report.skipped += 1;
                    return Ok(None);
                }
            }
        }
        match File::options().write(true).create_new(true).share_mode(1).open(&at) {
            Ok(file) => {
                let file = Arc::new(file);
                state.made.insert(small(&to));
                state.now = Some(Now { index, at, to, file: Some(file.clone()), text: None });
                self.guard.files.fetch_add(1, Relaxed);
                Ok(Some(Sink::File(file, self.guard.clone())))
            }
            Err(e) => bad(state, e),
        }
    }

    fn finish(&self, index: u32, how: Option<Trouble>) {
        let mut state = lock(&self.state);
        let Some(now) = state.now.take_if(|n| n.index == index) else { return };
        let entry = &self.entries[&index];
        if let Some(text) = now.text {
            let to = String::from_utf8_lossy(&lock(&text)).into_owned();
            state.links.push((entry.path.clone(), Link::Soft(to)));
            return;
        }
        let damaged = how.is_some();
        state.report.bad.extend(how.map(|t| (entry.path.clone(), t)));
        let size = now.file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        if damaged && (!self.keep_damaged || size == 0) {
            drop(now.file);
            let _ = std::fs::remove_file(&now.at);
            state.made.remove(&small(&now.to));
            return;
        }
        let done = (|| {
            if let Some(zone) = self.zone {
                // On a drive without such marks there is nothing to keep.
                let _ = names::mark(&now.at, zone);
            }
            if let (Some(file), Some(time)) = (&now.file, entry.time) {
                let time = system_time(time);
                let _ = file.set_times(std::fs::FileTimes::new().set_modified(time).set_created(time));
            }
            drop(now.file);
            if now.at != now.to {
                set_attributes(&now.to, 0x80);
                std::fs::rename(&now.at, &now.to)?;
            }
            // Read-only, hidden, system. The rest of the number means other things.
            let attributes = entry.attributes & 0x7;
            if attributes != 0 {
                set_attributes(&now.to, attributes | 0x20);
            }
            std::io::Result::Ok(())
        })();
        if let Err(e) = done {
            let _ = std::fs::remove_file(&now.at);
            state.report.bad.push((entry.path.clone(), Trouble::of(&e)));
            return;
        }
        if !damaged {
            state.report.files += 1;
            state.report.bytes += size;
        }
        state.placed.insert(entry.path.replace('/', "\\").to_lowercase(), now.to);
    }

    /// Links to files that came out become copies of them.
    fn links(&self) -> std::io::Result<()> {
        let mut state = lock(&self.state);
        let mut links = std::mem::take(&mut state.links);
        // A link may lead to another one.
        loop {
            let before = links.len();
            let mut left = Vec::new();
            for (path, link) in links {
                let to = match &link {
                    Link::Soft(to) => names::target(&path, to, false),
                    Link::Hard(to) => names::target(&path, to, true),
                };
                let Some(from) = to.and_then(|t| state.placed.get(&t.to_lowercase()).cloned()) else {
                    left.push((path, link));
                    continue;
                };
                let Some((below, _)) = clean(self.below(&path)) else { continue };
                let wanted = self.root.join(below);
                if let Some(above) = wanted.parent()
                    && let Err(e) = self.folder(&mut state, above)
                {
                    state.report.bad.push((path, Trouble::of(&e)));
                    continue;
                }
                if wanted.symlink_metadata().is_ok() && matches!(state.same, Same::Skip) {
                    state.report.skipped += 1;
                    continue;
                }
                let to = names::free(&wanted, |p| p.symlink_metadata().is_ok());
                self.guard.add(from.metadata()?.len())?;
                std::fs::copy(&from, &to)?;
                state.made.insert(small(&to));
                state.placed.insert(path.replace('/', "\\").to_lowercase(), to);
                state.report.copied += 1;
            }
            links = left;
            if links.is_empty() || links.len() == before {
                break;
            }
        }
        state.report.left_out = links.into_iter().map(|(p, _)| p).collect();
        // Writing into a folder changes its time, so that comes last. The deepest first.
        let mut times = std::mem::take(&mut state.folder_times);
        times.sort_by_key(|(p, _)| std::cmp::Reverse(p.components().count()));
        for (path, time) in times {
            const BACKUP: u32 = 0x0200_0000;
            const WRITE_ATTRIBUTES: u32 = 0x100;
            if let Ok(folder) = File::options().access_mode(WRITE_ATTRIBUTES).custom_flags(BACKUP).open(&path) {
                let time = system_time(time);
                let _ = folder.set_times(std::fs::FileTimes::new().set_modified(time).set_created(time));
            }
        }
        Ok(())
    }
}

impl Take for Unpacker {
    fn take(&self, index: u32) -> std::io::Result<Option<Box<dyn Write + Send>>> {
        Ok(self.begin(index)?.map(|s| Box::new(s) as Box<dyn Write + Send>))
    }

    fn taken(&self, index: u32, how: i32) {
        self.finish(index, trouble(how, self.entries.get(&index).is_some_and(|e| e.locked)));
    }

    fn progress(&self, done: u64, all: u64) {
        match &self.outer {
            Some((meter, all)) => self.talk.progress(meter.at(), *all),
            None => self.talk.progress(done, all),
        }
    }

    fn goes_on(&self) -> bool {
        self.talk.goes_on()
    }
}

/// The name for a folder of its own: without `.part1`, `.tar.gz` or `.001`.
pub fn own_name(archive: &Path) -> String {
    let mut name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let cut = |name: &str| name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map(|(s, e)| (s.to_owned(), e.to_lowercase()));
    if let Some((stem, ending)) = cut(&name) {
        name = stem;
        if ending.bytes().all(|b| b.is_ascii_digit())
            && let Some((stem, _)) = cut(&name)
        {
            name = stem;
        }
        if let Some((stem, second)) = cut(&name) {
            let part = second.strip_prefix("part").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if second == "tar" || part {
                name = stem;
            }
        }
    }
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() { "Archive".into() } else { name.to_owned() }
}

/// The one folder that everything is in.
fn only_folder(entries: &[&Entry]) -> Option<String> {
    let mut top: Option<&str> = None;
    for entry in entries {
        let mut parts = entry.path.split(['\\', '/']).filter(|p| !p.is_empty() && *p != ".");
        let first = parts.next()?;
        if parts.next().is_none() && !entry.dir || first == ".." || top.is_some_and(|t| t != first) {
            return None;
        }
        top = Some(first);
    }
    top.map(str::to_owned)
}

pub fn unpack(order: &Order, talk: &Arc<dyn Talk>) -> Result<Report> {
    let mut archive = Archive::open(&order.archive, &order.keys, talk)?;
    let entries = archive.entries()?;
    unpack_opened(&mut archive, entries, order, talk)
}

pub fn unpack_opened(archive: &mut Archive, entries: Vec<Entry>, order: &Order, talk: &Arc<dyn Talk>) -> Result<Report> {
    let wanted: Option<HashSet<u32>> = order.items.as_ref().map(|i| i.iter().copied().collect());
    let chosen: Vec<&Entry> = entries.iter().filter(|e| wanted.as_ref().is_none_or(|w| w.contains(&e.index))).collect();
    find_password(archive, &chosen.iter().map(|e| (*e).clone()).collect::<Vec<_>>(), &order.keys, talk)?;

    let known = if chosen.iter().all(|e| e.dir || e.size.is_some()) { Some(chosen.iter().filter_map(|e| e.size).sum::<u64>()) } else { None };
    // A few files of a large archive are measured by their own size.
    let packed = chosen.iter().filter_map(|e| e.packed).sum::<u64>();
    let packed = if order.items.is_some() && packed > 0 { packed.min(archive.size) } else { archive.size };
    let files = chosen.iter().filter(|e| !e.dir).count() as u64;
    let mut most = MUCH.max(packed.saturating_mul(TIMES));
    if known.unwrap_or(0) > most || files > MANY && packed < files * 64 {
        if talk.ask(Question::Grows { packed, bytes: known, files }) != Answer::Yes {
            return Err(Trouble::Stopped);
        }
        most = known.map_or(u64::MAX, |k| k + k / 50 + (1 << 20));
    }

    let mut root = std::path::absolute(&order.to)?;
    let mut shown = root.clone();
    if order.own_folder {
        match only_folder(&chosen).and_then(|f| clean(&f)) {
            Some((folder, _)) => shown = root.join(folder),
            None => {
                root = root.join(clean(&own_name(&archive.path)).map_or_else(|| "Archive".into(), |(n, _)| n));
                shown = root.clone();
            }
        }
    }
    let new_folder = !root.exists();
    std::fs::create_dir_all(long(&root))?;
    if let (Some(needs), Some(free)) = (known, crate::win::free_space(&root))
        && needs > free
        && talk.ask(Question::Room { needs, free }) != Answer::Yes
    {
        if new_folder {
            let _ = std::fs::remove_dir(&root);
        }
        return Err(Trouble::Stopped);
    }
    let mut items: Vec<u32> = chosen.iter().map(|e| e.index).collect();
    items.sort_unstable();
    let unpacker = Arc::new(Unpacker {
        root: long(&root),
        base: order.base.clone(),
        entries: chosen.into_iter().map(|e| (e.index, e.clone())).collect(),
        zone: names::zone_of(&archive.path),
        keep_damaged: order.keep_damaged,
        guard: Arc::new(Guard { written: AtomicU64::new(0), most: AtomicU64::new(most), packed, files: AtomicU64::new(0), talk: talk.clone() }),
        talk: talk.clone(),
        outer: (archive.layers.len() > 1 || archive.is_single()).then(|| (archive.meter.clone(), archive.size)),
        state: Mutex::new(State {
            same: order.same,
            now: None,
            report: Report::default(),
            folders: HashSet::new(),
            placed: HashMap::new(),
            made: HashSet::new(),
            links: Vec::new(),
            folder_times: Vec::new(),
        }),
    });
    let done = match archive.body() {
        Body::Seven(Free(reader)) => {
            let done = extract(reader, Some(&items), false, archive.password.as_deref(), unpacker.clone(), &archive.wrong);
            gave_up(done, &archive.wrong, talk)
        }
        Body::Own(own) => read_through(archive.read_own(*own)?, &*unpacker),
    };
    // What was in the middle when it broke off is not whole.
    let half = lock(&unpacker.state).now.as_ref().map(|n| n.index);
    if let Some(index) = half {
        unpacker.finish(index, Some(done.clone().err().unwrap_or(Trouble::Damaged)));
    }
    let done = done.and_then(|()| unpacker.links().map_err(|e| Trouble::of(&e)));
    let mut report = std::mem::take(&mut lock(&unpacker.state).report);
    match done {
        // Damage in the middle leaves the files before it whole.
        Err(Trouble::Damaged) if report.files > 0 => {
            if report.bad.is_empty() {
                report.bad.push((String::new(), Trouble::Damaged));
            }
        }
        done => {
            if done.is_err() && new_folder {
                // Only goes when it is empty.
                let _ = std::fs::remove_dir(&root);
            }
            done?;
        }
    }
    report.to = shown;
    report.password = archive.password.clone();
    Ok(report)
}

/// The one file of our own formats.
fn read_through(mut from: Box<dyn Read + Send>, take: &dyn Take) -> Result<()> {
    let to = take.take(0).map_err(|e| Trouble::of(&e))?;
    let mut to = to.unwrap_or_else(|| Box::new(std::io::sink()));
    let mut piece = vec![0; 1 << 18];
    loop {
        if !take.goes_on() {
            return Err(Trouble::Stopped);
        }
        match from.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => to.write_all(&piece[..n]).map_err(|e| Trouble::of(&e))?,
            Err(e) => {
                drop(to);
                take.taken(0, if e.kind() == ErrorKind::UnexpectedEof { result::END } else { result::DATA });
                return Ok(());
            }
        }
        take.progress(0, 0);
    }
    drop(to);
    take.taken(0, result::OK);
    Ok(())
}

// --- Testing ---

/// Goes through the archive without writing. The report says what is damaged.
pub fn test(path: &Path, keys: &Keys, talk: &Arc<dyn Talk>) -> Result<Report> {
    let mut archive = Archive::open(path, keys, talk)?;
    let entries = archive.entries()?;
    find_password(&mut archive, &entries, keys, talk)?;
    let (report, _) = read_all(&archive, &entries, None, talk, &|_| None)?;
    let mut report = report;
    if let Some(trouble) = archive.listing()?.trouble {
        report.bad.push((String::new(), trouble));
    }
    report.to = archive.path.clone();
    report.password = archive.password.clone();
    Ok(report)
}

/// What gets the bytes of a file as they come, as a checksum does.
pub type Reader = Box<dyn FnMut(&[u8]) + Send>;

/// Reads files without writing them. `wants` gives who gets the bytes of one.
pub fn read_all(archive: &Archive, entries: &[Entry], items: Option<&[u32]>, talk: &Arc<dyn Talk>, wants: &(dyn Fn(u32) -> Option<Reader> + Sync)) -> Result<(Report, usize)> {
    struct Reading {
        names: HashMap<u32, (String, bool, u64)>,
        readers: Mutex<HashMap<u32, Reader>>,
        report: Mutex<Report>,
        outer: Option<(Meter, u64)>,
        talk: Arc<dyn Talk>,
        seen: AtomicUsize,
    }
    struct To(Option<Reader>);
    impl Write for To {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if let Some(reader) = &mut self.0 {
                reader(data);
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Take for Reading {
        fn take(&self, index: u32) -> std::io::Result<Option<Box<dyn Write + Send>>> {
            if let Some((name, ..)) = self.names.get(&index) {
                self.talk.at(name);
            }
            Ok(Some(Box::new(To(lock(&self.readers).remove(&index)))))
        }
        fn taken(&self, index: u32, how: i32) {
            self.seen.fetch_add(1, Relaxed);
            let Some((name, locked, size)) = self.names.get(&index) else { return };
            let mut report = lock(&self.report);
            match trouble(how, *locked) {
                None => {
                    report.files += 1;
                    report.bytes += size;
                }
                Some(t) => report.bad.push((name.clone(), t)),
            }
        }
        fn progress(&self, done: u64, all: u64) {
            match &self.outer {
                Some((meter, all)) => self.talk.progress(meter.at(), *all),
                None => self.talk.progress(done, all),
            }
        }
        fn goes_on(&self) -> bool {
            self.talk.goes_on()
        }
    }
    let readers: HashMap<u32, Reader> = entries.iter().filter_map(|e| Some((e.index, wants(e.index)?))).collect();
    let with_readers = !readers.is_empty();
    let reading = Arc::new(Reading {
        names: entries.iter().filter(|e| !e.dir).map(|e| (e.index, (e.path.clone(), e.locked, e.size.unwrap_or(0)))).collect(),
        readers: Mutex::new(readers),
        report: Mutex::default(),
        outer: (archive.layers.len() > 1 || archive.is_single()).then(|| (archive.meter.clone(), archive.size)),
        talk: talk.clone(),
        seen: AtomicUsize::new(0),
    });
    match archive.body() {
        Body::Seven(Free(reader)) => {
            let done = extract(reader, items, !with_readers, archive.password.as_deref(), reading.clone(), &archive.wrong);
            match gave_up(done, &archive.wrong, talk) {
                Err(Trouble::Damaged) => lock(&reading.report).bad.push((String::new(), Trouble::Damaged)),
                done => done?,
            }
        }
        Body::Own(own) => read_through(archive.read_own(*own)?, &*reading)?,
    }
    let report = std::mem::take(&mut *lock(&reading.report));
    Ok((report, reading.seen.load(Relaxed)))
}
