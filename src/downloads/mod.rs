//! The download manager: one list of all that is fetched, for its own page and for the players. The
//! work is done by `web.rs` and `torrent.rs`. This decides what runs when, and remembers it.
//!
//! A thread of its own does everything. The pages give it orders and get a picture of the list, so
//! that a slow drive never holds up the window.

pub mod ended;
mod settings;
pub mod sums;

pub use settings::{Hours, Kind, Settings, Then};
pub use sums::Sum;

use crate::archives;
use crate::media::torrent::{self, Kept, Peer, Pieces, Shelf};
use crate::media::web::{self, Access, Held, Line, Saved, Store, Wish};
use crate::media::{join, links, sites};
use crate::tray::{self, Ask};
use crate::{i18n, places, win};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often the list is looked over.
const TICK: Duration = Duration::from_millis(500);
/// How many seconds of speed are kept.
const PAST: usize = 300;
/// Lines of a log.
const LOG: usize = 80;
/// How long something taken off the list can be put back.
pub const UNDO: Duration = Duration::from_secs(12);
/// How long the user has to stop the computer from being turned off.
pub const WARNING: Duration = Duration::from_secs(60);
/// A connection that was lost is looked for again after this.
const AGAIN: Duration = Duration::from_secs(60);
/// A torrent of which nothing comes looks for people anew after this, and then less and less often.
const STUCK: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 120 });
/// The same after the computer slept, when the connections of before are dead.
const STUCK_AWAKE: Duration = Duration::from_secs(15);
/// The list is looked over all the time. After a gap like this the computer slept.
const SLEPT: Duration = Duration::from_secs(20);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A name for a group: one line that is not too long.
pub fn group_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect::<String>().trim().to_owned()
}

/// A name that Windows allows for a folder.
pub fn folder_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(80).collect();
    let clean = clean.trim_matches([' ', '.']);
    if clean.is_empty() { crate::i18n::tr("New folder") } else { clean.into() }
}

/// The folder of a file is called as the file, without the end that says its kind.
pub fn folder_name_of(file: &str) -> String {
    let stem = file.rsplit_once('.').filter(|(s, end)| !s.is_empty() && (1..=5).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()) && !end.chars().all(|c| c.is_ascii_digit()));
    folder_name(stem.map_or(file, |(s, _)| s))
}

/// One download as it is remembered. What has come of it is known by `web.rs` or `torrent.rs`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Item {
    /// The first link, or the hash of a torrent.
    id: String,
    /// The name of its group, or empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    group: String,
    from_player: bool,
    /// The user wants it to come.
    go: bool,
    /// It has been started, and is on the list of the one that fetches it.
    begun: bool,
    /// It runs whatever the hours and the number at once.
    now: bool,
    added: u64,
    finished: Option<u64>,
    name: String,
    folder: PathBuf,
    size: Option<u64>,
    aside: Option<PathBuf>,
    access: String,
    /// Another link to the same file.
    address: Option<String>,
    /// The link of a torrent whose files are not known before someone is found who has it.
    #[serde(skip_serializing_if = "String::is_empty")]
    magnet: String,
    /// 0 as in the settings.
    connections: usize,
    /// Kilobytes a second, 0 for none.
    limit: u64,
    check: Option<(Sum, String)>,
    right: Option<bool>,
    /// A torrent that is complete is sent to others.
    seeding: bool,
    sent: u64,
    seeded: u64,
    error: Option<String>,
    log: Vec<(u64, String)>,
    /// The language of the subtitles that come with a film from YouTube, or empty.
    titles: String,
}

impl Item {
    /// A torrent of which nothing is known yet but its link.
    fn seeks(&self) -> bool {
        !self.magnet.is_empty() && !self.begun
    }
}

/// What a new download is to be.
#[derive(Clone, Debug, Default)]
pub struct New {
    pub link: String,
    /// Of a torrent that was looked into.
    pub torrent: Option<Arc<Vec<u8>>>,
    pub wanted: Option<Vec<usize>>,
    pub name: String,
    pub folder: PathBuf,
    pub size: Option<u64>,
    pub access: Access,
    pub connections: usize,
    pub limit: u64,
    pub check: Option<(Sum, String)>,
    /// Begins at once, or waits until the user starts it.
    pub start: bool,
    /// The language of the subtitles that come with a film from YouTube, or empty.
    pub titles: String,
    /// Its group in the list, or empty.
    pub group: String,
    /// Where the file lies, when the link does not say it.
    pub address: Option<String>,
}

/// What the pages ask for.
#[derive(Clone, Debug)]
pub enum Order {
    Add(Box<New>),
    Pause(Vec<String>),
    Resume(Vec<String>),
    /// Goes before the queue and its hours.
    Now(Vec<String>),
    PauseAll,
    ResumeAll,
    StopSending(Vec<String>),
    Send(Vec<String>),
    /// With their files, for good. The user was asked.
    Delete(Vec<String>),
    /// Off the list only.
    Remove(Vec<String>),
    Undo,
    /// In the queue, to stand before another, or at the end.
    Move(Vec<String>, Option<String>),
    /// Files of a torrent.
    Wanted(String, Vec<usize>),
    /// The rest of what a player has begun. For a torrent these files.
    Rest(String, Option<Vec<usize>>),
    Address(String, String),
    Access(String, Access),
    Folder(String, PathBuf),
    /// Compares what is here with the torrent.
    Recheck(String),
    StartOver(String),
    Trackers(String, Vec<String>),
    Connections(String, usize),
    Limit(String, u64),
    /// Puts these into a group, or takes them out of theirs when its name is empty.
    Group(Vec<String>, String),
    Check(String, Sum, String),
    MakeTorrent { from: PathBuf, to: PathBuf, trackers: Vec<String> },
    /// What came of work that took its time.
    Made(Box<Result<Kept, String>>),
    Moved(String, PathBuf, Result<(), String>),
    /// The user has read what went wrong.
    Read,
    /// The computer is to stay on.
    Stay,
    Settings(Box<Settings>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum State {
    Starting,
    Downloading,
    /// A torrent that nobody gives at the moment.
    Looking,
    Checking,
    /// The picture and the sound of a film are put together.
    Joining,
    /// To another folder.
    Moving,
    Waiting,
    #[default]
    Paused,
    Finished,
    Uploading,
    Failed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Starting => "Connecting",
            State::Downloading => "Downloading",
            State::Looking => "Looking for people",
            State::Checking => "Checking files",
            State::Joining => "Putting together",
            State::Moving => "Moving",
            State::Waiting => "Waiting",
            State::Paused => "Paused",
            State::Finished => "Finished",
            State::Uploading => "Uploading",
            State::Failed => "Failed",
        }
    }

    pub fn glyph(self) -> char {
        match self {
            State::Starting | State::Looking => '\u{E721}',
            State::Downloading => '\u{E896}',
            State::Checking | State::Joining => '\u{E9D5}',
            State::Moving => '\u{E8DE}',
            State::Waiting => '\u{E823}',
            State::Paused => '\u{E769}',
            State::Finished => '\u{E73E}',
            State::Uploading => '\u{E898}',
            State::Failed => '\u{E783}',
        }
    }

    /// Something comes, or is about to.
    pub fn runs(self) -> bool {
        matches!(self, State::Starting | State::Downloading | State::Looking | State::Checking | State::Joining | State::Moving)
    }
}

/// A line of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub torrent: bool,
    pub from_player: bool,
    pub group: String,
    pub name: String,
    pub folder: PathBuf,
    /// What is opened, once it is complete.
    pub file: Option<PathBuf>,
    /// A film or song that can be played, also while it comes.
    pub plays: Option<String>,
    pub kind: Kind,
    pub state: State,
    pub size: Option<u64>,
    pub have: u64,
    /// 0 to 1.
    pub share: f32,
    pub down: u64,
    pub up: u64,
    pub people: usize,
    /// Seconds.
    pub left: Option<u64>,
    pub sent: u64,
    pub added: u64,
    pub finished: Option<u64>,
    pub error: Option<String>,
    pub done: bool,
    pub stream: bool,
    /// Kilobytes a second.
    pub limit: u64,
    pub connections: usize,
    pub right: Option<bool>,
    /// It is all here, and is put together.
    pub joins: bool,
}

/// More about the one that is chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub id: String,
    pub log: Vec<(u64, String)>,
    /// Bytes a second, down and up, one for each second.
    pub past: Vec<(u64, u64)>,
    pub have: Vec<(u64, u64)>,
    pub lines: Vec<Line>,
    pub parts: bool,
    pub kept: Option<Kept>,
    /// With what each gives and takes a second.
    pub peers: Vec<(Peer, u64, u64)>,
    pub known: usize,
    pub pieces: Option<Pieces>,
    pub trackers: Vec<String>,
    pub address: String,
    pub user: String,
    pub check: Option<(Sum, String)>,
}

/// A picture of all downloads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    pub down: u64,
    pub up: u64,
    pub folder: PathBuf,
    pub free: Option<u64>,
    /// How many were taken off the list and can be put back.
    pub undo: usize,
    /// The computer sleeps or shuts down at this time.
    pub ending: Option<(Then, Instant)>,
    /// The queue rests until its hours come.
    pub resting: bool,
    pub detail: Option<Detail>,
    /// Something that went wrong with an order.
    pub trouble: Option<String>,
    /// A torrent is being made of files.
    pub making: bool,
}

impl View {
    pub fn running(&self) -> usize {
        self.rows.iter().filter(|r| r.state.runs()).count()
    }

    /// The computer is to stay awake. For a torrent that nobody has it may sleep.
    pub fn is_coming(&self) -> bool {
        self.rows.iter().any(|r| r.state.runs() && r.state != State::Looking)
    }

    /// The program is to go on when its window closes.
    pub fn is_busy(&self) -> bool {
        self.rows.iter().any(|r| r.state.runs() || matches!(r.state, State::Waiting | State::Uploading))
    }
}

/// What a start came to.
enum Work {
    Starting,
    File(web::Hold),
    Torrent(#[allow(dead_code)] torrent::Hold),
    Joining,
    /// The files of a torrent are known now. It takes its turn like the others.
    Found,
    Failed(String),
}

/// Notices when nothing of a torrent comes any more.
struct Flow {
    have: u64,
    /// When something came last, or people were looked for anew.
    since: Instant,
    tries: u32,
    /// The computer slept, and nothing came since.
    woke: bool,
}

impl Flow {
    fn new(at: Instant) -> Self {
        Self { have: 0, since: at, tries: 0, woke: false }
    }

    fn wake(&mut self, at: Instant) {
        (self.since, self.tries, self.woke) = (at, 0, true);
    }

    /// Whether it is time to look for people anew.
    fn is_stuck(&mut self, have: u64, speed: u64, people: usize, at: Instant) -> bool {
        if have != self.have || speed > 0 {
            *self = Self { have, ..Self::new(at) };
            return false;
        }
        let patience = match () {
            _ if self.woke => STUCK_AWAKE,
            // Someone who is there may only have others to serve first.
            _ if people > 0 => STUCK * 5 * (1u32 << self.tries.min(2)),
            _ => STUCK * (1u32 << self.tries.min(4)),
        };
        if at.duration_since(self.since) < patience {
            return false;
        }
        (self.since, self.woke) = (at, false);
        self.tries += 1;
        true
    }
}

/// A download that runs. It ends when this is dropped.
struct Run {
    stop: Arc<AtomicBool>,
    work: Arc<Mutex<Work>>,
    /// What the torrent had sent at the last look.
    sent: u64,
    since: Instant,
    flow: Flow,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // What is noted as this goes takes the drive a moment.
        let work = std::mem::replace(&mut *lock(&self.work), Work::Starting);
        drop(work);
    }
}

#[derive(Default)]
struct Inner {
    items: Vec<Item>,
    runs: HashMap<String, Run>,
    past: HashMap<String, VecDeque<(u64, u64)>>,
    /// The last look at who gives and takes: address, down and up.
    peers: (String, Option<Instant>, HashMap<String, (u64, u64)>, Vec<(Peer, u64, u64)>),
    gone: Vec<(usize, Item, Option<Saved>, Option<Kept>)>,
    gone_at: Option<Instant>,
    second: Option<Instant>,
    saved: Option<Instant>,
    dirty: bool,
    /// Something was fetched since the computer was last to be turned off.
    worked: bool,
    ending: Option<(Then, Instant)>,
    again: HashMap<String, Instant>,
    /// Being moved. They must not start meanwhile.
    moving: HashSet<String>,
    /// A torrent is being made.
    making: bool,
    trouble: Option<String>,
    /// The session of torrents is to begin anew by other rules.
    renew: bool,
    speeds: (u64, u64),
    /// The last look at the list, by the clock, which goes on while the computer sleeps.
    looked: Option<SystemTime>,
    /// It slept since then.
    woke: bool,
}

pub struct Manager {
    home: PathBuf,
    web: &'static Store,
    shelf: &'static Shelf,
    inner: Mutex<Inner>,
    settings: Mutex<Arc<Settings>>,
    orders: Mutex<Vec<Order>>,
    signal: Condvar,
    view: Mutex<Arc<View>>,
    watched: Mutex<Option<String>>,
    /// Checksums that were counted, for the thread to take in.
    sums: Mutex<Vec<(String, Option<String>)>>,
}

/// The settings as they were saved last, for a small window that has no downloads of its own.
pub fn settings_on_disk() -> Settings {
    let text = std::fs::read(places::downloads().join("settings.json")).ok();
    let settings = text.and_then(|t| serde_json::from_slice::<Settings>(&t).ok()).unwrap_or_default().mended();
    web::set_way(&settings.proxy, settings.tries);
    settings
}

/// The one of this program. Its thread begins at the first use.
pub fn manager() -> &'static Manager {
    static MANAGER: OnceLock<&'static Manager> = OnceLock::new();
    // The downloads belong to the first window. Another has an empty list that does nothing.
    static NONE: OnceLock<&'static Manager> = OnceLock::new();
    if tray::is_guest() {
        return NONE.get_or_init(|| Manager::new(places::downloads().join("none"), web::store(), torrent::shelf()));
    }
    MANAGER.get_or_init(|| {
        let home = crate::scratch::home("downloads").unwrap_or_else(places::downloads);
        let made = Manager::new(home, web::store(), torrent::shelf());
        std::thread::Builder::new().name("downloads".into()).spawn(move || made.work()).expect("Windows gives threads");
        made
    })
}

fn is_torrent(id: &str) -> bool {
    !links::is_web(id)
}

impl Manager {
    fn new(home: PathBuf, web: &'static Store, shelf: &'static Shelf) -> &'static Self {
        fn read<T: serde::de::DeserializeOwned + Default>(file: PathBuf) -> T {
            std::fs::read(file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
        }
        let settings = read::<Settings>(home.join("settings.json")).mended();
        let inner = Inner { items: read(home.join("list.json")), renew: true, ..Default::default() };
        let made = Box::leak(Box::new(Self {
            home,
            web,
            shelf,
            inner: Mutex::new(inner),
            settings: Mutex::new(Arc::new(settings)),
            orders: Default::default(),
            signal: Condvar::new(),
            view: Default::default(),
            watched: Default::default(),
            sums: Default::default(),
        }));
        made.obey_settings();
        // Looking takes in what the players saved, and starts what waits.
        if !tray::is_guest() {
            made.look();
        }
        made
    }

    // --- For the pages ---

    pub fn order(&self, what: Order) {
        lock(&self.orders).push(what);
        self.signal.notify_all();
    }

    pub fn view(&self) -> Arc<View> {
        lock(&self.view).clone()
    }

    pub fn settings(&self) -> Arc<Settings> {
        lock(&self.settings).clone()
    }

    /// The one whose details are to be in the view.
    pub fn watch(&self, id: Option<&str>) {
        let mut watched = lock(&self.watched);
        if watched.as_deref() != id {
            *watched = id.map(str::to_owned);
            self.signal.notify_all();
        }
    }

    pub fn row(&self, id: &str) -> Option<Row> {
        self.view().rows.iter().find(|r| r.id == id).cloned()
    }

    /// Writes everything down, as the program may end at once.
    pub fn note_all(&self) {
        self.web.note_all();
        self.shelf.note_all();
        self.save(&lock(&self.inner));
    }

    // --- The thread ---

    fn work(&'static self) {
        loop {
            self.look();
            let orders = lock(&self.orders);
            if orders.is_empty() {
                let _ = self.signal.wait_timeout(orders, TICK);
            }
        }
    }

    /// Obeys the orders, looks over the list and starts what is due.
    fn look(&'static self) {
        let orders = std::mem::take(&mut *lock(&self.orders));
        let ordered = !orders.is_empty();
        let mut inner = lock(&self.inner);
        for order in orders {
            self.obey(&mut inner, order);
        }
        let at = SystemTime::now();
        let before = inner.looked.replace(at);
        inner.woke = before.and_then(|b| at.duration_since(b).ok()).is_some_and(|gap| gap > SLEPT);
        self.adopt(&mut inner);
        self.follow(&mut inner);
        self.start(&mut inner);
        self.end(&mut inner);
        if inner.gone_at.is_some_and(|t| t.elapsed() > UNDO) {
            (inner.gone, inner.gone_at) = (Vec::new(), None);
        }
        if inner.dirty && (ordered || inner.saved.is_none_or(|s| s.elapsed() > Duration::from_secs(5))) {
            (inner.dirty, inner.saved) = (false, Some(Instant::now()));
            self.save(&inner);
        }
        let view = Arc::new(self.picture(&mut inner));
        drop(inner);
        let mut old = lock(&self.view);
        if *old != view {
            *old = view;
            drop(old);
            tray::wake();
        }
    }

    fn save(&self, inner: &Inner) {
        if tray::is_guest() {
            return;
        }
        if let Ok(text) = serde_json::to_vec(&inner.items) {
            let _ = places::write_safely(&self.home.join("list.json"), &text);
        }
    }

    fn obey_settings(&self) {
        let settings = self.settings();
        web::set_way(&settings.proxy, settings.tries);
        sites::set_liking(settings.height, &settings.titles);
    }

    fn wish(&self, item: &Item) -> Wish {
        Wish { folder: item.folder.clone(), name: item.name.clone(), aside: item.aside.clone(), access: Access::opened(&item.access), address: item.address.clone(), titles: item.titles.clone() }
    }

    /// Takes up what the players have begun, and lets go of what they deleted.
    fn adopt(&self, inner: &mut Inner) {
        let saved = self.web.saved();
        let kept = self.shelf.torrents();
        let there: HashSet<&str> = saved.iter().map(|s| s.url.as_str()).chain(kept.iter().map(|k| k.hash.as_str())).collect();
        let before = inner.items.len();
        inner.items.retain(|i| !i.begun || there.contains(i.id.as_str()) || inner.runs.contains_key(&i.id));
        inner.dirty |= inner.items.len() != before;
        for item in inner.items.iter_mut().filter(|i| !i.begun && there.contains(i.id.as_str())) {
            item.begun = true;
            inner.dirty = true;
        }
        let known: HashSet<String> = inner.items.iter().map(|i| i.id.clone()).collect();
        let new = saved.iter().map(|s| (s.url.clone(), s.done)).chain(kept.iter().map(|k| (k.hash.clone(), k.come_of_wanted().0 >= k.come_of_wanted().1)));
        for (id, done) in new.filter(|(id, _)| !known.contains(id)) {
            let finished = done.then(now);
            inner.items.insert(0, Item { id, from_player: true, begun: true, added: now(), finished, ..Default::default() });
            inner.dirty = true;
        }
        for (id, what) in web::news() {
            if let Some(item) = inner.items.iter_mut().find(|i| i.id == id) {
                note(item, what);
                inner.dirty = true;
            }
        }
    }

    /// Looks how those that run are doing.
    fn follow(&'static self, inner: &mut Inner) {
        let settings = self.settings();
        let second = inner.second.is_none_or(|s| s.elapsed() >= Duration::from_millis(990));
        if second {
            inner.second = Some(Instant::now());
        }
        let mut ended = Vec::new();
        for item in &mut inner.items {
            // Paused by a player.
            if item.go && links::is_paused(&item.id) {
                (item.go, item.now) = (false, false);
                inner.dirty = true;
            }
            let done = self.is_done(item);
            // A player has begun another film of the torrent. While it is being checked, as after a
            // start of the program, nothing is known yet.
            let checking = is_torrent(&item.id) && self.shelf.state(&item.id).is_some_and(|s| s.checking);
            if !done && !checking && item.begun && item.finished.is_some() {
                (item.finished, item.seeding) = (None, false);
            }
            if done && item.finished.is_none() {
                self.finished(item, &settings);
                inner.worked = true;
                inner.dirty = true;
            }
            let Some(run) = inner.runs.get_mut(&item.id) else { continue };
            let torrent = is_torrent(&item.id);
            let failed = match &*lock(&run.work) {
                Work::Found => {
                    ended.push(item.id.clone());
                    continue;
                }
                Work::Failed(why) => Some(why.clone()),
                Work::File(hold) => {
                    let n = if item.connections > 0 { item.connections } else { settings.connections };
                    hold.set_connections(n);
                    hold.set_limit(item.limit << 10);
                    hold.error()
                }
                Work::Torrent(_) => self.shelf.state(&item.id).and_then(|s| s.error).map(|e| e.lines().next().unwrap_or("").to_owned()),
                _ => None,
            };
            if torrent && let Some(state) = self.shelf.state(&item.id) {
                item.sent += state.sent.saturating_sub(run.sent);
                run.sent = state.sent;
                let at = Instant::now();
                if done || checking {
                    run.flow = Flow::new(at);
                } else {
                    if inner.woke {
                        run.flow.wake(at);
                    }
                    if run.flow.is_stuck(state.have, state.down, state.people, at) {
                        self.shelf.seek_anew(&item.id);
                        note(item, "People are looked for again");
                        inner.dirty = true;
                    }
                }
            }
            if let Some(why) = failed {
                // Without a connection it goes on by itself once there is one again.
                if is_passing(&why) {
                    inner.again.insert(item.id.clone(), Instant::now() + AGAIN);
                } else {
                    item.go = false;
                }
                note(item, why.clone());
                item.error = Some(why);
                ended.push(item.id.clone());
                inner.dirty = true;
                continue;
            }
            if done && item.seeding {
                if second {
                    item.seeded += 1;
                    inner.dirty |= item.seeded.is_multiple_of(30);
                }
                let size = self.size_of(item).unwrap_or(0).max(1);
                let enough = settings.ratio > 0.0 && item.sent as f64 >= settings.ratio as f64 * size as f64
                    || settings.hours > 0 && item.seeded >= settings.hours as u64 * 3600;
                if enough || !settings.seed {
                    item.seeding = false;
                    note(item, "Uploading ended, as set in the settings");
                    inner.dirty = true;
                }
            }
            if !checking && (!item.go && !item.seeding || done && !item.seeding) {
                ended.push(item.id.clone());
            }
        }
        self.drop_runs(inner, ended);
        if second {
            let speeds: Vec<(String, u64, u64)> = inner.items.iter().map(|i| (i.id.clone(), self.speed(i))).map(|(id, (d, u))| (id, d, u)).collect();
            inner.speeds = speeds.iter().fold((0, 0), |all, s| (all.0 + s.1, all.1 + s.2));
            for (id, down, up) in speeds {
                let past = inner.past.entry(id).or_default();
                if past.is_empty() && down == 0 && up == 0 {
                    continue;
                }
                past.push_back((down, up));
                if past.len() > PAST {
                    past.pop_front();
                }
            }
            self.share_limits(inner, &settings);
        }
    }

    /// Dropping writes to the drive, so it is done after the list was looked over.
    fn drop_runs(&self, inner: &mut Inner, ids: Vec<String>) {
        for id in ids {
            inner.runs.remove(&id);
        }
    }

    /// One limit for links and torrents: each half, and what one does not use for the other.
    fn share_limits(&self, inner: &Inner, settings: &Settings) {
        let (down, up) = settings.limits();
        let sum = |torrents: bool| -> (u64, bool) {
            let mut of = inner.items.iter().filter(|i| is_torrent(&i.id) == torrents && (inner.runs.contains_key(&i.id) || links::is_open(&i.id)));
            (of.clone().map(|i| self.speed(i).0).sum(), of.next().is_some())
        };
        let ((web, has_web), (torrents, has_torrents)) = (sum(false), sum(true));
        let part = |own: u64, has_other: bool, other: u64| match () {
            _ if down == 0 || !has_other => down,
            _ if other < down * 9 / 20 => down - other * 11 / 10,
            _ => (down / 2).max(own.min(down / 2)).max(1),
        };
        web::LIMIT.set(part(web, has_torrents, torrents));
        // Only what the user gave to the downloads is sent as fast as it can.
        let own = inner.runs.keys().any(|id| is_torrent(id));
        let up = if own { up } else if up > 0 { up.min(Shelf::FOR_PLAYERS) } else { Shelf::FOR_PLAYERS };
        self.shelf.set_limits(part(torrents, has_web, web), up);
    }

    fn finished(&'static self, item: &mut Item, settings: &Settings) {
        item.finished = Some(now());
        (item.error, item.now) = (None, false);
        note(item, "Finished");
        let torrent = is_torrent(&item.id);
        item.seeding = torrent && item.go && settings.seed;
        let was_wanted = std::mem::take(&mut item.go);
        if let Some((kind, _)) = item.check.clone() {
            self.compare(item.id.clone(), kind);
        }
        if was_wanted {
            let (name, file) = match self.shelf.torrents().into_iter().find(|k| k.hash == item.id) {
                Some(kept) => (kept.name.clone(), kept.folder),
                None => self.web.find(&item.id).map_or_else(|| (item.name.clone(), item.folder.clone()), |s| (s.name, s.file)),
            };
            // One with a checksum waits until that is known to be right.
            if item.check.is_none() {
                archives::arrivals::arrived(file.clone(), torrent);
            }
            if settings.notices {
                ended::add(ended::End { name, file, group: item.group.clone() });
            }
        }
    }

    /// Compares a file with its checksum, beside everything else.
    fn compare(&'static self, id: String, kind: Sum) {
        let Some(file) = self.web.finished(&id) else { return };
        std::thread::spawn(move || {
            let sum = sums::of(&file, kind, |_| true);
            lock(&self.sums).push((id, sum));
            self.signal.notify_all();
        });
    }

    /// Starts what waits, as many as may run at once.
    fn start(&'static self, inner: &mut Inner) {
        for (id, sum) in std::mem::take(&mut *lock(&self.sums)) {
            if let Some(item) = inner.items.iter_mut().find(|i| i.id == id)
                && let Some((_, wanted)) = item.check.clone()
            {
                item.right = Some(sum.as_deref() == Some(wanted.as_str()));
                if item.right == Some(true)
                    && let Some(file) = self.web.finished(&id)
                {
                    archives::arrivals::arrived(file, false);
                }
                note(item, if item.right == Some(true) { "The checksum is right" } else { "The checksum is wrong" });
                inner.dirty = true;
            }
        }
        let settings = self.settings();
        if inner.renew {
            let own = inner.items.iter().any(|i| is_torrent(&i.id) && !i.from_player);
            if self.shelf.set_rules(settings.torrent_rules(own)) {
                let torrents: Vec<String> = inner.runs.keys().filter(|id| is_torrent(id)).cloned().collect();
                self.drop_runs(inner, torrents);
            }
            // Something may still be about to rest. Then it is tried again.
            inner.renew = !self.shelf.renew();
            if inner.renew {
                return;
            }
        }
        let open = !settings.queue.on || settings.queue.hold_now();
        let mut running = 0;
        let mut resting = Vec::new();
        for item in inner.items.iter().filter(|i| inner.runs.contains_key(&i.id) && i.finished.is_none()) {
            if open || item.now {
                running += (!item.now && !item.seeks()) as usize;
            } else {
                resting.push(item.id.clone());
            }
        }
        self.drop_runs(inner, resting);
        let due = |i: &Item| {
            let waits = inner.again.get(&i.id).is_some_and(|t| *t > Instant::now());
            !inner.runs.contains_key(&i.id) && !inner.moving.contains(&i.id) && !waits && (i.go && i.finished.is_none() || i.seeding)
        };
        let mut next = Vec::new();
        for item in inner.items.iter().filter(|i| due(i)) {
            // One that nobody has at the moment holds up no other.
            let free = item.now || item.seeding || open && (item.seeks() || running < settings.at_once);
            if free {
                running += (!item.now && !item.seeding && !item.seeks()) as usize;
                next.push(item.id.clone());
            }
        }
        for id in next {
            inner.again.remove(&id);
            self.run(inner, &id, &settings);
        }
    }

    fn run(&'static self, inner: &mut Inner, id: &str, settings: &Settings) {
        let Some(item) = inner.items.iter_mut().find(|i| i.id == id) else { return };
        item.error = None;
        let (stop, work) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Work::Starting)));
        inner.runs.insert(id.to_owned(), Run { stop: stop.clone(), work: work.clone(), sent: 0, since: Instant::now(), flow: Flow::new(Instant::now()) });
        inner.dirty = true;
        let wish = self.wish(item);
        let connections = if item.connections > 0 { item.connections } else { settings.connections };
        let limits = (item.limit << 10, 0);
        let magnet = item.seeks().then(|| (item.magnet.clone(), item.folder.clone()));
        let id = id.to_owned();
        links::go_on(&id);
        std::thread::spawn(move || {
            if let Some((link, folder)) = magnet {
                let found = self.shelf.wait_for(&link, &stop);
                let mut work = lock(&work);
                // Nothing is kept of one that was taken off the list in the meantime.
                if stop.load(Relaxed) {
                    return;
                }
                *work = match found.and_then(|bytes| self.shelf.keep(&bytes, Some(&folder))) {
                    Ok(kept) => {
                        self.shelf.set_wanted(&kept.hash, (0..kept.parts.len()).collect());
                        Work::Found
                    }
                    Err(why) => Work::Failed(why),
                };
                drop(work);
                return self.signal.notify_all();
            }
            let came = if is_torrent(&id) {
                self.shelf.hold(&id, limits, &stop).map(Work::Torrent)
            } else {
                self.web.hold(&id, connections, &wish, &stop).map(|h| match h {
                    Held::File(hold) => Work::File(hold),
                    Held::Stream => Work::Joining,
                })
            };
            let came = came.unwrap_or_else(Work::Failed);
            let joins = matches!(came, Work::Joining);
            {
                let mut work = lock(&work);
                // Looked at while the other end holds the lock, so that nothing goes on unseen.
                if stop.load(Relaxed) {
                    drop(work);
                    return;
                }
                *work = came;
            }
            self.signal.notify_all();
            if joins {
                self.join(&id, &stop);
                if !stop.load(Relaxed) && self.web.finished(&id).is_none() {
                    *lock(&work) = Work::Failed("The stream could not be saved to its end.".into());
                }
                self.signal.notify_all();
            }
        });
    }

    fn join(&self, id: &str, stop: &Arc<AtomicBool>) {
        for n in 0..5 {
            if n > 0 {
                std::thread::sleep(Duration::from_secs(2));
            }
            if stop.load(Relaxed) || self.web.finished(id).is_some() {
                return;
            }
            if let Some(saved) = self.web.find(id) {
                join::join(&saved, stop, || !stop.load(Relaxed));
            }
        }
    }

    /// When everything is here the computer may sleep or shut down, as the user wished.
    fn end(&self, inner: &mut Inner) {
        let settings = self.settings();
        let waits = inner.items.iter().any(|i| i.go && i.finished.is_none());
        if waits || settings.then == Then::Nothing {
            inner.ending = None;
            return;
        }
        if inner.worked && inner.ending.is_none() {
            inner.ending = Some((settings.then, Instant::now() + WARNING));
            tray::ask(Ask::ShowDownloads);
        }
        if let Some((then, at)) = inner.ending
            && Instant::now() >= at
        {
            (inner.ending, inner.worked) = (None, false);
            self.web.note_all();
            self.shelf.note_all();
            self.save(inner);
            if !cfg!(test) && !places::is_apart() {
                win::rest_computer(then == Then::ShutDown);
            }
        }
    }

    // --- Orders ---

    fn obey(&'static self, inner: &mut Inner, order: Order) {
        inner.dirty = true;
        let set = |inner: &mut Inner, ids: &[String], act: &dyn Fn(&mut Item)| {
            for item in inner.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                act(item);
            }
        };
        match order {
            Order::Add(new) => self.add(inner, *new),
            Order::Pause(ids) => self.pause(inner, &ids),
            Order::Resume(ids) => self.resume(inner, &ids),
            Order::Now(ids) => {
                self.resume(inner, &ids);
                set(inner, &ids, &|i| i.now = i.finished.is_none());
            }
            Order::PauseAll => {
                let ids: Vec<String> = inner.items.iter().filter(|i| i.go || i.seeding || links::is_open(&i.id)).map(|i| i.id.clone()).collect();
                self.pause(inner, &ids);
            }
            Order::ResumeAll => {
                let ids: Vec<String> = inner.items.iter().filter(|i| i.finished.is_none() && !i.from_player).map(|i| i.id.clone()).collect();
                self.resume(inner, &ids);
            }
            Order::StopSending(ids) => {
                set(inner, &ids, &|i| {
                    if std::mem::take(&mut i.seeding) {
                        note(i, "Uploading was stopped");
                    }
                });
            }
            Order::Send(ids) => {
                for id in &ids {
                    links::go_on(id);
                }
                // Asked for by hand, it goes on for as long as if it had just finished.
                set(inner, &ids, &|i| {
                    if is_torrent(&i.id) && i.finished.is_some() {
                        (i.seeding, i.seeded, i.sent) = (true, 0, 0);
                    }
                });
            }
            Order::Delete(ids) => self.delete(inner, ids),
            Order::Remove(ids) => self.remove(inner, &ids),
            Order::Undo => {
                inner.gone_at = None;
                for (at, item, saved, kept) in std::mem::take(&mut inner.gone).into_iter().rev() {
                    if let Some(saved) = saved {
                        self.web.put_back(saved);
                    }
                    if let Some(kept) = kept {
                        self.shelf.put_back(kept);
                    }
                    let at = at.min(inner.items.len());
                    inner.items.insert(at, item);
                }
            }
            Order::Move(ids, before) => {
                let (moved, mut rest): (Vec<Item>, Vec<Item>) = std::mem::take(&mut inner.items).into_iter().partition(|i| ids.contains(&i.id));
                let at = before.and_then(|b| rest.iter().position(|i| i.id == b)).unwrap_or(rest.len());
                rest.splice(at..at, moved);
                inner.items = rest;
            }
            Order::Wanted(id, files) => {
                self.shelf.set_wanted(&id, files);
                set(inner, &[id], &|i| {
                    // There may be more to fetch now.
                    if i.finished.is_some() && !self.is_done(i) {
                        (i.finished, i.go, i.seeding) = (None, true, false);
                    }
                });
            }
            Order::Rest(id, files) => {
                if let (Some(files), Some(kept)) = (files, self.shelf.torrents().into_iter().find(|k| k.hash == id)) {
                    let mut all: HashSet<usize> = kept.chosen().into_iter().filter(|&i| kept.parts[i].have > 0 || kept.wanted.is_some()).collect();
                    all.extend(files);
                    let mut all: Vec<usize> = all.into_iter().collect();
                    all.sort_unstable();
                    self.shelf.set_wanted(&id, all);
                }
                self.adopt(inner);
                self.resume(inner, &[id]);
            }
            Order::Address(id, address) => {
                inner.runs.remove(&id);
                self.web.set_address(&id, &address);
                set(inner, std::slice::from_ref(&id), &|i| i.address = Some(address.clone()));
                self.log(inner, &id, "It goes on from a new address");
                self.resume(inner, &[id]);
            }
            Order::Access(id, access) => {
                inner.runs.remove(&id);
                self.web.set_access(&id, &access);
                let sealed = access.sealed();
                set(inner, std::slice::from_ref(&id), &|i| i.access = sealed.clone());
                self.resume(inner, &[id]);
            }
            Order::Folder(id, folder) => {
                inner.runs.remove(&id);
                inner.moving.insert(id.clone());
                // To another drive this may take minutes.
                std::thread::spawn(move || {
                    let moved = self.web.find(&id).map_or(Ok(()), |_| self.web.move_to(&id, &folder).map(|_| ()));
                    self.order(Order::Moved(id, folder, moved));
                });
            }
            Order::Moved(id, _, Err(why)) => {
                inner.moving.remove(&id);
                inner.trouble = Some(why);
            }
            Order::Moved(id, folder, Ok(())) => {
                inner.moving.remove(&id);
                set(inner, std::slice::from_ref(&id), &|i| (i.folder, i.aside) = (folder.clone(), None));
                self.log(inner, &id, "Moved to another folder");
                if inner.items.iter().any(|i| i.id == id && i.finished.is_none() && i.error.is_some()) {
                    self.resume(inner, &[id]);
                }
            }
            Order::Read => inner.trouble = None,
            Order::Recheck(id) => {
                inner.runs.remove(&id);
                self.shelf.let_go(&id, true);
                self.log(inner, &id, "The files are checked again");
                set(inner, std::slice::from_ref(&id), &|i| (i.finished, i.seeding) = (None, false));
                self.resume(inner, &[id]);
            }
            Order::StartOver(id) => {
                inner.runs.remove(&id);
                self.web.start_over(&id);
                self.log(inner, &id, "Begun anew");
                set(inner, std::slice::from_ref(&id), &|i| (i.finished, i.right) = (None, None));
                self.resume(inner, &[id]);
            }
            Order::Trackers(id, new) => {
                self.shelf.add_trackers(&id, &new);
                set(inner, std::slice::from_ref(&id), &|i| {
                    if i.seeks() {
                        new.iter().for_each(|t| i.magnet.push_str(&format!("&tr={}", links::encoded(t))));
                    }
                });
                // They are asked as it starts.
                inner.runs.remove(&id);
                self.shelf.let_go(&id, false);
                self.log(inner, &id, "The trackers are asked again");
            }
            Order::Group(ids, name) => {
                let name = group_name(&name);
                set(inner, &ids, &|i| i.group.clone_from(&name));
            }
            Order::Connections(id, n) => set(inner, &[id], &|i| i.connections = n),
            Order::Limit(id, limit) => {
                set(inner, std::slice::from_ref(&id), &|i| i.limit = limit);
                if is_torrent(&id) {
                    // The library takes a limit only at the start.
                    inner.runs.remove(&id);
                    self.shelf.let_go(&id, false);
                }
            }
            Order::Check(id, kind, sum) => {
                set(inner, std::slice::from_ref(&id), &|i| (i.check, i.right) = (Some((kind, sum.clone())), None));
                self.compare(id, kind);
            }
            Order::MakeTorrent { from, to, trackers } => {
                inner.making = true;
                std::thread::spawn(move || {
                    let made = self.shelf.make(&from, &to, trackers, &AtomicBool::new(false));
                    self.order(Order::Made(Box::new(made)));
                });
            }
            Order::Made(made) => match *made {
                Ok(kept) => {
                    inner.making = false;
                    inner.items.retain(|i| i.id != kept.hash);
                    let mut item = Item { id: kept.hash, begun: true, added: now(), finished: Some(now()), seeding: true, ..Default::default() };
                    note(&mut item, "Made on this computer");
                    inner.items.insert(0, item);
                    inner.renew = true;
                }
                Err(why) => (inner.making, inner.trouble) = (false, Some(why)),
            },
            Order::Stay => (inner.ending, inner.worked) = (None, false),
            Order::Settings(new) => {
                let new = new.mended();
                if let Ok(text) = serde_json::to_vec_pretty(&new) {
                    let _ = places::write_safely(&self.home.join("settings.json"), &text);
                }
                *lock(&self.settings) = Arc::new(new);
                self.obey_settings();
                inner.renew = true;
            }
        }
    }

    fn log(&self, inner: &mut Inner, id: &str, what: &str) {
        if let Some(item) = inner.items.iter_mut().find(|i| i.id == id) {
            note(item, what);
        }
    }

    fn add(&'static self, inner: &mut Inner, new: New) {
        let settings = self.settings();
        let mut item = Item {
            id: new.link.clone(),
            go: new.start,
            added: now(),
            name: new.name,
            folder: new.folder.clone(),
            size: new.size,
            aside: settings.aside.clone(),
            access: new.access.sealed(),
            connections: new.connections,
            limit: new.limit,
            check: new.check,
            titles: new.titles,
            group: group_name(&new.group),
            address: new.address,
            ..Default::default()
        };
        if let Some(bytes) = &new.torrent {
            let kept = match self.shelf.keep(bytes, Some(&new.folder)) {
                Ok(kept) => kept,
                Err(why) => {
                    inner.trouble = Some(why);
                    return;
                }
            };
            self.shelf.set_wanted(&kept.hash, new.wanted.unwrap_or_else(|| (0..kept.parts.len()).collect()));
            item.id = kept.hash;
            item.begun = true;
        } else if let Some(hash) = crate::media::torrent::hash_in(&new.link).filter(|_| links::is_torrent(&new.link)) {
            (item.id, item.magnet) = (hash, new.link.clone());
            if item.name.is_empty() {
                item.name = links::file_name(&new.link);
            }
        }
        if is_torrent(&item.id) {
            // Others may be let in now, which the players never do.
            inner.renew |= inner.items.iter().all(|i| !is_torrent(&i.id) || i.from_player);
        }
        if new.start {
            links::go_on(&item.id);
        }
        note(&mut item, "Added");
        // It may be there already, from a player or an earlier time.
        if let Some(old) = inner.items.iter_mut().find(|i| i.id == item.id) {
            (old.from_player, old.error) = (false, None);
            if !item.group.is_empty() {
                old.group = item.group;
            }
            old.go |= new.start && old.finished.is_none();
            return;
        }
        // Behind the others that wait, and before what is done.
        let at = inner.items.iter().rposition(|i| i.finished.is_none() && !i.from_player).map_or(0, |n| n + 1);
        inner.items.insert(at, item);
    }

    fn pause(&'static self, inner: &mut Inner, ids: &[String]) {
        for id in ids {
            let had = inner.runs.remove(id).is_some();
            let Some(item) = inner.items.iter_mut().find(|i| i.id == *id) else { continue };
            if had || item.go || item.seeding {
                note(item, "Paused");
            }
            if item.finished.is_none() {
                (item.go, item.now) = (false, false);
                links::pause(id);
            }
            item.seeding = false;
        }
    }

    fn resume(&'static self, inner: &mut Inner, ids: &[String]) {
        for id in ids {
            inner.again.remove(id);
            let Some(item) = inner.items.iter_mut().find(|i| i.id == *id) else { continue };
            if self.is_done(item) {
                continue;
            }
            links::go_on(id);
            (item.go, item.error, item.finished) = (true, None, None);
        }
    }

    fn remove(&'static self, inner: &mut Inner, ids: &[String]) {
        inner.gone.clear();
        for id in ids {
            inner.runs.remove(id);
            links::pause(id);
            let Some(at) = inner.items.iter().position(|i| i.id == *id) else { continue };
            let mut item = inner.items.remove(at);
            (item.go, item.seeding) = (false, false);
            let (saved, kept) = if is_torrent(id) { (None, self.shelf.forget(id)) } else { (self.web.forget(id), None) };
            inner.gone.push((at, item, saved, kept));
        }
        inner.gone_at = Some(Instant::now());
    }

    fn delete(&'static self, inner: &mut Inner, ids: Vec<String>) {
        for id in ids {
            inner.runs.remove(&id);
            links::pause(&id);
            let gone = if is_torrent(&id) { self.shelf.delete(&id) } else { self.web.delete(&id) };
            // Should the same link be opened again.
            links::go_on(&id);
            match gone {
                Ok(()) => inner.items.retain(|i| i.id != id),
                Err(why) => inner.trouble = Some(why),
            }
        }
    }

    // --- The picture ---

    fn is_done(&self, item: &Item) -> bool {
        if is_torrent(&item.id) {
            let kept = self.shelf.kept_by(&item.id);
            // While it is checked again nothing is known.
            let checking = self.shelf.state(&item.id).is_some_and(|s| s.checking);
            kept.is_some_and(|k| {
                let (have, size) = k.come_of_wanted();
                have >= size && !checking
            })
        } else {
            self.web.find(&item.id).is_some_and(|s| s.done)
        }
    }

    fn size_of(&self, item: &Item) -> Option<u64> {
        let size = if is_torrent(&item.id) { self.shelf.kept_by(&item.id).map(|k| k.come_of_wanted().1) } else { self.web.find(&item.id).map(|s| s.size) };
        size.filter(|s| *s > 0).or(item.size)
    }

    fn speed(&self, item: &Item) -> (u64, u64) {
        if is_torrent(&item.id) {
            self.shelf.state(&item.id).map_or((0, 0), |s| (s.down, s.up))
        } else {
            (self.web.progress(&item.id).map_or(0, |p| p.speed), 0)
        }
    }

    fn picture(&'static self, inner: &mut Inner) -> View {
        let settings = self.settings();
        let folder = settings.base();
        let near = folder.ancestors().find(|f| f.exists()).map(Path::to_path_buf);
        let watched = lock(&self.watched).clone();
        let detail = watched.and_then(|id| self.detail(inner, &id));
        View {
            rows: inner.items.iter().map(|i| self.row_of(inner, i)).collect(),
            down: inner.speeds.0,
            up: inner.speeds.1,
            free: near.and_then(|f| win::free_space(&f)).map(|f| f >> 20 << 20),
            folder,
            undo: inner.gone.len(),
            ending: inner.ending,
            resting: settings.queue.on && !settings.queue.hold_now(),
            detail,
            trouble: inner.trouble.clone(),
            making: inner.making,
        }
    }

    fn row_of(&self, inner: &Inner, item: &Item) -> Row {
        let mut row = Row {
            id: item.id.clone(),
            torrent: is_torrent(&item.id),
            from_player: item.from_player,
            group: item.group.clone(),
            name: item.name.clone(),
            folder: item.folder.clone(),
            size: item.size,
            sent: item.sent,
            added: item.added,
            finished: item.finished,
            error: item.error.clone(),
            done: item.finished.is_some(),
            limit: item.limit,
            connections: item.connections,
            right: item.right,
            ..Default::default()
        };
        let run = inner.runs.get(&item.id);
        let mut state = None;
        let mut largest = String::new();
        if let Some(kept) = self.shelf.kept_by(&item.id).filter(|_| row.torrent) {
            state = self.shelf.state(&item.id);
            let (have, size) = kept.come_of_wanted();
            (row.have, row.size) = (have, Some(size));
            let main = (0..kept.parts.len()).max_by_key(|&i| kept.parts[i].size);
            if let Some(main) = main {
                largest = kept.parts[main].path.to_string_lossy().into_owned();
                row.plays = kept.to_play(crate::media::library::is_media).first().cloned();
            }
            row.file = (row.done && kept.parts.len() == 1).then(|| kept.folder.join(&kept.parts[0].path)).or_else(|| row.done.then(|| kept.folder.clone()));
            (row.name, row.folder) = (kept.name, kept.folder);
        } else if let Some(saved) = self.web.find(&item.id) {
            let come = self.web.progress(&item.id);
            row.have = come.map_or(saved.have(), |p| p.have);
            row.size = Some(saved.size).filter(|s| *s > 0).or(row.size);
            row.stream = saved.stream && !saved.done && saved.parts.is_empty();
            row.share = if row.stream { saved.stream_share() } else { saved.share };
            row.folder = saved.file.parent().unwrap_or(Path::new("")).to_owned();
            row.file = saved.done.then(|| saved.file.clone());
            row.joins = self.web.is_joining(&item.id);
            row.name = saved.name;
        }
        if row.name.is_empty() {
            row.name = links::file_name(&item.id);
        }
        if largest.is_empty() {
            largest = row.name.clone();
        }
        row.kind = Kind::of(&largest);
        if !row.torrent && matches!(row.kind, Kind::Video | Kind::Music) {
            row.plays = Some(item.id.clone());
        }
        if !row.stream {
            row.share = if row.done { 1.0 } else { row.size.filter(|s| *s > 0).map_or(0.0, |s| (row.have as f64 / s as f64).min(0.9999) as f32) };
        }
        (row.down, row.up) = self.speed(item);
        // The time left goes by the last half minute, so that it does not jump.
        let past = inner.past.get(&item.id).map(|p| p.iter().rev().take(30).map(|s| s.0).collect::<Vec<_>>()).unwrap_or_default();
        let steady = past.iter().sum::<u64>() / past.len().max(1) as u64;
        row.people = state.as_ref().map_or(0, |s| s.people);
        let open = !item.go && !links::is_paused(&item.id) && links::is_open(&item.id);
        row.state = match () {
            _ if inner.moving.contains(&item.id) => State::Moving,
            _ if state.as_ref().is_some_and(|s| s.checking) && (run.is_some() || open) => State::Checking,
            _ if row.done && item.seeding => State::Uploading,
            _ if row.done => State::Finished,
            _ if row.joins => State::Joining,
            _ if run.is_some() || open => match () {
                _ if row.torrent && row.people == 0 => State::Looking,
                _ if row.torrent || row.down > 0 || open => State::Downloading,
                _ if row.stream || row.have > 0 && run.is_some_and(|r| r.since.elapsed() > Duration::from_secs(3)) => State::Downloading,
                _ => State::Starting,
            },
            _ if item.go && item.error.is_none() => State::Waiting,
            _ if item.error.is_some() => State::Failed,
            _ => State::Paused,
        };
        if row.state == State::Joining {
            row.share = self.web.find(&item.id).map_or(0.0, |s| s.share);
        }
        if row.state == State::Checking
            && let Some(s) = &state
        {
            row.share = (s.have as f64 / s.size.max(1) as f64).min(1.0) as f32;
        }
        if row.state == State::Downloading && steady > 0 {
            row.left = row.size.map(|s| s.saturating_sub(row.have) / steady);
        }
        row
    }

    fn detail(&'static self, inner: &mut Inner, id: &str) -> Option<Detail> {
        let item = inner.items.iter().find(|i| i.id == id)?.clone();
        let mut detail = Detail {
            id: id.to_owned(),
            log: item.log.clone(),
            past: inner.past.get(id).map(|p| p.iter().copied().collect()).unwrap_or_default(),
            check: item.check.clone(),
            address: id.to_owned(),
            ..Default::default()
        };
        if is_torrent(id) {
            detail.kept = self.shelf.kept_by(id);
            detail.pieces = self.shelf.pieces(id);
            detail.trackers = if item.seeks() { links::trackers_in(&item.magnet) } else { self.shelf.trackers(id) };
            detail.known = self.shelf.state(id).map_or(0, |s| s.known);
            // Who gives what a second is seen from one look to the next.
            let (of, at, before, shown) = &mut inner.peers;
            if of != id {
                (*of, *at, *before, *shown) = (id.to_owned(), None, HashMap::new(), Vec::new());
            }
            let gone = at.map(|t| t.elapsed().as_secs_f64());
            if gone.is_none_or(|g| g > 0.95) {
                let peers = self.shelf.peers_of(id);
                let rate = |new: u64, old: u64| gone.map_or(0, |g| (new.saturating_sub(old) as f64 / g) as u64);
                *shown = peers
                    .into_iter()
                    .map(|p| {
                        let old = before.get(&p.address).copied().unwrap_or((p.down, p.up));
                        let (down, up) = (rate(p.down, old.0), rate(p.up, old.1));
                        (p, down, up)
                    })
                    .collect();
                shown.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)).then_with(|| a.0.address.cmp(&b.0.address)));
                *before = shown.iter().map(|p| (p.0.address.clone(), (p.0.down, p.0.up))).collect();
                *at = Some(Instant::now());
            }
            detail.peers = shown.clone();
        } else {
            (detail.have, detail.lines) = self.web.map(id);
            if let Some(saved) = self.web.find(id) {
                if saved.done {
                    detail.have = vec![(0, saved.size)];
                }
                detail.address = saved.address.filter(|_| !sites::is_site(&saved.url)).unwrap_or_else(|| sites::plain(&saved.url).to_owned());
            }
            if let Some(address) = item.address.as_ref().filter(|_| !sites::is_site(&item.id)) {
                detail.address = address.clone();
            }
            detail.user = Access::opened(&item.access).user;
        }
        Some(detail)
    }
}

fn note(item: &mut Item, what: impl Into<String>) {
    let what = what.into();
    // The same again and again says nothing new.
    if let Some(last) = item.log.last_mut().filter(|l| l.1 == what) {
        last.0 = now();
        return;
    }
    item.log.push((now(), what));
    if item.log.len() > LOG {
        item.log.remove(0);
    }
}

/// Whether what went wrong may pass by itself, like a lost connection.
fn is_passing(why: &str) -> bool {
    ["could not be reached", "stopped answering", "connection was lost"].iter().any(|w| why.contains(w))
}

const RUN: &str = r"Microsoft\Windows\CurrentVersion\Run";
static STARTS: Mutex<Option<bool>> = Mutex::new(None);

/// Whether Windows starts the program with the computer. Looked up once, as it is asked often.
pub fn starts_with_windows() -> bool {
    *lock(&STARTS).get_or_insert_with(|| !cfg!(test) && !places::is_apart() && win::own_string(RUN, "Windows Toolbox").is_some())
}

pub fn set_starts_with_windows(on: bool) {
    if places::is_apart() {
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let command = format!("\"{}\" --background", exe.display());
    if win::set_own_string(RUN, "Windows Toolbox", on.then_some(&command)) || !on {
        *lock(&STARTS) = Some(on);
    }
}

/// Takes out what this user's Windows was told. For when the program is removed.
pub fn forget_in_windows() {
    win::set_own_string(RUN, "Windows Toolbox", None);
    crate::browser::forget_in_windows();
}

/// "3.1 MB a second, 2 downloads" for the icon near the clock.
pub fn tip(view: &View) -> String {
    let size = crate::files::size_text;
    let mut text = "Power Explorer".to_owned();
    let n = view.running();
    if n > 0 {
        text += "\n";
        text += &i18n::tr(&if n == 1 { "1 download runs".to_owned() } else { format!("{n} downloads run") });
        text += "\n";
        text += &i18n::tr(&format!("{} a second", size(view.down)));
    }
    if view.up > 0 {
        text += "\n";
        text += &i18n::tr(&format!("Sending {} a second", size(view.up)));
    }
    text
}

#[cfg(test)]
mod tests;
