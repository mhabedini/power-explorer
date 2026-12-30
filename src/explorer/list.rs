//! What is in a folder: read, kept up to date, put in order, and searched.

use super::columns::Known;
use super::place::{NETWORK, Place};
use super::{What, device, id_of, name_of};
use crate::media::library::natural;
use crate::search::text::{Query, folded};
use crate::win;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, GetDriveTypeW,
};
use windows::Win32::System::SystemServices::{SFGAO_FLAGS, SFGAO_FOLDER, SFGAO_HIDDEN, SFGAO_STREAM};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{IShellItem2, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, Interface, PCWSTR};

const READ_ONLY: u32 = 1;
const HIDDEN: u32 = 2;
const SYSTEM: u32 = 4;
const FOLDER: u32 = 0x10;
const LINK: u32 = 0x400;
/// Not here but in the cloud: reading it would fetch it.
const FAR: u32 = 0x1000 | 0x40_0000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// When it was changed, in seconds since 1970, or 0.
    pub time: u64,
    /// When it was made and last opened, in the same way.
    pub made: u64,
    pub opened: u64,
    pub hidden: bool,
    pub link: bool,
    pub far: bool,
    /// A folder with a face of its own, such as Documents.
    pub own: bool,
    /// Not a file on a drive.
    pub id: Option<Arc<Vec<u8>>>,
    /// What Windows calls its kind, when it told.
    pub kind: String,
    /// Where it was before it went to the Recycle Bin, or the folder where a search found it.
    pub from: String,
}

impl Entry {
    pub fn what(&self) -> What {
        What { path: self.path.clone(), id: self.id.clone() }
    }

    pub fn ending(&self) -> String {
        if self.dir { String::new() } else { ending(&self.name) }
    }

    /// The name as it is shown. The ends of names may be left out, as in Explorer.
    pub fn shown(&self, endings: bool) -> &str {
        match self.name.rsplit_once('.') {
            Some((stem, end)) if !self.dir && self.id.is_none() && !stem.is_empty() && !end.contains(' ') && (!endings || matches!(end.to_ascii_lowercase().as_str(), "lnk" | "url")) => stem,
            _ => &self.name,
        }
    }
}

pub fn ending(name: &str) -> String {
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

pub fn seconds(ticks: u64) -> u64 {
    (ticks / 10_000_000).saturating_sub(11_644_473_600)
}

/// One file or folder as it is on the drive now.
pub fn entry_of(path: &Path) -> Option<Entry> {
    let about = std::fs::symlink_metadata(path).ok()?;
    Some(made(path.file_name()?.to_string_lossy().into_owned(), path.to_string_lossy().into_owned(), &about))
}

fn made(name: String, path: String, about: &std::fs::Metadata) -> Entry {
    let marks = about.file_attributes();
    let dir = marks & FOLDER != 0;
    Entry {
        name,
        path,
        dir,
        size: if dir { 0 } else { about.file_size() },
        time: seconds(about.last_write_time()),
        made: seconds(about.creation_time()),
        opened: seconds(about.last_access_time()),
        hidden: marks & (HIDDEN | SYSTEM) != 0,
        link: marks & LINK != 0 && marks & FAR == 0,
        far: marks & FAR != 0,
        own: dir && marks & (READ_ONLY | SYSTEM) != 0,
        ..Entry::default()
    }
}

/// Why a folder cannot be shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    Gone,
    NotAllowed,
    /// A drive without a disk, or a computer that does not answer.
    NotReady,
}

impl Trouble {
    fn of(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => Self::Gone,
            std::io::ErrorKind::PermissionDenied => Self::NotAllowed,
            _ => Self::NotReady,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Gone => "This folder is not there any more.",
            Self::NotAllowed => "Windows does not let you see into this folder.",
            Self::NotReady => "This place cannot be reached. The drive may be empty, or the other computer may be off.",
        }
    }
}

// --- Reading ---

#[derive(Debug)]
pub enum News {
    /// All there is.
    All(Vec<Entry>),
    /// The first part of a big folder.
    Some(Vec<Entry>),
    Trouble(Trouble),
}

/// Reads a place on a thread of its own, and again whenever something in it changes.
pub struct Reader {
    news: Receiver<News>,
    stop: Arc<Event>,
}

struct Event(HANDLE);
// An event may be set from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.stop.0) };
    }
}

impl Reader {
    pub fn new(ctx: &egui::Context, place: &Place) -> Option<Self> {
        let stop = Arc::new(Event(unsafe { CreateEventW(None, true, false, None) }.ok()?));
        let (tell, news) = channel();
        let (place, halt, wake) = (place.clone(), stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let tell = |what| {
                // Asked here once for each ending, so that the window finds the names of the kinds known.
                if let News::Some(all) | News::All(all) = &what {
                    all.iter().for_each(|e| drop(kind(e)));
                }
                let told = tell.send(what).is_ok();
                wake.request_repaint();
                told
            };
            match &place {
                Place::Home => {}
                Place::Folder(path) => follow(path, halt.0, tell),
                Place::Shell(path, _) => win::with_shell(|| {
                    let left = || unsafe { WaitForSingleObject(halt.0, 0) } == WAIT_OBJECT_0;
                    match of_shell(path, |part| !left() && tell(News::Some(part))) {
                        Ok(Some(all)) => drop(tell(News::All(all))),
                        Ok(None) => {}
                        Err(_) => drop(tell(News::Trouble(Trouble::NotReady))),
                    }
                }),
            }
        });
        Some(Self { news, stop })
    }

    pub fn news(&self) -> Option<News> {
        // Only the last of several matters.
        self.news.try_iter().last()
    }
}

fn follow(path: &str, stop: HANDLE, tell: impl Fn(News) -> bool) {
    let halted = |wait: Duration| unsafe { WaitForSingleObject(stop, wait.as_millis() as u32) } == WAIT_OBJECT_0;
    // Watching a drive that can be taken out would keep Windows from letting it go. It is looked at
    // from time to time instead.
    let drive = win::wide(&format!("{}\\", &path.get(..2).unwrap_or_default()));
    const REMOVABLE: u32 = 2;
    let watched = unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) } != REMOVABLE;
    let name = win::wide(path);
    let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
    let watch = if watched { unsafe { FindFirstChangeNotificationW(PCWSTR(name.as_ptr()), false, kinds) }.ok() } else { None };
    let mut first = true;
    loop {
        let since = Instant::now();
        let read = read(path, |part| if first { tell(News::Some(part)) } else { !halted(Duration::ZERO) });
        first = false;
        match read {
            Ok(Some(all)) => {
                if !tell(News::All(all)) {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                tell(News::Trouble(Trouble::of(&e)));
                break;
            }
        }
        let took = since.elapsed();
        match watch {
            Some(watch) => {
                if unsafe { WaitForMultipleObjects(&[stop, watch], false, INFINITE) } == WAIT_OBJECT_0 {
                    break;
                }
                // Many changes come together. A big folder is not read over and over.
                if halted((took * 4).clamp(Duration::from_millis(60), Duration::from_secs(3))) {
                    break;
                }
                let _ = unsafe { FindNextChangeNotification(watch) };
            }
            None => {
                let changed = || std::fs::metadata(path).map(|m| m.last_write_time()).ok();
                let before = changed();
                while changed() == before {
                    if halted(Duration::from_secs(2)) {
                        return;
                    }
                }
            }
        }
    }
    if let Some(watch) = watch {
        let _ = unsafe { FindCloseChangeNotification(watch) };
    }
}

/// `None` when `part` wants no more. It gets what there is so far when the reading takes long.
fn read(path: &str, part: impl Fn(Vec<Entry>) -> bool) -> std::io::Result<Option<Vec<Entry>>> {
    let mut all = Vec::new();
    let mut told = Instant::now();
    for (n, one) in std::fs::read_dir(path)?.enumerate() {
        // One that went away meanwhile, or that Windows does not show.
        let Ok(one) = one else { continue };
        let Ok(about) = one.metadata() else { continue };
        all.push(made(one.file_name().to_string_lossy().into_owned(), one.path().to_string_lossy().into_owned(), &about));
        if n % 256 == 255 && told.elapsed() > Duration::from_millis(400) {
            told = Instant::now();
            if !part(all.clone()) {
                return Ok(None);
            }
        }
    }
    Ok(Some(all))
}

fn key(name: &str) -> Option<PROPERTYKEY> {
    let mut key = PROPERTYKEY::default();
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut key) }.ok()?;
    Some(key)
}

/// A place that is no folder of a drive: the Recycle Bin, the network, a phone. A phone needs seconds for some hundred
/// photos, so `part` gets what there is so far, as in [`read`].
pub fn of_shell(path: &str, part: impl Fn(Vec<Entry>) -> bool) -> windows::core::Result<Option<Vec<Entry>>> {
    let keys = ["System.Size", "System.DateModified", "System.ItemTypeText", "System.Recycle.DateDeleted", "System.Recycle.DeletedFrom", "System.DateCreated", "System.DateAccessed"].map(key);
    let bin = path.eq_ignore_ascii_case(super::place::BIN);
    let mut all = Vec::new();
    let mut told = Instant::now();
    unsafe {
        let list = device::list(path)?;
        loop {
            let mut one = [None];
            let mut got = 0;
            if list.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let more: Option<IShellItem2> = item.cast().ok();
            let text = |at: usize| more.as_ref().and_then(|m| super::taken(m.GetString(keys[at].as_ref()?).ok()?)).unwrap_or_default();
            let time = |at: usize| {
                let time = more.as_ref().and_then(|m| m.GetFileTime(keys[at].as_ref()?).ok()).unwrap_or_default();
                seconds((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime))
            };
            let marks = item.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM | SFGAO_HIDDEN).unwrap_or(SFGAO_FLAGS(0));
            let Some(found) = name_of(&item, SIGDN_DESKTOPABSOLUTEPARSING) else { continue };
            let found = device::steady(found);
            let name = name_of(&item, SIGDN_NORMALDISPLAY).unwrap_or_else(|| super::last_name(&found).to_owned());
            // A packed folder is a file for us.
            let dir = marks.contains(SFGAO_FOLDER) && !marks.contains(SFGAO_STREAM);
            let id = id_of(&item);
            if let Some(id) = id.as_ref().filter(|_| dir) {
                device::remember(&found, &name, id);
            }
            all.push(Entry {
                name,
                dir,
                size: more.as_ref().and_then(|m| m.GetUInt64(keys[0].as_ref()?).ok()).unwrap_or(0),
                time: if bin { time(3) } else { time(1) },
                made: time(5),
                opened: time(6),
                hidden: marks.contains(SFGAO_HIDDEN),
                id,
                kind: text(2),
                from: if bin { text(4) } else { String::new() },
                path: found,
                ..Entry::default()
            });
            if told.elapsed() > Duration::from_millis(400) {
                told = Instant::now();
                if !part(all.clone()) {
                    return Ok(None);
                }
            }
        }
    }
    if path.eq_ignore_ascii_case(NETWORK) {
        // Routers and televisions stand there several times.
        all.dedup_by(|a, b| a.path == b.path);
    }
    Ok(Some(all))
}

// --- Finding ---

/// Looks for names in a folder and all below it, with a few threads.
pub struct Finder {
    news: Receiver<Vec<Entry>>,
    stop: Arc<AtomicBool>,
    pub folders: Arc<AtomicUsize>,
    pub done: bool,
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

pub const MOST_FOUND: usize = 20_000;
const SEEKERS: usize = 4;

struct Ways {
    left: Mutex<(VecDeque<String>, usize)>,
    news: Condvar,
}

/// What a name must have: the words, or a pattern with stars.
pub enum Wanted {
    Words(Query),
    Pattern(String),
}

impl Wanted {
    pub fn new(typed: &str) -> Self {
        if typed.contains(['*', '?']) { Self::Pattern(typed.trim().to_lowercase()) } else { Self::Words(Query::new(typed)) }
    }

    pub fn fits(&self, name: &str) -> bool {
        match self {
            Self::Words(query) => query.score(&folded(name)).is_some(),
            Self::Pattern(pattern) => fits(&pattern.chars().collect::<Vec<_>>(), &name.to_lowercase().chars().collect::<Vec<_>>()),
        }
    }
}

/// A star stands for any letters, a question mark for one.
fn fits(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    star = Some((at, from + 1));
                    (p, n) = (at + 1, from + 1);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

impl Finder {
    pub fn new(ctx: &egui::Context, folder: &str, typed: &str, hidden: bool) -> Self {
        let (tell, news) = channel();
        let (stop, folders) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let ways = Arc::new(Ways { left: Mutex::new((VecDeque::from([folder.to_owned()]), 0)), news: Condvar::new() });
        let wanted = Arc::new(Wanted::new(typed));
        let found = Arc::new(AtomicUsize::new(0));
        for _ in 0..SEEKERS {
            let (tell, stop, folders, ways, wanted, found, ctx) = (tell.clone(), stop.clone(), folders.clone(), ways.clone(), wanted.clone(), found.clone(), ctx.clone());
            std::thread::spawn(move || {
                seek(&ways, &wanted, hidden, &stop, &folders, &found, &tell, &ctx);
                drop(tell);
                ctx.request_repaint();
            });
        }
        Self { news, stop, folders, done: false }
    }

    /// What was found since the last time.
    pub fn news(&mut self) -> Vec<Entry> {
        let mut all = Vec::new();
        loop {
            match self.news.try_recv() {
                Ok(some) => all.extend(some),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.done = true;
                    break;
                }
            }
        }
        all
    }
}

#[allow(clippy::too_many_arguments)]
fn seek(ways: &Ways, wanted: &Wanted, hidden: bool, stop: &AtomicBool, folders: &AtomicUsize, found: &AtomicUsize, tell: &Sender<Vec<Entry>>, ctx: &egui::Context) {
    let mut fresh = Vec::new();
    let mut told = Instant::now();
    loop {
        let folder = {
            let mut left = super::lock(&ways.left);
            loop {
                if stop.load(Relaxed) || found.load(Relaxed) >= MOST_FOUND {
                    stop.store(true, Relaxed);
                    ways.news.notify_all();
                    let _ = tell.send(fresh);
                    return;
                }
                if let Some(folder) = left.0.pop_front() {
                    left.1 += 1;
                    break folder;
                }
                // Nobody reads any more, so nothing new can come.
                if left.1 == 0 {
                    ways.news.notify_all();
                    let _ = tell.send(fresh);
                    return;
                }
                left = ways.news.wait_timeout(left, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let mut below = Vec::new();
        for one in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(about) = one.metadata() else { continue };
            let name = one.file_name().to_string_lossy().into_owned();
            let mut entry = made(name, one.path().to_string_lossy().into_owned(), &about);
            if entry.hidden && !hidden {
                continue;
            }
            // Through a link the same files would come twice, or without end.
            if entry.dir && !entry.link {
                below.push(entry.path.clone());
            }
            if wanted.fits(&entry.name) {
                entry.from = folder.clone();
                fresh.push(entry);
                found.fetch_add(1, Relaxed);
            }
        }
        folders.fetch_add(1, Relaxed);
        {
            let mut left = super::lock(&ways.left);
            left.0.extend(below);
            left.1 -= 1;
        }
        ways.news.notify_all();
        if !fresh.is_empty() && told.elapsed() > Duration::from_millis(100) {
            told = Instant::now();
            if tell.send(std::mem::take(&mut fresh)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

// --- Order ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    Name,
    Changed,
    Kind,
    Size,
    From,
    Made,
    Opened,
    Ending,
    Points,
    Length,
    Taken,
    Title,
    Artist,
    Album,
}

impl By {
    /// Only the file itself says it, and not its folder.
    pub fn is_inside(self) -> bool {
        matches!(self, Self::Points | Self::Length | Self::Taken | Self::Title | Self::Artist | Self::Album)
    }

    /// The newest, the biggest and the longest come first when it is chosen.
    pub fn begins_down(self) -> bool {
        matches!(self, Self::Changed | Self::Size | Self::Made | Self::Opened | Self::Points | Self::Length | Self::Taken)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Group {
    None,
    Name,
    Changed,
    Kind,
    Size,
}

/// The places of the entries in the order they are shown, in groups with their names.
pub type Ordered = Vec<(String, Vec<usize>)>;

/// What a file is put in its place by, when that is not in the entry itself.
enum Told {
    Nothing,
    Number(u64),
    Text(String),
}

fn told(entry: &Entry, by: By, known: Option<&Known>) -> Told {
    let number = |n: u64| if n > 0 { Told::Number(n) } else { Told::Nothing };
    let text = |t: &str| if t.trim().is_empty() { Told::Nothing } else { Told::Text(t.to_owned()) };
    match (by, known) {
        (By::Ending, _) => text(&entry.ending()),
        (By::Made, _) => number(entry.made),
        (By::Opened, _) => number(entry.opened),
        (By::Points, Some(k)) => number(k.points.map_or(0, |[w, h]| u64::from(w) * u64::from(h))),
        (By::Length, Some(k)) => number(k.length),
        (By::Taken, Some(k)) => number(k.taken),
        (By::Title, Some(k)) => text(&k.title),
        (By::Artist, Some(k)) => text(&k.artist),
        (By::Album, Some(k)) => text(&k.album),
        _ => Told::Nothing,
    }
}

pub fn order<'a>(all: &[Entry], shown: impl Fn(&Entry) -> bool, known: impl Fn(&Entry) -> Option<&'a Known>, by: By, down: bool, group: Group, now: u64) -> Ordered {
    use std::cmp::Ordering;
    let mut places: Vec<usize> = (0..all.len()).filter(|i| shown(&all[*i])).collect();
    let kinds: Vec<String> = if by == By::Kind { all.iter().map(kind).collect() } else { Vec::new() };
    let of_file = by.is_inside() || matches!(by, By::Made | By::Opened | By::Ending);
    let all_told: Vec<Told> = if of_file { all.iter().map(|e| told(e, by, known(e))).collect() } else { Vec::new() };
    places.sort_by(|a, b| {
        let (x, y) = (&all[*a], &all[*b]);
        let name = || natural(&x.name, &y.name).then_with(|| x.path.cmp(&y.path));
        let order = match by {
            By::Name => name(),
            By::Changed => x.time.cmp(&y.time).then_with(name),
            By::Size => x.size.cmp(&y.size).then_with(name),
            By::Kind => kinds[*a].cmp(&kinds[*b]).then_with(name),
            By::From => natural(&x.from, &y.from).then_with(name),
            _ => {
                let order = match (&all_told[*a], &all_told[*b]) {
                    (Told::Number(x), Told::Number(y)) => x.cmp(y),
                    (Told::Text(x), Told::Text(y)) => natural(x, y),
                    // Those that say nothing are below the others both ways.
                    (Told::Nothing, Told::Nothing) => Ordering::Equal,
                    (one, _) => return y.dir.cmp(&x.dir).then(if matches!(one, Told::Nothing) { Ordering::Greater } else { Ordering::Less }),
                };
                order.then_with(name)
            }
        };
        // Folders first, whatever the order.
        y.dir.cmp(&x.dir).then(if down { order.reverse() } else { order })
    });
    if group == Group::None {
        return vec![(String::new(), places)];
    }
    let mut groups: Vec<((u64, String), Vec<usize>)> = Vec::new();
    for place in places {
        let name = group_of(&all[place], group, now);
        match groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, list)) => list.push(place),
            None => groups.push((name, vec![place])),
        }
    }
    groups.sort_by(|(a, _), (b, _)| a.0.cmp(&b.0).then_with(|| natural(&a.1, &b.1)));
    groups.into_iter().map(|((_, name), list)| (name, list)).collect()
}

/// Its place among the groups, and its name.
fn group_of(entry: &Entry, group: Group, now: u64) -> (u64, String) {
    const DAY: u64 = 86_400;
    match group {
        Group::None => (0, String::new()),
        Group::Name => {
            let first = entry.name.chars().next().map(|c| c.to_uppercase().next().unwrap_or(c)).unwrap_or(' ');
            if first.is_alphabetic() { (1, first.to_string()) } else { (0, "0 to 9 and signs".into()) }
        }
        Group::Changed => {
            let age = now.saturating_sub(entry.time);
            let (at, name) = match () {
                _ if entry.time == 0 => (9, "No date"),
                _ if age < DAY => (0, "In the last day"),
                _ if age < 7 * DAY => (1, "In the last week"),
                _ if age < 31 * DAY => (2, "In the last month"),
                _ if age < 365 * DAY => (3, "In the last year"),
                _ => (4, "Older than a year"),
            };
            (at, name.into())
        }
        Group::Kind => if entry.dir { (0, "Folders".into()) } else { (1, kind(entry)) },
        Group::Size => {
            let (at, name) = match entry.size {
                _ if entry.dir => (0, "Folders"),
                0 => (1, "Empty"),
                1..100_000 => (2, "Small, below 100 KB"),
                100_000..10_000_000 => (3, "Middle, up to 10 MB"),
                10_000_000..1_000_000_000 => (4, "Big, up to 1 GB"),
                _ => (5, "Very big, over 1 GB"),
            };
            (at, name.into())
        }
    }
}

/// What Windows calls files with this ending, such as "Text Document".
pub fn kind(entry: &Entry) -> String {
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW};
    static KNOWN: Mutex<std::collections::BTreeMap<String, String>> = Mutex::new(std::collections::BTreeMap::new());
    if !entry.kind.is_empty() {
        return entry.kind.clone();
    }
    let key = if entry.dir { "/".to_owned() } else { entry.ending() };
    if let Some(name) = super::lock(&KNOWN).get(&key) {
        return name.clone();
    }
    let mut about = SHFILEINFOW::default();
    let name = win::wide(&if entry.dir { "folder".to_owned() } else if key.is_empty() { "a".into() } else { format!("a.{key}") });
    let marks = windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(if entry.dir { FOLDER } else { 0x80 });
    unsafe { SHGetFileInfoW(PCWSTR(name.as_ptr()), marks, Some(&mut about), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let name = win::from_wide(&about.szTypeName);
    super::lock(&KNOWN).insert(key, name.clone());
    name
}

/// For names one after another, for the letters that are typed.
pub fn starts_with(name: &str, typed: &str) -> bool {
    let mut name = name.chars().flat_map(char::to_lowercase);
    typed.chars().flat_map(char::to_lowercase).all(|c| name.next() == Some(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn wait<T>(mut look: impl FnMut() -> Option<T>) -> T {
        let since = Instant::now();
        loop {
            if let Some(found) = look() {
                return found;
            }
            assert!(since.elapsed() < Duration::from_secs(10), "it did not come");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_folder_is_read_and_followed() {
        let folder = Scratch::new("explorer list");
        std::fs::write(folder.join("a.txt"), "hello").unwrap();
        std::fs::create_dir(folder.join("below")).unwrap();
        let place = Place::Folder(folder.to_string_lossy().into_owned());
        let reader = Reader::new(&egui::Context::default(), &place).unwrap();
        let all = |n: usize| wait(|| match reader.news() {
            Some(News::All(all)) if all.len() == n => Some(all),
            _ => None,
        });
        let two = all(2);
        let file = two.iter().find(|e| !e.dir).unwrap();
        assert_eq!((file.name.as_str(), file.size, file.hidden), ("a.txt", 5, false));
        assert!(file.time > 1_600_000_000);
        std::fs::write(folder.join("b.txt"), "").unwrap();
        all(3);
        std::fs::remove_dir(folder.join("below")).unwrap();
        all(2);
        let gone = Reader::new(&egui::Context::default(), &Place::Folder(folder.join("no").to_string_lossy().into_owned())).unwrap();
        assert!(matches!(wait(|| gone.news()), News::Trouble(Trouble::Gone)));
    }

    #[test]
    fn names_are_found_below_a_folder() {
        let folder = Scratch::new("explorer find");
        std::fs::create_dir_all(folder.join(r"one\two\three")).unwrap();
        for name in ["one\\Report 2026.pdf", r"one\two\three\old report.txt", "else.txt"] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        let find = |typed: &str| {
            let mut finder = Finder::new(&egui::Context::default(), &folder.to_string_lossy(), typed, true);
            let mut all = Vec::new();
            wait(|| {
                all.extend(finder.news());
                finder.done.then_some(())
            });
            let mut names: Vec<String> = all.iter().map(|e| e.name.clone()).collect();
            names.sort();
            names
        };
        assert_eq!(find("report"), ["Report 2026.pdf", "old report.txt"]);
        assert_eq!(find("*.txt"), ["else.txt", "old report.txt"]);
        assert_eq!(find("two"), ["two"]);
        assert!(find("nothing").is_empty());
    }

    #[test]
    fn stars_stand_for_anything() {
        let fits = |p: &str, n: &str| Wanted::new(p).fits(n);
        assert!(fits("*.PDF", "a b.pdf") && fits("a?c*", "abcd") && fits("*a*b*", "xxaxxbxx"));
        assert!(!fits("*.pdf", "a.pdf.txt") && !fits("a?c", "ac"));
    }

    #[test]
    fn the_order_and_the_groups() {
        let one = |name: &str, dir, size, time| Entry { name: name.into(), path: name.into(), dir, size, time, ..Entry::default() };
        let all = [one("b10.txt", false, 5, 100), one("b9.txt", false, 9, 50), one("z", true, 0, 0), one("A.txt", false, 0, 1_000_000)];
        let names = |o: &Ordered| o.iter().flat_map(|(_, l)| l.iter().map(|i| all[*i].name.as_str())).collect::<Vec<_>>();
        let sorted = |by, down| names(&order(&all, |_| true, |_| None, by, down, Group::None, 0));
        assert_eq!(sorted(By::Name, false), ["z", "A.txt", "b9.txt", "b10.txt"]);
        assert_eq!(sorted(By::Name, true), ["z", "b10.txt", "b9.txt", "A.txt"]);
        assert_eq!(sorted(By::Size, true), ["z", "b9.txt", "b10.txt", "A.txt"]);
        let groups = order(&all, |e| !e.dir, |_| None, By::Name, false, Group::Changed, 1_000_100);
        assert_eq!(groups.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["In the last day", "In the last month"]);
        assert_eq!(order(&all, |_| true, |_| None, By::Name, false, Group::Kind, 0)[0].0, "Folders");
        let short = Known { length: 5, artist: "b".into(), ..Known::default() };
        let long = Known { length: 9, artist: "A".into(), ..Known::default() };
        let known = |e: &Entry| match e.name.as_str() { "b10.txt" => Some(&short), "A.txt" => Some(&long), _ => None };
        let sorted = |by, down| names(&order(&all, |_| true, known, by, down, Group::None, 0));
        assert_eq!(sorted(By::Length, true), ["z", "A.txt", "b10.txt", "b9.txt"]);
        assert_eq!(sorted(By::Length, false), ["z", "b10.txt", "A.txt", "b9.txt"], "what is not known is always last");
        assert_eq!(sorted(By::Artist, false), ["z", "A.txt", "b10.txt", "b9.txt"]);
    }

    #[test]
    fn ends_of_names_can_be_left_out() {
        let shown = |name: &str, endings| Entry { name: name.into(), ..Entry::default() }.shown(endings).to_owned();
        assert_eq!(shown("a.txt", true), "a.txt");
        assert_eq!(shown("a.txt", false), "a");
        assert_eq!(shown(".git", false), ".git");
        assert_eq!(shown("Word.lnk", true), "Word");
    }
}
