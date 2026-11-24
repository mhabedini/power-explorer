//! Films, songs and streams from the web, saved to the disk while they play. The part being watched
//! is fetched first and the rest after it, so that in the end the user has the whole file. What is
//! here already is never fetched again. A stream of many pieces has its pieces saved, and joined into
//! one file. Something that has no end, such as a radio station, is only played.
//!
//! The download manager saves any file the same way, over several connections at a time. A file that
//! plays and is downloaded at once is fetched once.

use super::ffmpeg::Body;
use super::{join, links, sites, torrent};
use crate::{places, tray};
use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, COOKIE, ETAG, HeaderName, HeaderValue, IF_RANGE,
    LAST_MODIFIED, RANGE, REFERER, USER_AGENT,
};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Error, ErrorKind, SeekFrom, Write};
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// Bytes gathered before they are written, to spare the drive. The second is for files that are not
/// waited for.
const GATHER: [usize; 2] = [512 << 10, 1 << 20];
/// A stretch smaller than two of these is not shared with another connection.
const LEAST: u64 = 1 << 20;
/// What was gathered is written after this at the latest, so that a slow connection loses little.
const LATEST: Duration = Duration::from_secs(8);
/// How often it is written down what is here.
const NOTE: Duration = Duration::from_secs(30);
/// The size of a file while the site does not tell it.
const UNKNOWN: u64 = u64::MAX / 4;
/// A place this close ahead is waited for rather than asked for anew.
const NEAR: u64 = 2 << 20;
/// Without a byte for this long, a connection is taken for dead.
const SILENCE: Duration = Duration::from_secs(20);
/// Longest wait for a piece in one go, so that a jump is noticed.
const MOMENT: Duration = Duration::from_millis(100);
/// YouTube gives no more than this at a time, and less is asked for while someone watches, so that
/// what comes next is here first.
const STEP: [u64; 2] = [2 << 20, 10 << 20];
/// Connections for a film from such a site that is being watched.
const EAGER: usize = 4;
/// More than this for one file such a site takes amiss.
const PATIENCE: usize = 6;
/// A list of pieces is no larger.
const LIST: usize = 8 << 20;

/// Runs what goes over the network, for links and torrents.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        let made = tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_name("network").enable_all().build();
        made.expect("Windows gives threads")
    })
}

/// How to reach sites, from the settings.
struct Way {
    client: Client,
    proxy: String,
}

static WAY: RwLock<Option<Way>> = RwLock::new(None);
/// How often a connection is tried anew.
static TRIES: AtomicU64 = AtomicU64::new(7);
/// Bytes a second for all files together.
pub static LIMIT: Limit = Limit::new();

pub fn client() -> Client {
    if let Some(way) = &*WAY.read().unwrap_or_else(|e| e.into_inner()) {
        return way.client.clone();
    }
    set_way("", 7);
    WAY.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|w| w.client.clone()).unwrap_or_default()
}

/// `proxy` is an address like "http://host:port" or "socks5://host:port", or empty. False when it
/// makes no sense, and then nothing is changed.
pub fn set_way(proxy: &str, tries: u32) -> bool {
    TRIES.store(tries as u64, Relaxed);
    let mut way = WAY.write().unwrap_or_else(|e| e.into_inner());
    if way.as_ref().is_some_and(|w| w.proxy == proxy) {
        return true;
    }
    let mut new = Client::builder().user_agent("Power Explorer").connect_timeout(Duration::from_secs(15));
    if !proxy.is_empty() {
        let Ok(proxy) = reqwest::Proxy::all(proxy) else { return false };
        // A film that comes from another device of the home has an address on this computer.
        new = new.proxy(proxy.no_proxy(reqwest::NoProxy::from_string("127.0.0.1")));
    }
    let Ok(client) = new.build() else { return false };
    *way = Some(Way { client, proxy: proxy.to_owned() });
    true
}

/// Lets only so many bytes through a second. 0 is no limit.
pub struct Limit {
    rate: AtomicU64,
    /// When it was last filled, and what may still go through.
    left: Mutex<(Option<Instant>, f64)>,
}

impl Limit {
    pub const fn new() -> Self {
        Self { rate: AtomicU64::new(0), left: Mutex::new((None, 0.0)) }
    }

    pub fn set(&self, rate: u64) {
        self.rate.store(rate, Relaxed);
    }

    /// Waits until these bytes are paid for by the time that went by.
    async fn take(&self, bytes: usize) {
        let mut taken = false;
        loop {
            let rate = self.rate.load(Relaxed) as f64;
            if rate == 0.0 {
                return;
            }
            let wait = {
                let mut left = lock(&self.left);
                let now = Instant::now();
                let gone = left.0.map_or(0.0, |t| (now - t).as_secs_f64());
                *left = (Some(now), (left.1 + gone * rate).min(rate / 4.0));
                if !std::mem::replace(&mut taken, true) {
                    left.1 -= bytes as f64;
                }
                -left.1 / rate
            };
            if wait <= 0.0 {
                return;
            }
            tokio::time::sleep(Duration::from_secs_f64(wait).min(MOMENT)).await;
        }
    }
}

/// What a site wants to know before it gives a file. It is kept so that only this user of Windows
/// can read it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Access {
    pub user: String,
    pub password: String,
    /// The page that the link was on.
    pub referer: String,
    pub cookies: String,
    pub agent: String,
}

impl Access {
    pub fn sealed(&self) -> String {
        if *self == Self::default() {
            return String::new();
        }
        serde_json::to_vec(self).ok().and_then(|t| crate::win::seal(&t)).unwrap_or_default()
    }

    pub fn opened(sealed: &str) -> Self {
        crate::win::unseal(sealed).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs until done, or until `stop` says so, which is asked ten times a second. Then the error is empty.
pub async fn unless<T>(stop: impl Fn() -> bool, work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let stopped = async {
        while !stop() {
            tokio::time::sleep(MOMENT).await;
        }
    };
    tokio::select! {
        done = work => done,
        () = stopped => Err(String::new()),
    }
}

/// Stretches of a file that are here, in order and apart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ranges(Vec<(u64, u64)>);

impl Ranges {
    pub fn add(&mut self, from: u64, to: u64) {
        if from >= to {
            return;
        }
        let first = self.0.partition_point(|r| r.1 < from);
        let last = self.0.partition_point(|r| r.0 <= to);
        let new = match self.0.get(first..last) {
            Some([one, ..]) => (one.0.min(from), self.0[last - 1].1.max(to)),
            _ => (from, to),
        };
        self.0.splice(first..last, [new]);
    }

    /// How many bytes are here from a place on.
    pub fn run(&self, at: u64) -> u64 {
        let next = self.0.partition_point(|r| r.1 <= at);
        self.0.get(next).filter(|r| r.0 <= at).map_or(0, |r| r.1 - at)
    }

    /// The first stretch from a place on that is not here.
    pub fn missing(&self, at: u64, size: u64) -> Option<(u64, u64)> {
        let from = at + self.run(at);
        let next = self.0.partition_point(|r| r.0 <= from);
        (from < size).then(|| (from, self.0.get(next).map_or(size, |r| r.0)))
    }

    pub fn total(&self) -> u64 {
        self.0.iter().map(|r| r.1 - r.0).sum()
    }

    pub fn all(&self) -> &[(u64, u64)] {
        &self.0
    }
}

/// Something from the web that is kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub url: String,
    pub name: String,
    /// Where it is once complete. Until then ".part" is added.
    pub file: PathBuf,
    /// Of a stream it is known at the end only.
    pub size: u64,
    #[serde(default)]
    have: Ranges,
    pub done: bool,
    /// Made of many pieces.
    #[serde(default)]
    pub stream: bool,
    /// How much of a stream was joined, 0 to 1.
    #[serde(default)]
    pub share: f32,
    #[serde(default)]
    tag: Option<String>,
    /// Where it is fetched from, when the first link has run out.
    #[serde(default)]
    pub address: Option<String>,
    /// The site did not tell its size.
    #[serde(default)]
    pub open_ended: bool,
    /// Where it lies until it is complete, when that is another folder.
    #[serde(default)]
    aside: Option<PathBuf>,
    #[serde(default)]
    access: String,
    /// The film and its sound, when they come as two files and are put together at the end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Saved>,
    /// The title and the author, for the finished file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<(String, String)>,
}

/// Where a download goes, and how it is fetched.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub folder: PathBuf,
    /// Empty to take the one that the site gives.
    pub name: String,
    /// The folder of files that are not complete.
    pub aside: Option<PathBuf>,
    pub access: Access,
    /// Where it really is, when the link itself has run out.
    pub address: Option<String>,
    /// The language of the subtitles that come with it, or empty.
    pub titles: String,
}

impl Saved {
    pub fn have(&self) -> u64 {
        match () {
            _ if self.done => self.size,
            _ if self.parts.is_empty() => self.have.total(),
            _ => self.parts.iter().map(Saved::have).sum(),
        }
    }

    pub fn part(&self) -> PathBuf {
        if let Some(aside) = &self.aside {
            return aside.clone();
        }
        let mut name = self.file.clone().into_os_string();
        name.push(".part");
        name.into()
    }

    /// Where the pieces of a stream lie until they are joined.
    fn pieces(&self) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".pieces");
        name.into()
    }

    /// Its parts lie elsewhere now.
    fn move_parts(&mut self) {
        let folder = self.pieces();
        for part in &mut self.parts {
            part.file = folder.join(&part.name);
        }
    }
}

/// One of these, or a part of one of them.
fn look_for<'a>(list: &'a [Saved], url: &str) -> Option<&'a Saved> {
    list.iter().find(|s| s.url == url).or_else(|| list.iter().flat_map(|s| &s.parts).find(|s| s.url == url))
}

fn look_for_mut<'a>(list: &'a mut [Saved], url: &str) -> Option<&'a mut Saved> {
    match list.iter().position(|s| s.url == url) {
        Some(i) => list.get_mut(i),
        None => list.iter_mut().flat_map(|s| &mut s.parts).find(|s| s.url == url),
    }
}

/// What a link turned out to be.
pub enum Opened {
    File(Box<dyn Body>),
    /// A film and its sound, which are read side by side.
    Pair(Vec<Box<dyn Body>>),
    /// A list of pieces: its text, its address, and what FFmpeg calls its kind.
    Stream { list: Vec<u8>, url: String, kind: &'static std::ffi::CStr },
}

/// What stands at a link, before anything is saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub name: String,
    pub size: Option<u64>,
    /// The site gives any part, so it can go on after a break and use several connections.
    pub parts: bool,
    pub stream: bool,
    /// It is a page to read, not a file.
    pub page: bool,
}

/// What came of a look at a link.
enum Looked {
    Fetch(Arc<Fetch>),
    Endless(Response),
    Stream { list: Vec<u8>, url: String, kind: &'static std::ffi::CStr },
}

/// What a download is to become.
pub enum Held {
    /// It is fetched for as long as this is kept.
    File(Hold),
    /// To be joined, see `join.rs`.
    Stream,
}

/// Keeps a file coming that nobody plays, or the parts of one.
pub struct Hold {
    store: &'static Store,
    url: String,
    all: Vec<Arc<Fetch>>,
}

impl Hold {
    /// Why it stopped, or `None` while it comes.
    pub fn error(&self) -> Option<String> {
        let own = self.all.iter().find_map(|f| lock(&f.state).error.clone());
        own.or_else(|| lock(&self.store.troubles).get(&self.url).cloned())
    }

    pub fn set_connections(&self, n: usize) {
        for (i, fetch) in self.all.iter().enumerate() {
            // The sound is small.
            let n = if self.all.len() > 1 && i > 0 { 1 } else { (n + 1).saturating_sub(self.all.len()) };
            let n = if fetch.steps { n.min(PATIENCE) } else { n }.max(1);
            let mut state = lock(&fetch.state);
            if state.keep != n {
                state.keep = n;
                drop(state);
                fetch.grow();
            }
        }
    }

    pub fn set_limit(&self, rate: u64) {
        let size: u64 = self.all.iter().map(|f| f.size).sum::<u64>().max(1);
        for fetch in &self.all {
            // Each by its size, so that they come together.
            let part = if self.all.len() > 1 { (rate as f64 * (fetch.size as f64 / size as f64)) as u64 } else { rate };
            fetch.limit.set(if rate > 0 { part.max(1024) } else { 0 });
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        for fetch in &self.all {
            lock(&fetch.state).keep = 0;
            fetch.leave();
        }
    }
}

/// One connection of a download: where it began, is, and ends, and bytes a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: u64,
    pub at: u64,
    pub to: u64,
    pub speed: u64,
}

/// What happened to downloads, for their logs.
static NEWS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn tell(url: &str, what: impl Into<String>) {
    let mut news = lock(&NEWS);
    if news.len() < 1000 {
        news.push((url.to_owned(), what.into()));
    }
}

/// Why the last download stopped, when it was of this link.
pub fn why(url: &str) -> Option<String> {
    lock(&FAULT).as_ref().filter(|f| f.0 == url).map(|f| f.1.clone())
}

static FAULT: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn news() -> Vec<(String, String)> {
    std::mem::take(&mut lock(&NEWS))
}

pub struct Store {
    home: PathBuf,
    list: Mutex<Vec<Saved>>,
    live: Mutex<HashMap<String, Arc<Fetch>>>,
    /// Streams that are being joined.
    joining: Mutex<HashSet<String>>,
    /// Why parts could not be put together.
    troubles: Mutex<HashMap<String, String>>,
    folder: Option<PathBuf>,
}

/// Held while a stream is joined.
pub struct Turn(&'static Store, String);

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&self.0.joining).remove(&self.1);
    }
}

pub fn store() -> &'static Store {
    static STORE: OnceLock<&'static Store> = OnceLock::new();
    // Another window only looks up what was complete.
    static LOOK: OnceLock<&'static Store> = OnceLock::new();
    if tray::is_guest() {
        return LOOK.get_or_init(|| Store::new(places::links(), None));
    }
    STORE.get_or_init(|| {
        let test = crate::scratch::home("test links");
        Store::new(test.clone().unwrap_or_else(places::links), test)
    })
}

/// Why something did not come.
struct Fault {
    why: String,
    /// The site answered, but would not give it.
    refused: bool,
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        fault.why
    }
}

/// An answer to a request for the stretch from a place on, to its end when that is given.
async fn ask(url: &str, access: &Access, range: Option<(u64, Option<u64>)>, tag: Option<&str>) -> Result<Response, Fault> {
    let mut request = client().get(url).header(ACCEPT_ENCODING, "identity");
    match range {
        Some((from, Some(to))) => request = request.header(RANGE, format!("bytes={from}-{}", to.saturating_sub(1))),
        Some((from, None)) => request = request.header(RANGE, format!("bytes={from}-")),
        None => {}
    }
    if let (Some(_), Some(tag)) = (range, tag) {
        request = request.header(IF_RANGE, tag);
    }
    for (name, value) in [(REFERER, &access.referer), (COOKIE, &access.cookies), (USER_AGENT, &access.agent)] {
        if let Some(value) = Some(value).filter(|v| !v.is_empty()).and_then(|v| HeaderValue::from_str(v).ok()) {
            request = request.header(name, value);
        }
    }
    if !access.user.is_empty() {
        request = request.basic_auth(&access.user, Some(&access.password));
    }
    let answer = tokio::time::timeout(SILENCE, request.send()).await;
    let Some(answer) = answer.ok().and_then(Result::ok) else {
        return Err(Fault { why: "The site could not be reached. Check the link and your internet connection.".into(), refused: false });
    };
    let status = answer.status();
    if status.is_success() {
        return Ok(answer);
    }
    let why = match status {
        StatusCode::NOT_FOUND | StatusCode::GONE => "There is nothing at this link any more.".into(),
        StatusCode::UNAUTHORIZED => "The site wants a name and a password for this file.".into(),
        StatusCode::FORBIDDEN => "The site does not give this file. The link may be too old, or need you to sign in.".into(),
        _ => format!("The site answered with an error: {}", status.as_u16()),
    };
    Err(Fault { why, refused: true })
}

/// What tells this version of a file from another: what the site calls it, or else its date.
fn tag_of(answer: &Response) -> Option<String> {
    word(answer, ETAG).filter(|t| !t.starts_with("W/")).or_else(|| word(answer, LAST_MODIFIED))
}

fn word(answer: &Response, name: HeaderName) -> Option<String> {
    Some(answer.headers().get(name)?.to_str().ok()?.to_owned())
}

/// Where an answer begins, and the size of the whole.
fn extent(answer: &Response) -> (u64, Option<u64>) {
    if answer.status() == StatusCode::PARTIAL_CONTENT
        && let Some(range) = word(answer, CONTENT_RANGE)
        && let Some((place, size)) = range.trim_start_matches("bytes").trim().split_once('/')
    {
        return (place.split('-').next().and_then(|n| n.parse().ok()).unwrap_or(0), size.parse().ok());
    }
    (0, word(answer, CONTENT_LENGTH).and_then(|n| n.parse().ok()))
}

/// The address without what may change each time.
fn place_of(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

/// A name that Windows takes for a file, or nothing.
pub fn clean_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(150).collect();
    let clean = clean.trim_matches([' ', '.']);
    // Names that Windows keeps for devices.
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&&*stem)
        || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit());
    if device { format!("_{clean}") } else { clean.to_owned() }
}

/// The name in "Content-Disposition", which sites send with files to save.
fn name_sent(header: &str) -> Option<String> {
    let mut plain = None;
    // A semicolon may stand inside the quotes.
    let mut quoted = false;
    let parts = header.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    for part in parts {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            // Written as `UTF-8''name`, and the better one of the two.
            "filename*" => {
                let coded = value.trim_matches('"').splitn(3, '\'').nth(2)?;
                return Some(links::decoded(coded));
            }
            "filename" => {
                let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value).replace("\\\"", "'");
                plain = Some(if value.contains('%') { links::decoded(&value) } else { value });
            }
            _ => {}
        }
    }
    plain
}

/// Headers are bytes. Many sites write names in them as they are.
fn header_text(answer: &Response, name: HeaderName) -> Option<String> {
    let bytes = answer.headers().get(name)?.as_bytes();
    Some(std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|&b| b as char).collect(), str::to_owned))
}

/// The extension of a kind of file, as the players or Windows know it.
fn end_for(kind: &str) -> Option<String> {
    let kind = kind.split(';').next().unwrap_or("").trim();
    let known = match kind {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/mp2t" => "ts",
        "video/quicktime" => "mov",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/ogg" => "ogg",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "text/html" | "application/xhtml+xml" => "html",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/pdf" => "pdf",
        "" | "application/octet-stream" | "binary/octet-stream" | "application/x-download" | "application/force-download" => return None,
        _ => {
            let place = format!(r"SOFTWARE\Classes\MIME\Database\Content Type\{kind}");
            let end = crate::win::reg_string(&place, "Extension")?;
            let end = end.trim_start_matches('.').to_ascii_lowercase();
            return (!end.is_empty() && end.len() < 8 && end.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(end);
        }
    };
    Some(known.to_owned())
}

/// A name for a film or song from a link and what the site says it is.
fn name_for(url: &str, kind: &str) -> String {
    let clean = clean_name(&links::file_name(url));
    let clean = if clean.is_empty() { "Film".to_owned() } else { clean };
    if super::library::is_media(&clean) {
        return clean;
    }
    let end = end_for(kind).filter(|e| super::library::is_media(&format!("x.{e}"))).unwrap_or_else(|| "mp4".into());
    format!("{clean}.{end}")
}

/// The same for any file. `sent` is the name that the site gave, which goes first.
fn name_of_any(url: &str, kind: &str, sent: Option<String>) -> String {
    let sent = sent.map(|n| clean_name(n.rsplit(['/', '\\']).next().unwrap_or(&n))).filter(|n| !n.is_empty());
    let clean = sent.unwrap_or_else(|| clean_name(&links::file_name(url)));
    let clean = if clean.is_empty() { "Download".to_owned() } else { clean };
    let has_end = Path::new(&clean).extension().is_some_and(|e| e.len() < 10 && e.to_string_lossy().chars().all(|c| c.is_ascii_alphanumeric()));
    // The end of a site's name is none, nor is that of a script which sends the file.
    let site = links::file_name(url) == clean && place_of(url).split("//").nth(1).is_some_and(|r| r.trim_end_matches('/') == clean);
    let script = ["php", "aspx", "asp", "jsp", "cgi", "do"].iter().any(|e| clean.to_ascii_lowercase().ends_with(&format!(".{e}")));
    match end_for(kind) {
        Some(end) if !has_end || site || script => format!("{clean}.{end}"),
        _ => clean,
    }
}

impl Store {
    pub fn new(home: PathBuf, folder: Option<PathBuf>) -> &'static Self {
        let list = Self::listed(&home).unwrap_or_default();
        Box::leak(Box::new(Self { home, list: Mutex::new(list), live: Default::default(), joining: Default::default(), troubles: Default::default(), folder }))
    }

    fn listed(home: &Path) -> Option<Vec<Saved>> {
        std::fs::read_to_string(home.join("links.json")).ok().and_then(|t| serde_json::from_str(&t).ok())
    }

    /// Takes in what the first window wrote since. Only for another window, which writes nothing.
    pub fn look_again(&self) {
        if let Some(list) = Self::listed(&self.home) {
            *lock(&self.list) = list;
        }
    }

    fn save(&self, list: &[Saved]) {
        if tray::is_guest() {
            return;
        }
        if let Ok(text) = serde_json::to_string(list) {
            let _ = places::write_safely(&self.home.join("links.json"), text.as_bytes());
        }
    }

    fn folder(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| torrent::shelf().folder())
    }

    pub fn saved(&self) -> Vec<Saved> {
        lock(&self.list).clone()
    }

    pub fn is_open(&self, url: &str) -> bool {
        lock(&self.joining).contains(url) || !self.coming(url).is_empty() || self.find(url).is_some_and(|s| s.stirs())
    }

    /// All parts are here and are put together.
    pub fn is_joining(&self, url: &str) -> bool {
        lock(&self.joining).contains(url) && self.find(url).is_some_and(|s| !s.parts.is_empty())
    }

    /// What is fetched of it now.
    fn coming(&self, url: &str) -> Vec<Arc<Fetch>> {
        lock(&self.live).iter().filter(|f| f.0 == url || f.1.owner == url).map(|f| f.1.clone()).collect()
    }

    /// The file while it comes, and which parts of it are here.
    pub fn peek(&self, url: &str) -> Option<(File, u64, links::Run)> {
        let mut saved = self.find(url)?;
        if let Some(film) = saved.parts.first() {
            saved = film.clone();
        }
        if saved.done {
            let size = saved.size;
            return Some((File::open(saved.file).ok()?, size, Box::new(move |at| size.saturating_sub(at))));
        }
        let fetch = lock(&self.live).get(&saved.url).cloned()?;
        let file = File::open(saved.part()).ok()?;
        let size = fetch.size;
        Some((file, size, Box::new(move |at| lock(&fetch.state).have.run(at))))
    }

    /// Goes on after a pause.
    pub fn start(&self, url: &str) {
        for fetch in self.coming(url) {
            fetch.start();
        }
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.list).is_empty()
    }

    /// `None` when someone else joins this stream already.
    pub fn take_turn(&'static self, url: &str) -> Option<Turn> {
        lock(&self.joining).insert(url.to_owned()).then(|| Turn(self, url.to_owned()))
    }

    pub fn find(&self, url: &str) -> Option<Saved> {
        look_for(&lock(&self.list), url).cloned()
    }

    /// The link that this file was fetched from, once all of it is here.
    pub fn link_of(&self, file: &Path) -> Option<String> {
        let list = lock(&self.list);
        let saved = list.iter().find(|s| s.done && links::same_place(&s.file, file))?;
        // Another file may have taken its place.
        std::fs::metadata(file).is_ok_and(|m| m.len() == saved.size).then(|| saved.url.clone())
    }

    fn change(&self, url: &str, act: impl FnOnce(&mut Saved)) {
        let mut list = lock(&self.list);
        if let Some(saved) = look_for_mut(&mut list, url) {
            act(saved);
            self.save(&list);
        }
    }

    /// The file, once all of it is here.
    pub fn finished(&self, url: &str) -> Option<PathBuf> {
        let saved = self.find(url).filter(|s| s.done)?;
        std::fs::metadata(&saved.file).is_ok_and(|m| m.len() == saved.size).then_some(saved.file)
    }

    /// How far it has come: bytes here, the whole, and bytes a second. `None` when it is not being fetched.
    pub fn progress(&self, url: &str) -> Option<torrent::Progress> {
        let own = lock(&self.live).get(url).cloned();
        if let Some(fetch) = own {
            let state = lock(&fetch.state);
            let size = if fetch.size == UNKNOWN { 0 } else { fetch.size };
            return Some(torrent::Progress { have: state.come(), size, speed: state.speed.now(), people: 0 });
        }
        if !self.is_open(url) {
            return None;
        }
        let saved = self.find(url).filter(|s| !s.parts.is_empty())?;
        let mut all = torrent::Progress { have: 0, size: saved.size, speed: 0, people: 0 };
        for part in &saved.parts {
            let come = self.progress(&part.url);
            all.have += come.as_ref().map_or(part.have(), |c| c.have);
            all.speed += come.map_or(0, |c| c.speed);
        }
        Some(all)
    }

    /// The stretches that are here, and the connections that fetch the others.
    pub fn map(&self, url: &str) -> (Vec<(u64, u64)>, Vec<Line>) {
        if let Some(saved) = self.find(url).filter(|s| !s.parts.is_empty()) {
            // One behind the other.
            let (mut have, mut lines, mut off) = (Vec::new(), Vec::new(), 0);
            for part in &saved.parts {
                let (here, coming) = if part.done { (vec![(0, part.size)], Vec::new()) } else { self.map(&part.url) };
                have.extend(here.into_iter().map(|h| (h.0 + off, h.1 + off)));
                lines.extend(coming.into_iter().map(|l| Line { from: l.from + off, at: l.at + off, to: l.to + off, speed: l.speed }));
                off += part.size;
            }
            return (have, lines);
        }
        let fetch = lock(&self.live).get(url).cloned();
        let Some(fetch) = fetch else { return (self.find(url).map(|s| s.have.0).unwrap_or_default(), Vec::new()) };
        let state = lock(&fetch.state);
        let lines = state.workers.iter().map(|w| Line { from: w.from, at: w.seen, to: w.to.min(fetch.size), speed: w.speed.now() });
        (state.have.all().to_vec(), lines.collect())
    }

    /// Which parts are here of what is still downloaded. Of a film with its sound, those of the film.
    pub fn stands(&self, url: &str) -> Option<links::Stands> {
        let saved = self.find(url)?;
        let film = saved.parts.first().unwrap_or(&saved);
        if film.done {
            return None;
        }
        if film.stream {
            return Some(links::Stands::Shares(film.pieces_here()));
        }
        let (mut here, _) = self.map(&film.url);
        if here.is_empty() {
            here = film.have.0.clone();
        }
        (film.size > 0 && film.size != UNKNOWN).then_some(links::Stands::Bytes(here, film.size))
    }

    /// Puts something new on the list, under a name that nothing has yet.
    fn keep(&self, url: &str, name: &str, size: u64, stream: bool, tag: Option<String>, wish: Option<&Wish>) -> Result<Saved, String> {
        let folder = wish.map(|w| w.folder.clone()).filter(|f| f.is_absolute()).unwrap_or_else(|| self.folder());
        std::fs::create_dir_all(&folder).map_err(|e| format!("The folder for saved files could not be made: {e}"))?;
        // A stream is there twice for a moment, in pieces and as a whole.
        let size_needed = if stream { size * 2 } else { size };
        if let Some(free) = crate::win::free_space(&folder)
            && free < size_needed + (200 << 20)
        {
            return Err(format!("There is not enough room to save this. It needs {}.", crate::files::size_text(size_needed)));
        }
        let mut list = lock(&self.list);
        list.retain(|s| s.url != url);
        let path = Path::new(name);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let end = path.extension().unwrap_or_default().to_string_lossy().into_owned();
        let saved = (1..)
            .map(|n| {
                let dot = if end.is_empty() { "" } else { "." };
                let name = if n == 1 { name.to_owned() } else { format!("{stem} ({n}){dot}{end}") };
                let aside = wish.and_then(|w| w.aside.as_ref()).filter(|_| !stream).map(|a| a.join(format!("{name}.part")));
                Saved {
                    url: url.into(),
                    file: folder.join(&name),
                    name,
                    size,
                    stream,
                    tag: tag.clone(),
                    aside,
                    access: wish.map(|w| w.access.sealed()).unwrap_or_default(),
                    address: wish.and_then(|w| w.address.clone()),
                    ..Default::default()
                }
            })
            .find(|s| !s.file.exists() && !s.part().exists() && !s.pieces().exists() && list.iter().all(|k| k.file != s.file))
            .ok_or("There is no name left for this file.")?;
        list.insert(0, saved.clone());
        self.save(&list);
        Ok(saved)
    }

    /// Asks the site what is there, and starts to fetch it.
    pub fn open(&'static self, url: &str, stop: &AtomicBool) -> Result<Opened, String> {
        if let Some(file) = self.finished(url).and_then(|f| File::open(f).ok()) {
            return Ok(Opened::File(Box::new(file)));
        }
        if sites::is_youtube(url) {
            return runtime().block_on(unless(|| stop.load(Relaxed), self.open_parts(url)));
        }
        if let Some(fetch) = lock(&self.live).get(url).cloned() {
            // One without a known size is played on its own.
            if fetch.size != UNKNOWN {
                return Ok(Opened::File(Box::new(Reader::new(fetch))));
            }
        }
        Ok(match runtime().block_on(unless(|| stop.load(Relaxed), self.look(url, None)))? {
            Looked::Fetch(fetch) => Opened::File(Box::new(Reader::new(fetch))),
            Looked::Endless(answer) => Opened::File(Box::new(Endless::new(answer))),
            Looked::Stream { list, url, kind } => {
                note_list(&String::from_utf8_lossy(&list), &url);
                Opened::Stream { list, url, kind }
            }
        })
    }

    /// Fetches a file to its end for as long as the answer is kept, over so many connections.
    pub fn hold(&'static self, url: &str, connections: usize, wish: &Wish, stop: &AtomicBool) -> Result<Held, String> {
        let held = |all: Vec<Arc<Fetch>>| {
            let hold = Hold { store: self, url: url.to_owned(), all };
            hold.set_connections(connections);
            hold.all.iter().for_each(Fetch::start);
            Held::File(hold)
        };
        if sites::is_youtube(url) {
            let parts = runtime().block_on(unless(|| stop.load(Relaxed), self.parts(url, Some(wish))))?;
            return match parts {
                Parts::Coming(all) => Ok(held(all)),
                Parts::Stream(_) => Ok(Held::Stream),
                Parts::Live(_) => Err("This is a live broadcast. It can be watched now, and downloaded once it is over.".into()),
            };
        }
        let known = lock(&self.live).get(url).cloned();
        let fetch = match known {
            Some(fetch) => fetch,
            None if self.find(url).is_some_and(|s| s.stream) => return Ok(Held::Stream),
            None => match runtime().block_on(unless(|| stop.load(Relaxed), self.look(url, Some(wish))))? {
                Looked::Fetch(fetch) => fetch,
                Looked::Endless(_) => return Err("The site stopped answering.".into()),
                Looked::Stream { .. } => {
                    self.begin_stream_at(url, url, Some(wish))?;
                    return Ok(Held::Stream);
                }
            },
        };
        Ok(held(vec![fetch]))
    }

    /// Asks what is there, and saves nothing.
    pub fn probe(url: &str, access: &Access, stop: &AtomicBool) -> Result<Found, String> {
        let look = async {
            let answer = ask(url, access, Some((0, None)), None).await?;
            let kind = word(&answer, CONTENT_TYPE).unwrap_or_default().to_ascii_lowercase();
            let sent = header_text(&answer, CONTENT_DISPOSITION).and_then(|h| name_sent(&h));
            let file = header_text(&answer, CONTENT_DISPOSITION).is_some_and(|h| h.trim_start().to_ascii_lowercase().starts_with("attachment"));
            let stream = is_list(&answer, &kind);
            let end = answer.url().as_str().to_owned();
            // The address the site leads to says more than a short link.
            let from = if links::file_name(&end).contains('.') { &end } else { url };
            Ok(Found {
                name: if stream { name_for(&format!("https://x/{}.mkv", links::encoded(&stem_of(url))), "") } else { name_of_any(from, &kind, sent) },
                size: extent(&answer).1.filter(|s| *s > 0 && !stream),
                parts: answer.status() == StatusCode::PARTIAL_CONTENT,
                stream,
                page: kind.starts_with("text/html") && !file,
            })
        };
        runtime().block_on(unless(|| stop.load(Relaxed), look))
    }

    /// `wish` when it is to be saved, whatever it is. Without one it is to be played.
    async fn look(&'static self, url: &str, wish: Option<&Wish>) -> Result<Looked, String> {
        let known = self.find(url);
        let elsewhere = known.as_ref().and_then(|s| s.address.clone()).or_else(|| wish.and_then(|w| w.address.clone()));
        let mut at = elsewhere.unwrap_or_else(|| url.to_owned());
        let sealed = known.as_ref().map(|s| Access::opened(&s.access)).filter(|a| *a != Access::default());
        let mut access = Arc::new(sealed.or_else(|| wish.map(|w| w.access.clone())).unwrap_or_default());
        if sites::is_site(url) {
            match sites::page(url, false).await {
                Ok(page) => at = page.part(url).filter(|p| wish.is_some() || p.film).ok_or("There is no film in this post.")?.address.clone(),
                // Only the browser saw the post, before the program was started anew. What it said holds for days.
                Err(_) if at != url => {}
                Err(why) => return Err(why),
            }
            access = Arc::new(Access { agent: sites::agent(url).into(), ..Default::default() });
        }
        for _ in 0..4 {
            let answer = ask(&at, &access, Some((0, None)), None).await?;
            let kind = word(&answer, CONTENT_TYPE).unwrap_or_default().to_ascii_lowercase();
            if is_list(&answer, &kind) {
                let base = answer.url().to_string();
                let list = whole(answer).await?;
                let text = String::from_utf8_lossy(&list);
                if text.contains("#EXT-X-") {
                    return Ok(Looked::Stream { list, url: base, kind: c"hls" });
                }
                if text.contains("<MPD") {
                    return Ok(Looked::Stream { list, url: base, kind: c"dash" });
                }
                // Only says where the real thing is, as radio stations do.
                let first = text.lines().map(|l| l.trim()).find_map(|l| {
                    let l = if l.to_ascii_lowercase().starts_with("file") { l.split_once('=')?.1 } else { l };
                    links::is_web(l).then(|| l.to_owned())
                });
                at = first.ok_or("This list has nothing in it that can be played.")?;
                continue;
            }
            if wish.is_none() && kind.starts_with("text/html") {
                return Err("This link leads to a web page, not to a film or song. Copy the link of the file itself.".into());
            }
            let (_, size) = extent(&answer);
            let size = match size.filter(|s| *s > 0) {
                Some(size) => size,
                None if wish.is_some() => UNKNOWN,
                None => return Ok(Looked::Endless(answer)),
            };
            return self.fetch(url, &at, size, &kind, answer, access, wish).map(Looked::Fetch);
        }
        Err("This list has nothing in it that can be played.".into())
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch(&'static self, url: &str, at: &str, size: u64, kind: &str, answer: Response, access: Arc<Access>, wish: Option<&Wish>) -> Result<Arc<Fetch>, String> {
        let ranges = answer.status() == StatusCode::PARTIAL_CONTENT && size != UNKNOWN;
        let tag = tag_of(&answer);
        let sent = header_text(&answer, CONTENT_DISPOSITION).and_then(|h| name_sent(&h));
        let end = answer.url().as_str().to_owned();
        drop(answer);
        // The same file may have come under this link, or under one that differs in what sites change.
        let same = |s: &Saved| !s.stream && !s.done && (s.size == size || s.open_ended && size == UNKNOWN) && (s.tag.is_none() || tag.is_none() || s.tag == tag);
        let known = {
            let mut list = lock(&self.list);
            let i = list.iter().position(|s| s.url == url && same(s));
            let i = i.or_else(|| list.iter().position(|s| place_of(&s.url) == place_of(url) && s.tag.is_some() && s.tag == tag && same(s)));
            i.map(|i| {
                list[i].url = url.to_owned();
                list[i].clone()
            })
        };
        let old = known.is_none().then(|| self.find(url)).flatten();
        if let Some(old) = old.filter(|o| !o.done) {
            // The site has another file there now. What is here of the old one is not thrown away
            // without the user, who chose it for the downloads.
            if wish.is_some() && old.have() > 0 && old.size > 0 {
                return Err("The site has another file at this link now.".into());
            }
            let _ = std::fs::remove_file(old.part());
        }
        let known_size = if size == UNKNOWN { 0 } else { size };
        let mut saved = match known {
            Some(saved) => saved,
            None => {
                let from = if links::file_name(&end).contains('.') { &end } else { at };
                let name = match wish {
                    None if sites::is_site(url) => sites::file_name(url),
                    None => name_for(at, kind),
                    Some(w) if !clean_name(&w.name).is_empty() => clean_name(&w.name),
                    Some(_) if sites::is_site(url) => sites::file_name(url),
                    Some(_) => name_of_any(from, kind, sent),
                };
                let saved = self.keep(url, &name, known_size, false, tag.clone(), wish)?;
                self.change(url, |s| s.open_ended = size == UNKNOWN);
                saved
            }
        };
        if !ranges {
            saved.have = Ranges::default();
        }
        saved.tag = saved.tag.or(tag);
        self.begin(saved, url, at, size, ranges, access)
    }

    /// Opens the part file and gets ready to fetch what is missing of it. `owner` is what the user
    /// knows it by.
    fn begin(&'static self, mut saved: Saved, owner: &str, at: &str, size: u64, ranges: bool, access: Arc<Access>) -> Result<Arc<Fetch>, String> {
        let known_size = if size == UNKNOWN { 0 } else { size };
        let part = saved.part();
        if let Some(folder) = part.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("The folder for saved files could not be made: {e}"))?;
        }
        if !std::fs::metadata(&part).is_ok_and(|m| m.len() == size) {
            saved.have = Ranges::default();
        }
        let bad = |e: Error| format!("The file could not be saved: {e}");
        let file = File::options().read(true).write(true).create(true).truncate(false).open(&part).map_err(bad)?;
        // Without this Windows would first fill everything before a far place with zeros.
        let _ = crate::win::make_sparse(&file);
        file.set_len(known_size).map_err(bad)?;
        let fetch = Arc::new(Fetch {
            store: self,
            steps: sites::is_youtube(owner),
            url: saved.url.clone(),
            owner: owner.to_owned(),
            at: Mutex::new(at.to_owned()),
            renewed: Default::default(),
            file,
            size,
            ranges,
            tag: saved.tag,
            access,
            limit: Limit::new(),
            paused: links::pause_flag(owner),
            state: Mutex::new(Fetching { have: saved.have, most: usize::MAX, ..Default::default() }),
            changed: Condvar::new(),
        });
        lock(&self.live).insert(saved.url, fetch.clone());
        Ok(fetch)
    }

    // --- A film and its sound in two files ---

    async fn open_parts(&'static self, url: &str) -> Result<Opened, String> {
        match self.parts(url, None).await? {
            Parts::Live(address) | Parts::Stream(address) => {
                let access = Access { agent: sites::agent(url).into(), ..Default::default() };
                let get = async |address: &str| {
                    let answer = ask(address, &access, None, None).await?;
                    let base = answer.url().to_string();
                    Ok::<_, String>((String::from_utf8_lossy(&whole(answer).await?).into_owned(), base))
                };
                let (list, base) = get(&address).await?;
                let (list, base) = match sites::sound_list(&list).filter(|_| sites::wants_sound(url)) {
                    Some(sound) => get(&sound).await?,
                    None => (sites::one_quality(&list, url), base),
                };
                note_list(&list, &base);
                Ok(Opened::Stream { list: list.into_bytes(), url: base, kind: c"hls" })
            }
            Parts::Coming(all) => {
                let saved = self.find(url).ok_or("There is nothing at this link any more.")?;
                let body = |part: &Saved| -> Option<Box<dyn Body>> {
                    match all.iter().find(|f| f.url == part.url) {
                        Some(fetch) => Some(Box::new(Reader::new(fetch.clone()))),
                        None if saved.done => None,
                        None => Some(Box::new(File::open(&part.file).ok()?)),
                    }
                };
                match saved.parts.iter().map(body).collect::<Option<Vec<_>>>() {
                    Some(bodies) if !bodies.is_empty() => Ok(Opened::Pair(bodies)),
                    // It was put together just now.
                    _ => Ok(Opened::File(Box::new(File::open(&saved.file).map_err(|_| "The files of this download are gone. Start it anew.")?))),
                }
            }
        }
    }

    /// Gets the parts of a film ready that are not here yet. Asks the site where they are when that
    /// is not known, or no longer true.
    async fn parts(&'static self, url: &str, wish: Option<&Wish>) -> Result<Parts, String> {
        /// Two that want the same film must not both put it on the list.
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = ONE.lock().await;
        let mut known = self.find(url).filter(|s| !s.done);
        if let Some(saved) = known.as_ref().filter(|s| s.parts.iter().any(|p| p.done && !p.file.exists())) {
            // Someone deleted a part.
            let gone: Vec<String> = saved.parts.iter().filter(|p| !p.file.exists()).map(|p| p.url.clone()).collect();
            gone.iter().for_each(|p| self.change(p, |s| (s.done, s.have) = (false, Ranges::default())));
            known = self.find(url);
        }
        let live = |part: &Saved| lock(&self.live).get(&part.url).cloned();
        if let Some(saved) = &known
            && !saved.parts.is_empty()
            && saved.parts.iter().all(|p| p.done || live(p).is_some())
        {
            let all: Vec<_> = saved.parts.iter().filter_map(live).collect();
            if all.is_empty() {
                self.put_together(url);
            }
            return Ok(Parts::Coming(all));
        }
        let page = sites::page(url, false).await?;
        if let Some(address) = &page.live {
            return Ok(Parts::Live(address.clone()));
        }
        let begun = known.as_ref().is_some_and(|s| s.stream && s.parts.is_empty());
        if let Some(address) = page.stream.as_ref().filter(|_| page.cut || begun) {
            if !begun {
                let named = wish.map(|w| web_name(&w.name, &page.name_for(url))).filter(|n| !n.is_empty()).unwrap_or_else(|| page.name_for(url));
                let saved = match known {
                    Some(old) => {
                        // Its files are not given to their end.
                        let _ = std::fs::remove_dir_all(old.pieces());
                        self.change(url, |s| s.parts.clear());
                        old
                    }
                    None => self.keep(url, &named, 0, true, None, wish)?,
                };
                self.change(url, |s| (s.size, s.notes) = (0, notes_of(&page)));
                bring_titles(&saved, &page, url, wish);
            }
            if let Some(saved) = self.find(url) {
                let _ = std::fs::create_dir_all(saved.pieces());
            }
            return Ok(Parts::Stream(address.clone()));
        }
        let word = url.split_once('#').map_or("", |u| u.1);
        let files = page.files_for(word);
        let size = files.iter().map(|f| f.size).sum();
        // What is here stays when the site still has the same files.
        let same = known.as_ref().is_some_and(|s| s.parts.len() == files.len() && s.parts.iter().zip(&files).all(|(p, f)| p.name == part_name(f) && p.size == f.size));
        if !same {
            let saved = match known {
                Some(old) => {
                    let _ = std::fs::remove_dir_all(old.pieces());
                    old
                }
                None => {
                    let named = wish.map(|w| web_name(&w.name, &page.name_for(url))).filter(|n| !n.is_empty());
                    self.keep(url, &named.unwrap_or_else(|| page.name_for(url)), size, true, None, wish)?
                }
            };
            let pieces = saved.pieces();
            let part = |f: &sites::Piece| {
                let name = part_name(f);
                Saved { url: format!("{url}/{}", f.tag), file: pieces.join(&name), name, size: f.size, ..Default::default() }
            };
            self.change(url, |s| (s.size, s.parts, s.notes) = (size, files.iter().map(part).collect(), notes_of(&page)));
            bring_titles(&saved, &page, url, wish);
        }
        let saved = self.find(url).ok_or("There is nothing at this link any more.")?;
        let access = Arc::new(Access { agent: sites::agent(url).into(), ..Default::default() });
        let mut all = Vec::new();
        for part in saved.parts.iter().filter(|p| !p.done) {
            all.push(match live(part) {
                Some(fetch) => fetch,
                None => {
                    let address = files.iter().find(|f| part_name(f) == part.name).map(|f| f.address.clone()).ok_or("There is nothing at this link any more.")?;
                    self.begin(part.clone(), url, &address, part.size, true, access.clone())?
                }
            });
        }
        Ok(Parts::Coming(all))
    }

    /// All parts are here, so one file is made of them, beside everything else.
    fn put_together(&'static self, url: &str) {
        let Some(turn) = self.take_turn(url) else { return };
        lock(&self.troubles).remove(url);
        let url = url.to_owned();
        std::thread::spawn(move || {
            let turn = turn;
            crate::files::lower_priority();
            let paused = links::pause_flag(&url);
            if let Some(saved) = self.find(&url).filter(|s| !s.done)
                && let Err(why) = join::pair(self, &saved, || !paused.load(Relaxed))
                && !why.is_empty()
            {
                tell(&url, why.clone());
                lock(&self.troubles).insert(url.clone(), why);
            }
            drop(turn);
        });
    }

    /// A stream begins to play. Its pieces are kept from now on.
    pub fn begin_stream(&self, url: &str, name_from: &str) -> Result<Saved, String> {
        self.begin_stream_at(url, name_from, None)
    }

    fn begin_stream_at(&self, url: &str, name_from: &str, wish: Option<&Wish>) -> Result<Saved, String> {
        if let Some(saved) = self.find(url).filter(|s| s.stream && !s.done) {
            let _ = std::fs::create_dir_all(saved.pieces());
            return Ok(saved);
        }
        let named = wish.map(|w| clean_name(&w.name)).filter(|n| super::library::is_media(n));
        let name = named.unwrap_or_else(|| name_for(&format!("https://x/{}.mkv", links::encoded(&stem_of(name_from))), ""));
        let saved = self.keep(url, &name, 0, true, None, wish)?;
        let _ = std::fs::create_dir_all(saved.pieces());
        Ok(saved)
    }

    /// It has no end, so there is nothing to keep.
    pub fn drop_stream(&self, url: &str) {
        let mut list = lock(&self.list);
        if let Some(i) = list.iter().position(|s| s.url == url && s.stream && !s.done) {
            let saved = list.remove(i);
            let _ = std::fs::remove_dir_all(saved.pieces());
            self.save(&list);
        }
    }

    pub fn note_share(&self, url: &str, share: f32) {
        // Not written to the drive each time.
        if let Some(saved) = lock(&self.list).iter_mut().find(|s| s.url == url) {
            saved.share = share;
        }
    }

    /// All pieces of a stream are joined in its part file.
    pub fn end_stream(&self, saved: &Saved) {
        let Ok(size) = std::fs::metadata(saved.part()).map(|m| m.len()) else { return };
        if std::fs::rename(saved.part(), &saved.file).is_ok() {
            self.change(&saved.url, |s| {
                (s.done, s.size, s.share) = (true, size, 1.0);
                s.parts.clear();
            });
            let _ = std::fs::remove_dir_all(saved.pieces());
        }
    }

    /// Deletes what was saved, for good. The user was asked.
    pub fn delete(&self, url: &str) -> Result<(), String> {
        let Some(saved) = self.find(url) else { return Ok(()) };
        for fetch in self.coming(url) {
            lock(&self.live).remove(&fetch.url);
            let mut state = lock(&fetch.state);
            (state.readers, state.keep) = (0, 0);
        }
        let file = if saved.done { saved.file.clone() } else { saved.part() };
        for n in 0..20 {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    if n == 19 {
                        return Err(format!("The file could not be deleted: {e}"));
                    }
                    std::thread::sleep(MOMENT);
                }
                _ => break,
            }
        }
        for _ in 0..20 {
            // A connection may still write to one of them.
            if !saved.stream || std::fs::remove_dir_all(saved.pieces()).is_ok() || !saved.pieces().exists() {
                break;
            }
            std::thread::sleep(MOMENT);
        }
        lock(&self.troubles).remove(url);
        let mut list = lock(&self.list);
        list.retain(|s| s.url != url);
        self.save(&list);
        Ok(())
    }
}

impl Store {
    /// Takes something off the list. The files stay. Gives what is needed to put it back.
    pub fn forget(&self, url: &str) -> Option<Saved> {
        let mut list = lock(&self.list);
        let at = list.iter().position(|s| s.url == url)?;
        let saved = list.remove(at);
        self.save(&list);
        Some(saved)
    }

    pub fn put_back(&self, saved: Saved) {
        let mut list = lock(&self.list);
        if list.iter().all(|s| s.url != saved.url) {
            list.insert(0, saved);
            self.save(&list);
        }
    }

    /// The first link has run out. What is here goes on from another, if it is the same file.
    pub fn set_address(&self, url: &str, address: &str) {
        self.change(url, |s| {
            s.address = Some(address.to_owned());
            // Another site calls the same file by another name. Its size has to be the same.
            s.tag = None;
        });
    }

    pub fn set_access(&self, url: &str, access: &Access) {
        self.change(url, |s| s.access = access.sealed());
    }

    #[cfg(test)]
    pub fn access(&self, url: &str) -> Access {
        self.find(url).map(|s| Access::opened(&s.access)).unwrap_or_default()
    }

    /// Begins anew, for a file that changed on the site or came out wrong.
    pub fn start_over(&self, url: &str) {
        let Some(saved) = self.find(url).filter(|s| !self.is_open(&s.url)) else { return };
        let _ = std::fs::remove_file(saved.part());
        if saved.stream {
            let _ = std::fs::remove_dir_all(saved.pieces());
        }
        self.change(url, |s| {
            (s.have, s.done, s.tag) = (Ranges::default(), false, None);
            s.parts.clear();
            s.size = 0;
            s.open_ended = true;
        });
    }

    /// Moves a file, or what is here of it, to another folder. It must not be coming at the time.
    pub fn move_to(&self, url: &str, folder: &Path) -> Result<PathBuf, String> {
        let saved = self.find(url).filter(|s| !self.is_open(&s.url)).ok_or("The file could not be moved while it is in use.")?;
        let bad = |e: String| format!("The file could not be moved: {e}");
        std::fs::create_dir_all(folder).map_err(|e| bad(e.to_string()))?;
        let to = free_name(&folder.join(saved.file.file_name().unwrap_or_default()));
        let mut new = Saved { file: to.clone(), aside: None, ..saved.clone() };
        let (from, into) = if saved.done { (saved.file.clone(), to.clone()) } else { (saved.part(), new.part()) };
        if from.exists() {
            crate::win::move_file(&from, &into).map_err(bad)?;
        }
        if !saved.parts.is_empty() {
            // Large files, and perhaps to another drive.
            new.move_parts();
            std::fs::create_dir_all(new.pieces()).map_err(|e| bad(e.to_string()))?;
            for (old, new) in saved.parts.iter().zip(&new.parts) {
                let (from, into) = if old.done { (old.file.clone(), new.file.clone()) } else { (old.part(), new.part()) };
                if from.exists() {
                    crate::win::move_file(&from, &into).map_err(bad)?;
                }
            }
            let _ = std::fs::remove_dir_all(saved.pieces());
        } else if saved.stream && !saved.done && saved.pieces().exists() {
            std::fs::rename(saved.pieces(), new.pieces()).map_err(|e| bad(e.to_string()))?;
        }
        new.name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.change(url, |s| *s = new);
        Ok(to)
    }

    /// Writes down what is here of all that comes in, as the program may end at once.
    pub fn note_all(&self) {
        let live: Vec<_> = lock(&self.live).values().cloned().collect();
        for fetch in live {
            fetch.note();
        }
    }
}

/// What comes of a film whose picture and sound are two files.
enum Parts {
    Coming(Vec<Arc<Fetch>>),
    /// A broadcast, by the address of its list of pieces.
    Live(String),
    /// A film that comes in pieces, by the same.
    Stream(String),
}

/// What the finished file says about itself.
fn notes_of(page: &sites::Page) -> Vec<(String, String)> {
    [("title", &page.title), ("artist", &page.author)].map(|(k, v)| (k.to_owned(), v.clone())).to_vec()
}

/// Puts the subtitles that the user likes beside the film.
fn bring_titles(saved: &Saved, page: &sites::Page, url: &str, wish: Option<&Wish>) {
    let language = wish.map_or_else(sites::liked_titles, |w| w.titles.clone());
    if let Some(titles) = page.titles_in(&language).filter(|_| !sites::wants_sound(url)).cloned() {
        let file = saved.file.with_extension(format!("{}.srt", web_name(&titles.code, "")));
        runtime().spawn(async move {
            if let Some(words) = sites::words(&titles).await.filter(|_| !file.exists()) {
                let _ = std::fs::write(file, words);
            }
        });
    }
}

fn part_name(of: &sites::Piece) -> String {
    format!("{}.{}", of.tag, of.end)
}

/// The name that the user gave, with the end that the file will have.
fn web_name(given: &str, ours: &str) -> String {
    let given = clean_name(given);
    match (ours.rsplit_once('.'), super::library::is_media(&given)) {
        _ if given.is_empty() => given,
        (Some((_, end)), true) => format!("{}.{end}", given.rsplit_once('.').map_or(&*given, |g| g.0)),
        (Some((_, end)), false) => format!("{given}.{end}"),
        (None, _) => given,
    }
}

/// The path, or one with a number when something is there.
pub fn free_name(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_owned();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| path.with_file_name(format!("{stem} ({n}){end}"))).find(|p| !p.exists()).unwrap_or_else(|| path.to_owned())
}

fn stem_of(link: &str) -> String {
    let plain = links::file_name(link);
    Path::new(&plain).file_stem().map_or(plain.clone(), |s| s.to_string_lossy().into_owned())
}

/// Whether an answer is a list of pieces or of stations.
fn is_list(answer: &Response, kind: &str) -> bool {
    let end = place_of(answer.url().path()).rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    ["mpegurl", "dash+xml", "scpls"].iter().any(|k| kind.contains(k)) || ["m3u8", "m3u", "mpd", "pls"].contains(&&*end)
}

/// All of a short answer.
async fn whole(mut answer: Response) -> Result<Vec<u8>, String> {
    let mut all = Vec::new();
    while let Some(chunk) = tokio::time::timeout(SILENCE, answer.chunk()).await.map_err(|_| "The site stopped answering.")?.map_err(|e| e.to_string())? {
        all.extend_from_slice(&chunk);
        if all.len() > LIST {
            return Err("This list has nothing in it that can be played.".into());
        }
    }
    Ok(all)
}

/// Bytes a second, over the last seconds.
#[derive(Default)]
struct Speed(Vec<(Option<Instant>, u64)>);

impl Speed {
    fn add(&mut self, bytes: u64) {
        let now = Instant::now();
        self.0.retain(|e| e.0.is_some_and(|t| now - t < Duration::from_secs(4)));
        self.0.push((Some(now), bytes));
    }

    fn now(&self) -> u64 {
        let recent = self.0.iter().filter(|e| e.0.is_some_and(|t| t.elapsed() < Duration::from_secs(4)));
        let first = recent.clone().filter_map(|e| e.0).min();
        let bytes: u64 = recent.map(|e| e.1).sum();
        first.map_or(0, |f| (bytes as f64 / f.elapsed().as_secs_f64().max(0.5)) as u64)
    }
}

/// One connection.
struct Worker {
    id: u32,
    /// Where its stretch began, what of it is written, what has come, and its end.
    from: u64,
    at: u64,
    seen: u64,
    to: u64,
    speed: Speed,
}

#[derive(Default)]
struct Fetching {
    have: Ranges,
    /// Where the player reads.
    want: u64,
    readers: usize,
    /// Over how many connections the download manager wants it. 0 when it does not.
    keep: usize,
    /// The most that the site allows.
    most: usize,
    error: Option<String>,
    /// Who fetches. The first follows the player.
    workers: Vec<Worker>,
    last_id: u32,
    speed: Speed,
    noted: Option<Instant>,
    ended: bool,
}

impl Fetching {
    fn is_wanted(&self) -> bool {
        self.readers > 0 || self.keep > 0
    }

    /// What has come, also what is not written yet.
    fn come(&self) -> u64 {
        self.have.total() + self.workers.iter().map(|w| w.seen.min(w.to).saturating_sub(w.at)).sum::<u64>()
    }

    fn worker(&mut self, id: u32) -> Option<&mut Worker> {
        self.workers.iter_mut().find(|w| w.id == id)
    }

    /// Whether someone brings this place soon.
    fn is_near(&self, place: u64) -> bool {
        self.workers.iter().any(|w| (w.at..w.to).contains(&place) && place < w.seen + NEAR)
    }

    /// How far one may go from a place without meeting another.
    fn until(&self, from: u64, end: u64) -> u64 {
        self.workers.iter().filter(|w| w.at > from && w.at < w.to).map(|w| w.at).min().unwrap_or(end).min(end)
    }

    /// As much as a site that gives only so much at a time gives in one go.
    fn step(&self) -> u64 {
        STEP[(self.readers == 0) as usize]
    }

    /// The next stretch from such a site: what the player waits for, then what follows it, then the
    /// rest from the start.
    fn claim_step(&mut self, size: u64) -> Option<(u64, u64)> {
        let step = self.step();
        if self.readers > 0
            && let Some((from, end)) = self.have.missing(self.want, size)
            && !self.is_near(from)
            && let Some(w) = self.workers.iter_mut().find(|w| (w.at..w.to).contains(&from))
        {
            w.to = from;
            return Some((from, self.until(from, end).min(from + step)));
        }
        let starts = if self.readers > 0 { [self.want, 0] } else { [0, 0] };
        for mut at in starts {
            while let Some((from, end)) = self.have.missing(at, size) {
                match self.workers.iter().find(|w| (w.at..w.to).contains(&from)) {
                    Some(w) => at = w.to,
                    None => return Some((from, self.until(from, end).min(from + step))),
                }
            }
        }
        self.half()
    }

    /// Half of what would take a connection the longest.
    fn half(&mut self) -> Option<(u64, u64)> {
        let rest = |w: &Worker| w.to.saturating_sub(w.seen);
        let slow = self.workers.iter_mut().filter(|w| rest(w) > 2 * LEAST).max_by_key(|w| rest(w) / w.speed.now().max(1))?;
        let half = slow.seen + rest(slow) / 2;
        Some((half, std::mem::replace(&mut slow.to, half)))
    }

    /// The next stretch for a connection that is free: where the player waits, then what nobody
    /// fetches, then half of what would take another the longest.
    fn claim(&mut self, size: u64, ranges: bool) -> Option<(u64, u64)> {
        if !ranges {
            return (self.have.missing(0, size).is_some() && self.workers.iter().all(|w| w.at >= w.to)).then_some((0, size));
        }
        if self.readers > 0
            && let Some((from, end)) = self.have.missing(self.want, size)
            && !self.is_near(from)
        {
            let Some(w) = self.workers.iter_mut().find(|w| (w.at..w.to).contains(&from)) else {
                return Some((from, self.until(from, end)));
            };
            return Some((from, std::mem::replace(&mut w.to, from)));
        }
        let mut at = 0;
        while let Some((from, end)) = self.have.missing(at, size) {
            match self.workers.iter().find(|w| (w.at..w.to).contains(&from)) {
                Some(w) => at = w.to,
                None => return Some((from, self.until(from, end))),
            }
        }
        self.half()
    }
}

/// How the work on one stretch ended.
enum End {
    /// It is here, or it is better to go on elsewhere.
    Done,
    /// The site has sent all of a file whose size it did not tell.
    Whole,
    /// `some` came before. `refused` is a site that does not want this connection.
    Failed { why: String, some: bool, refused: bool },
    /// Trying again would not help.
    Hopeless(String),
}

/// One file that comes in.
pub struct Fetch {
    store: &'static Store,
    /// What it is on the list, what the user knows it by, and where it really is.
    url: String,
    owner: String,
    at: Mutex<String>,
    /// When a new address was asked for last.
    renewed: tokio::sync::Mutex<Option<Instant>>,
    /// The site gives only so much at a time.
    steps: bool,
    file: File,
    size: u64,
    /// The site gives any part that is asked for.
    ranges: bool,
    tag: Option<String>,
    access: Arc<Access>,
    limit: Limit,
    paused: Arc<AtomicBool>,
    state: Mutex<Fetching>,
    changed: Condvar,
}

impl Fetch {
    fn start(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            (state.error, state.most) = (None, usize::MAX);
            if !state.workers.is_empty() {
                drop(state);
                return self.grow();
            }
        }
        self.add(1);
    }

    /// More connections, as many as are wanted. The first one has shown that the site gives.
    fn grow(self: &Arc<Self>) {
        let state = lock(&self.state);
        let eager = if self.steps && state.readers > 0 && self.size > (32 << 20) { EAGER } else { 1 };
        let most = if self.ranges { state.keep.max(eager).min(state.most).max(1) } else { 1 };
        let begun = !state.workers.is_empty();
        drop(state);
        if begun {
            self.add(most);
        }
    }

    fn add(self: &Arc<Self>, most: usize) {
        let mut state = lock(&self.state);
        while state.workers.len() < most && state.is_wanted() && !state.ended && !self.paused.load(Relaxed) {
            let Some((from, to)) = self.claim(&mut state) else {
                // All of it was here already.
                if state.workers.is_empty() && state.have.missing(0, self.size).is_none() {
                    state.ended = true;
                    let this = self.clone();
                    runtime().spawn(async move { tokio::task::block_in_place(|| this.finish()) });
                }
                return;
            };
            state.last_id += 1;
            let id = state.last_id;
            state.workers.push(Worker { id, from, at: from, seen: from, to, speed: Speed::default() });
            // In a box, as this work may call for more of its own kind.
            let work: Pin<Box<dyn Future<Output = ()> + Send>> = Box::pin(self.clone().work(id));
            runtime().spawn(work);
        }
    }

    fn claim(&self, state: &mut Fetching) -> Option<(u64, u64)> {
        if self.steps { state.claim_step(self.size) } else { state.claim(self.size, self.ranges) }
    }

    /// The address was refused. Some run out after hours, or when the connection to the internet
    /// becomes another one. False when there is no better one.
    async fn renew(&self, refused: &str) -> bool {
        if !sites::is_site(&self.owner) {
            return false;
        }
        let mut last = self.renewed.lock().await;
        if *lock(&self.at) != refused {
            return true;
        }
        if last.is_some_and(|l| l.elapsed() < Duration::from_secs(60)) {
            return false;
        }
        *last = Some(Instant::now());
        let Some(page) = sites::page(&self.owner, true).await.ok().filter(|p| !p.cut) else { return false };
        let word = self.owner.split_once('#').map_or("", |o| o.1);
        let part = page.files_for(word).into_iter().find(|f| f.size == self.size && self.url == format!("{}/{}", self.owner, f.tag));
        let new = part.map(|p| p.address).or_else(|| page.part(&self.owner).filter(|_| !self.steps).map(|p| p.address.clone()));
        let Some(new) = new.filter(|n| n != refused) else { return false };
        *lock(&self.at) = new;
        tell(&self.owner, "It goes on from a new address");
        lock(&self.state).most = usize::MAX;
        true
    }

    async fn work(self: Arc<Self>, id: u32) {
        let mut tries = 0;
        loop {
            let address = lock(&self.at).clone();
            match self.stretch(id, &address).await {
                End::Done => tries = 0,
                End::Whole => return tokio::task::block_in_place(|| self.finish()),
                End::Hopeless(why) => return self.give_up(id, why),
                End::Failed { refused: true, .. } if self.renew(&address).await => tries = 0,
                End::Failed { why, some, refused } => {
                    let patient = {
                        let mut state = lock(&self.state);
                        if state.workers.len() > 1 {
                            // The others go on, and take over what this one leaves.
                            if refused {
                                state.most = state.workers.len() - 1;
                                tell(&self.owner, format!("The site allows only {} connections", state.most));
                            }
                            state.workers.retain(|w| w.id != id);
                            return;
                        }
                        state.keep > 0
                    };
                    tries = if some { 1 } else { tries + 1 };
                    // A site that says no once will do so again.
                    if tries as u64 > TRIES.load(Relaxed) || refused && tries > 2 {
                        return self.give_up(id, why);
                    }
                    let wait = if patient { Duration::from_millis(500 << tries.min(7)) } else { Duration::from_millis(250 << tries.min(4)) };
                    if patient {
                        tell(&self.owner, why);
                    }
                    let since = Instant::now();
                    while since.elapsed() < wait && lock(&self.state).is_wanted() && !self.paused.load(Relaxed) {
                        tokio::time::sleep(MOMENT).await;
                    }
                    if lock(&self.state).is_wanted() && !self.paused.load(Relaxed) {
                        continue;
                    }
                }
            }
            let mut state = lock(&self.state);
            if let Some(w) = state.worker(id) {
                w.to = w.at;
            }
            let on = state.is_wanted() && !self.paused.load(Relaxed);
            let next = if on { self.claim(&mut state) } else { None };
            if let (Some((from, to)), Some(w)) = (next, state.worker(id)) {
                (w.from, w.at, w.seen, w.to) = (from, from, from, to);
                continue;
            }
            state.workers.retain(|w| w.id != id);
            if !state.workers.is_empty() {
                return;
            }
            let whole = state.have.missing(0, self.size).is_none();
            state.ended |= whole;
            drop(state);
            return tokio::task::block_in_place(|| if whole { self.finish() } else { self.leave() });
        }
    }

    fn give_up(&self, id: u32, why: String) {
        let mut state = lock(&self.state);
        state.workers.retain(|w| w.id != id);
        state.error = Some(why.clone());
        drop(state);
        *lock(&FAULT) = Some((self.owner.clone(), why.clone()));
        tell(&self.owner, why);
        tokio::task::block_in_place(|| self.note());
        self.changed.notify_all();
    }

    /// Fetches the stretch of a connection, or a part of it when the player goes elsewhere.
    async fn stretch(self: &Arc<Self>, id: u32, address: &str) -> End {
        let failed = |why: String, some| End::Failed { why, some, refused: false };
        let (from, to) = {
            let mut state = lock(&self.state);
            let Some(w) = state.worker(id) else { return End::Done };
            if !self.ranges {
                (w.from, w.at, w.seen) = (0, 0, 0);
            }
            (w.at, w.to)
        };
        if self.ranges && from >= to {
            // Another took all of it over.
            return End::Done;
        }
        let range = self.ranges.then_some((from, (to < self.size || self.steps).then_some(to)));
        let mut answer = match ask(address, &self.access, range, self.tag.as_deref()).await {
            Ok(answer) => answer,
            Err(e) => return End::Failed { why: e.why, some: false, refused: e.refused },
        };
        let (begins, size) = extent(&answer);
        if begins != from || self.size != UNKNOWN && size.is_some_and(|s| s != self.size) {
            let why = "The site has another file at this link now.".to_owned();
            let other = tag_of(&answer).is_some_and(|t| self.tag.as_ref().is_some_and(|own| *own != t)) || size.is_some_and(|s| s != self.size);
            // Some sites ignore the wish for a part when they are busy.
            return if other { End::Hopeless(why) } else { End::Failed { why, some: false, refused: true } };
        }
        let mut at = from;
        let mut grown = false;
        let mut gathered: Vec<u8> = Vec::with_capacity(GATHER[0] + (64 << 10));
        let mut wrote_at = Instant::now();
        loop {
            let chunk = tokio::time::timeout(SILENCE, answer.chunk()).await;
            let (chunk, broken) = match chunk {
                Ok(Ok(chunk)) => (chunk, None),
                Ok(Err(_)) => (None, Some("The connection was lost.")),
                Err(_) => (None, Some("The site stopped answering.")),
            };
            let ended = chunk.is_none();
            if let Some(chunk) = chunk {
                gathered.extend_from_slice(&chunk);
                LIMIT.take(chunk.len()).await;
                self.limit.take(chunk.len()).await;
            }
            let upto = at + gathered.len() as u64;
            let (to, starving, leave, gather) = {
                let mut state = lock(&self.state);
                let first = state.workers.first().is_some_and(|w| w.id == id);
                let Some(w) = state.worker(id) else { return End::Done };
                w.seen = upto;
                let to = w.to;
                let hungry = state.readers > 0 && state.have.run(state.want) == 0 && state.want < self.size;
                let elsewhere = hungry && self.ranges && first && !state.is_near(state.want);
                let leave = elsewhere || !state.is_wanted() || self.paused.load(Relaxed);
                (to, hungry && (at..upto).contains(&state.want), leave, GATHER[(state.readers == 0) as usize])
            };
            let full = upto >= to;
            if gathered.len() >= gather || wrote_at.elapsed() > LATEST || starving || leave || full || ended {
                let room = to.saturating_sub(at).min(gathered.len() as u64) as usize;
                let wrote = tokio::task::block_in_place(|| write_at(&self.file, &gathered[..room], at));
                if let Err(e) = wrote {
                    return End::Hopeless(format!("The file could not be saved: {e}"));
                }
                at += room as u64;
                let note = {
                    let mut state = lock(&self.state);
                    state.have.add(at - room as u64, at);
                    state.speed.add(room as u64);
                    if let Some(w) = state.worker(id) {
                        w.at = at;
                        w.speed.add(room as u64);
                    }
                    let due = state.noted.get_or_insert_with(Instant::now).elapsed() > NOTE;
                    if due {
                        state.noted = Some(Instant::now());
                    }
                    due
                };
                self.changed.notify_all();
                gathered.clear();
                wrote_at = Instant::now();
                if note {
                    tokio::task::block_in_place(|| self.note());
                }
            }
            // The first bytes show that the site gives, so others may join.
            if !std::mem::replace(&mut grown, true) && !ended {
                self.grow();
            }
            if leave || full {
                return End::Done;
            }
            if ended {
                return match broken {
                    None if self.size == UNKNOWN => {
                        let mut state = lock(&self.state);
                        state.workers.clear();
                        state.ended = true;
                        End::Whole
                    }
                    why => failed(why.unwrap_or("The connection was lost.").into(), at > from),
                };
            }
        }
    }

    /// What is written down must be on the drive, also after a power cut.
    fn note(&self) {
        let have = lock(&self.state).have.clone();
        let _ = self.file.sync_data();
        self.store.change(&self.url, |s| s.have = have);
    }

    /// Someone needs it no more. When nobody does, it is put away.
    fn leave(&self) {
        let state = lock(&self.state);
        if !state.workers.is_empty() || state.ended {
            return;
        }
        let wanted = state.is_wanted();
        drop(state);
        self.note();
        if wanted {
            return;
        }
        let mut live = lock(&self.store.live);
        // It may have been opened again just now.
        if live.get(&self.url).is_some_and(|f| std::ptr::eq(&**f, self)) && !lock(&self.state).is_wanted() {
            live.remove(&self.url);
        }
    }

    fn finish(&self) {
        let size = if self.size == UNKNOWN { lock(&self.state).have.total() } else { self.size };
        if self.size == UNKNOWN {
            // An earlier try may have brought more.
            let _ = self.file.set_len(size);
        }
        self.note();
        let Some(saved) = self.store.find(&self.url) else { return };
        // The user may have put something of that name there since.
        let to = free_name(&saved.file);
        // It can take its name while it is being read. A virus scanner may hold it for a moment.
        let moved = (0..10).find_map(|n| {
            if n > 0 {
                std::thread::sleep(MOMENT * 3);
            }
            crate::win::move_file(&saved.part(), &to).ok()
        });
        if moved.is_some() {
            crate::win::mark_from_web(&to);
            self.store.change(&self.url, |s| {
                (s.done, s.size, s.open_ended, s.aside) = (true, size, false, None);
                s.name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                s.file = to;
            });
            lock(&self.store.live).remove(&self.url);
            if self.owner != self.url && self.store.find(&self.owner).is_some_and(|o| o.parts.iter().all(|p| p.done)) {
                self.store.put_together(&self.owner);
            }
        } else {
            let mut state = lock(&self.state);
            state.ended = false;
            state.error = Some("The file is complete, but could not be given its name. Is it open in another program?".into());
        }
        self.changed.notify_all();
    }
}

fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = file.seek_write(bytes, at)?;
        if n == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        (bytes, at) = (&bytes[n..], at + n as u64);
    }
    Ok(())
}

/// The player's view of a file that comes in.
struct Reader {
    fetch: Arc<Fetch>,
    at: u64,
}

impl Reader {
    fn new(fetch: Arc<Fetch>) -> Self {
        lock(&fetch.state).readers += 1;
        fetch.start();
        Self { fetch, at: 0 }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut state = lock(&self.fetch.state);
        state.readers = state.readers.saturating_sub(1);
        // When it had given up, nobody else tidies up.
        let (last, idle) = (state.readers == 0, state.readers == 0 && state.workers.is_empty());
        drop(state);
        if idle {
            self.fetch.leave();
        } else if last {
            // Now, since the program may be closing.
            self.fetch.note();
        }
    }
}

impl Body for Reader {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.fetch.size {
            return Ok(0);
        }
        let mut state = lock(&self.fetch.state);
        state.want = self.at;
        let mut run = state.have.run(self.at);
        if run == 0 {
            state = self.fetch.changed.wait_timeout(state, MOMENT).unwrap_or_else(|e| e.into_inner()).0;
            run = state.have.run(self.at);
        }
        if run == 0 {
            return Err(state.error.clone().map_or_else(|| ErrorKind::Interrupted.into(), Error::other));
        }
        drop(state);
        let n = (to.len() as u64).min(run) as usize;
        let n = self.fetch.file.seek_read(&mut to[..n], self.at)?;
        self.at += n as u64;
        Ok(n)
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let place = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.fetch.size.checked_add_signed(n),
        };
        self.at = place.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }

    fn size(&self) -> Option<u64> {
        Some(self.fetch.size)
    }

    fn try_again(&mut self) {
        if lock(&self.fetch.state).error.is_some() {
            self.fetch.start();
        }
    }
}

/// Reads an answer as it comes, up to `MOMENT` at a time. An empty chunk is the end.
fn next_chunk(answer: &mut Response, quiet: &mut Duration) -> std::io::Result<Vec<u8>> {
    match runtime().block_on(async { tokio::time::timeout(MOMENT, answer.chunk()).await }) {
        Ok(Ok(chunk)) => {
            *quiet = Duration::ZERO;
            Ok(chunk.map(|c| c.to_vec()).unwrap_or_default())
        }
        Ok(Err(e)) => Err(Error::other(e)),
        Err(_) => {
            *quiet += MOMENT;
            Err(if *quiet > SILENCE { Error::other("The site stopped answering.") } else { ErrorKind::Interrupted.into() })
        }
    }
}

/// Something without an end or a known size: it is only played.
struct Endless {
    answer: Response,
    left: Vec<u8>,
    quiet: Duration,
}

impl Endless {
    fn new(answer: Response) -> Self {
        Self { answer, left: Vec::new(), quiet: Duration::ZERO }
    }
}

impl Body for Endless {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.left.is_empty() {
            self.left = next_chunk(&mut self.answer, &mut self.quiet)?;
        }
        let n = to.len().min(self.left.len());
        to[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        Ok(n)
    }

    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(ErrorKind::Unsupported.into())
    }

    fn size(&self) -> Option<u64> {
        None
    }
}

/// One piece of a stream: read from the disk when it is there, else fetched and saved.
pub struct Piece {
    url: String,
    /// The stretch of the address that this piece is.
    range: (u64, Option<u64>),
    answer: Option<Response>,
    left: Vec<u8>,
    given: u64,
    got: u64,
    quiet: Duration,
    tries: u32,
    paused: Arc<AtomicBool>,
    /// After a failure nothing is asked before this.
    rest: Option<Instant>,
    /// Where it is saved until it is whole, and then.
    to: Option<(PathBuf, PathBuf, File)>,
    access: Access,
}

/// Opens a piece. `folder` is where pieces are kept. Lists are fetched anew each time.
pub fn piece(url: &str, range: (u64, Option<u64>), folder: Option<&Path>, paused: Arc<AtomicBool>) -> std::io::Result<Box<dyn Body>> {
    let is_list = ["m3u8", "m3u", "mpd"].contains(&place_of(url).rsplit('.').next().unwrap_or(""));
    if is_list && place_of(url).ends_with("m3u8") && range == (0, None) && folder.is_some() {
        return Ok(Box::new(List { url: url.to_owned(), text: None, tries: 0, access: access_of(url, folder) }));
    }
    let folder = folder.filter(|f| !is_list && f.is_dir());
    let file = folder.map(|f| f.join(piece_name(url, range)));
    stir(folder);
    if let Some(folder) = folder.filter(|_| range == (0, None) && !paused.load(Relaxed)) {
        fetch_ahead(url, folder);
    }
    if let Some(file) = &file {
        if let Ok(file) = File::open(file) {
            return Ok(Box::new(file));
        }
        if is_coming(file) {
            return Ok(Box::new(Awaited { url: url.to_owned(), range, folder: folder.map(Path::to_path_buf), paused, file: file.clone(), body: None }));
        }
    }
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    // Two may fetch the same piece: the player and what joins them.
    let to = file.and_then(|f| {
        let fresh = f.with_extension(format!("{}.new", COUNT.fetch_add(1, Relaxed)));
        File::create(&fresh).ok().map(|open| (fresh, f, open))
    });
    Ok(Box::new(Piece { url: url.to_owned(), range, answer: None, left: Vec::new(), given: 0, got: 0, quiet: Duration::ZERO, tries: 0, paused, rest: None, to, access: access_of(url, folder.as_deref()) }))
}

/// What the site of a stream wants to see with each of its pieces, by their folder: where it was found, and by which
/// browser. Cookies go only to the site that they are from.
fn access_of(url: &str, folder: Option<&Path>) -> Access {
    static KNOWN: Mutex<Option<HashMap<PathBuf, (String, Access)>>> = Mutex::new(None);
    let Some(folder) = folder else { return Access::default() };
    if !lock(&KNOWN).get_or_insert_default().contains_key(folder) {
        let store = store();
        let found = lock(&store.list).iter().find(|s| s.stream && s.pieces() == folder).map(|s| (s.url.clone(), s.access.clone()));
        let Some((link, access)) = found else { return Access::default() };
        lock(&KNOWN).get_or_insert_default().insert(folder.to_owned(), (link, Access::opened(&access)));
    }
    let host = |u: &str| u.split("//").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("").to_ascii_lowercase();
    let known = lock(&KNOWN);
    let Some((link, access)) = known.as_ref().and_then(|k| k.get(folder)) else { return Access::default() };
    let own = host(link) == host(url);
    Access { user: String::new(), password: String::new(), cookies: if own { access.cookies.clone() } else { String::new() }, ..access.clone() }
}

fn with_access(mut request: reqwest::RequestBuilder, access: &Access) -> reqwest::RequestBuilder {
    for (name, value) in [(REFERER, &access.referer), (COOKIE, &access.cookies), (USER_AGENT, &access.agent)] {
        if let Some(value) = Some(value).filter(|v| !v.is_empty()).and_then(|v| HeaderValue::from_str(v).ok()) {
            request = request.header(name, value);
        }
    }
    request
}

/// What stands at a link: its size, its kind, and the name that the site gives it. Nothing is kept.
pub struct Glance {
    pub size: Option<u64>,
    pub kind: String,
    pub name: Option<String>,
    /// A film in pieces.
    pub stream: bool,
    /// Its pieces are locked, and only the players of browsers have the key.
    pub locked: bool,
    /// It is out of the middle of a film, and cannot be played alone.
    pub piece: bool,
}

/// How a piece of an MP4 begins: a whole one tells first what is in it.
fn is_piece(start: &[u8]) -> bool {
    start.get(4..8).is_some_and(|k| [b"moof", b"styp", b"sidx", b"mdat"].iter().any(|p| k == *p)) && !start.windows(4).any(|w| w == b"moov")
}

pub fn glance(url: &str, access: &Access) -> Result<Glance, String> {
    runtime().block_on(async {
        let mut answer = ask(url, access, Some((0, None)), None).await?;
        let kind = word(&answer, CONTENT_TYPE).unwrap_or_default().to_ascii_lowercase();
        let name = header_text(&answer, CONTENT_DISPOSITION).and_then(|h| name_sent(&h));
        let (_, size) = extent(&answer);
        let (mut stream, mut locked, mut piece) = (false, false, false);
        if !is_list(&answer, &kind) {
            // The rest is not asked for any more.
            piece = size != Some(0) && is_piece(&answer.chunk().await.ok().flatten().unwrap_or_default());
        } else {
            let list = whole(answer).await?;
            let text = String::from_utf8_lossy(&list);
            stream = text.contains("#EXT-X-") || text.contains("<MPD");
            locked = is_locked(&text);
        }
        Ok(Glance { size: size.filter(|s| *s > 0 && !stream), kind, name, stream, locked, piece })
    })
}

/// Copy protection, which is left alone. A key that lies open beside the pieces is none.
fn is_locked(list: &str) -> bool {
    ["METHOD=SAMPLE-AES", "com.apple.streamingkeydelivery", "com.widevine", "urn:uuid:edef8ba9", "urn:uuid:9a04f079", "<ContentProtection"].iter().any(|w| list.to_ascii_lowercase().contains(&w.to_ascii_lowercase()))
}

/// What a piece is saved as. YouTube gives new addresses for the same pieces every time.
fn piece_name(url: &str, range: (u64, Option<u64>)) -> String {
    let place = place_of(url);
    let part = |name: &str| place.split_once(name).map_or("", |p| p.1.split('/').next().unwrap_or(""));
    let same = match place.split_once("/playlist/index.m3u8/") {
        Some((_, tail)) if place.contains(".googlevideo.com/") => format!("{} {} {tail}", part("/id/"), part("/itag/")),
        _ => url.to_owned(),
    };
    format!("{:032x}", xxhash_rust::xxh3::xxh3_128(format!("{same} {range:?}").as_bytes()))
}

/// The piece that follows each, from the lists of streams that have an end.
static NEXT: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// The pieces that are fetched before they are asked for.
static COMING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// So many of them: one connection alone is too slow for a sharp film.
const AHEAD: usize = 4;

fn note_list(list: &str, base: &str) {
    if !list.contains("#EXT-X-ENDLIST") || list.contains("#EXT-X-BYTERANGE") {
        return;
    }
    let Ok(base) = reqwest::Url::parse(base) else { return };
    let all: Vec<String> = list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(|l| Some(base.join(l).ok()?.to_string())).collect();
    let mut next = lock(&NEXT);
    let next = next.get_or_insert_default();
    if next.len() > 50_000 {
        next.clear();
    }
    next.extend(all.windows(2).map(|w| (w[0].clone(), w[1].clone())));
    let mut lists = lock(&LISTS);
    let names: Vec<String> = all.iter().map(|u| piece_name(u, (0, None))).collect();
    if !names.is_empty() && !lists.contains(&names) {
        if lists.len() >= 60 {
            lists.remove(0);
        }
        lists.push(names);
    }
}

/// The pieces of the streams that were opened, by the names of their files, to tell how much has come.
static LISTS: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
/// When something last came for a stream, by the folder of its pieces.
static STIRRED: Mutex<Option<HashMap<PathBuf, Instant>>> = Mutex::new(None);

fn stir(folder: Option<&Path>) {
    if let Some(folder) = folder {
        lock(&STIRRED).get_or_insert_default().insert(folder.to_owned(), Instant::now());
    }
}

impl Saved {
    /// How much of a stream has come, 0 to 1: by its pieces that are here, or by what was joined of them. The player
    /// goes first, so on a slow line nothing is joined for long.
    pub fn stream_share(&self) -> f32 {
        type Known = HashMap<PathBuf, (Instant, f32)>;
        static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
        if self.done || !self.stream {
            return self.share;
        }
        let folder = self.pieces();
        let mut known = lock(&KNOWN);
        let known = known.get_or_insert_default();
        let come = match known.get(&folder) {
            // The folder is not looked through with every picture.
            Some((at, come)) if at.elapsed() < Duration::from_secs(1) => *come,
            _ => {
                let here: HashSet<String> = std::fs::read_dir(&folder).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                // Of a list in several qualities, the one that is fetched counts.
                let share = |l: &Vec<String>| l.iter().filter(|n| here.contains(*n)).count() as f32 / l.len() as f32;
                let come = if here.is_empty() { 0.0 } else { lock(&LISTS).iter().map(share).fold(0.0, f32::max) };
                known.insert(folder, (Instant::now(), come));
                come
            }
        };
        self.share.max(come).min(0.99)
    }

    /// The pieces of a stream that are here, as shares of all, or what was joined of them.
    fn pieces_here(&self) -> Vec<(f32, f32)> {
        let here: HashSet<String> = std::fs::read_dir(self.pieces()).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        let lists = lock(&LISTS);
        // Of a list in several qualities, the one that is fetched counts.
        let best = lists.iter().map(|l| (l, l.iter().filter(|n| here.contains(*n)).count())).max_by_key(|l| l.1).filter(|l| l.1 > 0);
        let mut all = Ranges::default();
        let count = best.map_or(1, |l| l.0.len()) as u64;
        // As thousandths of a piece, so that what was joined fits in.
        all.add(0, (self.share as f64 * count as f64 * 1000.0) as u64);
        for (i, _) in best.iter().flat_map(|l| l.0.iter().enumerate()).filter(|n| here.contains(n.1)) {
            all.add(i as u64 * 1000, (i as u64 + 1) * 1000);
        }
        let share = |at: u64| (at as f64 / (count * 1000) as f64) as f32;
        all.0.into_iter().map(|r| (share(r.0), share(r.1))).collect()
    }

    /// Something of it came a moment ago.
    fn stirs(&self) -> bool {
        self.stream && !self.done && lock(&STIRRED).as_ref().and_then(|s| s.get(&self.pieces())).is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }
}

fn is_coming(file: &Path) -> bool {
    lock(&COMING).as_ref().is_some_and(|c| c.contains(file))
}

fn fetch_ahead(url: &str, folder: &Path) {
    let mut at = url.to_owned();
    for _ in 0..AHEAD {
        let Some(next) = lock(&NEXT).as_ref().and_then(|n| n.get(&at).cloned()) else { return };
        at = next.clone();
        let file = folder.join(piece_name(&next, (0, None)));
        if file.exists() || !lock(&COMING).get_or_insert_default().insert(file.clone()) {
            continue;
        }
        let access = access_of(&next, Some(folder));
        runtime().spawn(async move {
            let get = async {
                let mut answer = with_access(client().get(&next), &access).header(ACCEPT_ENCODING, "identity").send().await.ok().filter(|a| a.status().is_success())?;
                let mut all = Vec::new();
                while let Some(chunk) = answer.chunk().await.ok()? {
                    LIMIT.take(chunk.len()).await;
                    all.extend_from_slice(&chunk);
                    stir(file.parent());
                }
                let fresh = file.with_extension("ahead");
                std::fs::write(&fresh, all).ok()?;
                std::fs::rename(fresh, &file).ok()
            };
            // One that does not come is fetched again when it is needed.
            let _ = tokio::time::timeout(SILENCE * 2, get).await;
            lock(&COMING).get_or_insert_default().remove(&file);
        });
    }
}

/// A piece that another connection fetches already.
struct Awaited {
    url: String,
    range: (u64, Option<u64>),
    folder: Option<PathBuf>,
    paused: Arc<AtomicBool>,
    file: PathBuf,
    body: Option<Box<dyn Body>>,
}

impl Body for Awaited {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.body.is_none() {
            if is_coming(&self.file) {
                std::thread::sleep(MOMENT / 5);
                return Err(ErrorKind::Interrupted.into());
            }
            self.body = Some(piece(&self.url, self.range, self.folder.as_deref(), self.paused.clone())?);
        }
        self.body.as_mut().map_or(Ok(0), |b| b.read(to))
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match &mut self.body {
            Some(body) => body.seek(to),
            None if matches!(to, SeekFrom::Start(0) | SeekFrom::Current(0)) => Ok(0),
            None => Err(ErrorKind::Unsupported.into()),
        }
    }

    fn size(&self) -> Option<u64> {
        None
    }
}

/// A list of pieces, looked into on its way to FFmpeg.
struct List {
    url: String,
    text: Option<std::io::Cursor<Vec<u8>>>,
    tries: u32,
    access: Access,
}

impl Body for List {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if let Some(text) = &mut self.text {
            return Body::read(text, to);
        }
        let get = async {
            let answer = tokio::time::timeout(SILENCE, with_access(client().get(&self.url), &self.access).send()).await.map_err(Error::other)?.map_err(Error::other)?;
            if !answer.status().is_success() {
                return Err(Error::new(ErrorKind::NotFound, answer.status().to_string()));
            }
            let base = answer.url().to_string();
            Ok((whole(answer).await.map_err(Error::other)?, base))
        };
        match runtime().block_on(get) {
            Ok((text, base)) => {
                note_list(&String::from_utf8_lossy(&text), &base);
                self.text = Some(std::io::Cursor::new(text));
                self.read(to)
            }
            Err(_) if self.tries < 3 => {
                self.tries += 1;
                std::thread::sleep(MOMENT * 3 * self.tries);
                Err(ErrorKind::Interrupted.into())
            }
            Err(e) => Err(e),
        }
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match &mut self.text {
            Some(text) => Body::seek(text, to),
            None if matches!(to, SeekFrom::Start(0) | SeekFrom::Current(0)) => Ok(0),
            None => Err(ErrorKind::Unsupported.into()),
        }
    }

    fn size(&self) -> Option<u64> {
        None
    }
}

impl Piece {
    fn ask(&mut self) -> std::io::Result<()> {
        let from = self.range.0 + self.got;
        let range = match self.range.1 {
            Some(end) => Some(format!("bytes={from}-{}", end.saturating_sub(1))),
            None if from > 0 => Some(format!("bytes={from}-")),
            None => None,
        };
        let mut request = with_access(client().get(&self.url), &self.access).header(ACCEPT_ENCODING, "identity");
        if let Some(range) = &range {
            request = request.header(RANGE, range);
        }
        let answer = runtime().block_on(async { tokio::time::timeout(SILENCE, request.send()).await });
        let answer = answer.map_err(Error::other)?.map_err(Error::other)?;
        if !answer.status().is_success() || range.is_some() && answer.status() != StatusCode::PARTIAL_CONTENT {
            return Err(Error::new(ErrorKind::NotFound, answer.status().to_string()));
        }
        self.answer = Some(answer);
        Ok(())
    }

    fn fill(&mut self) -> std::io::Result<()> {
        if self.answer.is_none() {
            self.ask()?;
        }
        let Some(answer) = &mut self.answer else { return Ok(()) };
        self.left = next_chunk(answer, &mut self.quiet)?;
        self.got += self.left.len() as u64;
        if self.left.is_empty() {
            if self.range.1.is_some_and(|end| self.range.0 + self.got < end) {
                return Err(Error::other("cut short"));
            }
            // Whole: from now on it is read from the disk.
            if let Some((fresh, whole, file)) = self.to.take() {
                drop(file);
                if std::fs::rename(&fresh, whole).is_err() {
                    let _ = std::fs::remove_file(fresh);
                }
            }
        } else if let Some((_, whole, _)) = &self.to {
            stir(whole.parent());
        }
        if let Some((_, _, file)) = &mut self.to
            && !self.left.is_empty()
            && file.write_all(&self.left).is_err()
        {
            self.forget();
        }
        Ok(())
    }

    fn forget(&mut self) {
        if let Some((fresh, _, file)) = self.to.take() {
            drop(file);
            let _ = std::fs::remove_file(fresh);
        }
    }
}

impl Body for Piece {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.left.is_empty() {
            // One that has begun is fetched to its end: they are small.
            let paused = self.answer.is_none() && self.paused.load(Relaxed);
            if paused || self.rest.is_some_and(|r| Instant::now() < r) {
                std::thread::sleep(MOMENT / 2);
                return Err(ErrorKind::Interrupted.into());
            }
            match self.fill() {
                // FFmpeg would go on with the next piece, so this waits out a short loss of the
                // connection. A piece that the site does not have is soon given up.
                Err(e) if e.kind() != ErrorKind::Interrupted && self.tries < if e.kind() == ErrorKind::NotFound { 2 } else { 25 } => {
                    self.tries += 1;
                    self.answer = None;
                    self.rest = Some(Instant::now() + (MOMENT * 2 * self.tries).min(Duration::from_secs(2)));
                    return Err(ErrorKind::Interrupted.into());
                }
                done => done?,
            }
        }
        let n = to.len().min(self.left.len());
        to[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        self.given += n as u64;
        Ok(n)
    }

    /// Only to where it is.
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match to {
            SeekFrom::Start(n) if n == self.given => Ok(n),
            SeekFrom::Current(0) => Ok(self.given),
            _ => Err(ErrorKind::Unsupported.into()),
        }
    }

    fn size(&self) -> Option<u64> {
        None
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.forget();
    }
}

impl Saved {
    /// The folder of its pieces, when it is a stream.
    pub fn piece_folder(&self) -> Option<PathBuf> {
        self.stream.then(|| self.pieces())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    /// A small web server on this computer. Gives any part of its files, unless told otherwise.
    pub struct Site {
        pub address: String,
        pub sent: Arc<AtomicU64>,
        pub asked: Arc<AtomicUsize>,
        /// Every answer is cut off after so many bytes, once.
        pub cut: Arc<AtomicU64>,
        pub slow: Arc<AtomicU64>,
        pub off: Arc<AtomicBool>,
        /// Connections at a time, 0 for any number. The others are turned away.
        pub most: Arc<AtomicUsize>,
        pub open: Arc<AtomicUsize>,
        pub highest: Arc<AtomicUsize>,
        /// 1 gives another file of the same size at every link.
        pub version: Arc<AtomicUsize>,
    }

    struct Guest(Arc<AtomicUsize>);

    impl Drop for Guest {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Relaxed);
        }
    }

    /// Some links are special: "?steps" refuses more than YouTube gives at a time, "?old" has run
    /// out, "?nosize" does not tell the size, "?login" wants a name and a
    /// password, "?named" gives the file another name.
    pub fn site(files: Vec<(&'static str, &'static str, Vec<u8>)>, ranges: bool) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = Site {
            address: format!("http://{}", listener.local_addr().unwrap()),
            sent: Default::default(),
            asked: Default::default(),
            cut: Default::default(),
            slow: Default::default(),
            off: Default::default(),
            most: Default::default(),
            open: Default::default(),
            highest: Default::default(),
            version: Default::default(),
        };
        let files = Arc::new(files);
        let (most_open, open, highest, version) = (site.most.clone(), site.open.clone(), site.highest.clone(), site.version.clone());
        let (sent, asked, cut, slow, off) = (site.sent.clone(), site.asked.clone(), site.cut.clone(), site.slow.clone(), site.off.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (files, sent, asked, cut, slow, off) = (files.clone(), sent.clone(), asked.clone(), cut.clone(), slow.clone(), off.clone());
                let (most_open, open, highest, version) = (most_open.clone(), open.clone(), highest.clone(), version.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut out = stream;
                    let mut line = String::new();
                    reader.read_line(&mut line).ok()?;
                    let path = line.split(' ').nth(1)?.to_owned();
                    let (mut range, mut only_if, mut signed) = (None, None, false);
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).ok()?;
                        if line.trim().is_empty() {
                            break;
                        }
                        if let Some(r) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            let (a, b) = r.trim().split_once('-')?;
                            range = Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()));
                        }
                        if let Some(tag) = line.to_ascii_lowercase().strip_prefix("if-range: ") {
                            only_if = Some(tag.trim().to_owned());
                        }
                        // "me:secret"
                        signed |= line.trim().ends_with("Basic bWU6c2VjcmV0");
                    }
                    if off.load(Relaxed) {
                        return None;
                    }
                    asked.fetch_add(1, Relaxed);
                    let Some((_, kind, bytes)) = files.iter().find(|f| f.0 == path.split('?').next().unwrap_or("")) else {
                        out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
                        return None;
                    };
                    if path.ends_with("?login") && !signed {
                        out.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
                        return None;
                    }
                    let much = |r: (usize, Option<usize>)| r.1.is_none_or(|b| (b + 1 - r.0) as u64 > STEP[1]);
                    if path.ends_with("?old") || path.ends_with("?steps") && range.is_none_or(much) {
                        out.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
                        return None;
                    }
                    let here = open.fetch_add(1, Relaxed) + 1;
                    let _guest = Guest(open.clone());
                    let limit = most_open.load(Relaxed);
                    if limit > 0 && here > limit {
                        out.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
                        return None;
                    }
                    highest.fetch_max(here, Relaxed);
                    let version = version.load(Relaxed);
                    let other: Vec<u8>;
                    let bytes = if version > 0 { other = bytes.iter().map(|b| !b).collect(); &other } else { bytes };
                    let tag = format!("\"{}-{version}\"", bytes.len());
                    if path.ends_with("?nosize") {
                        write!(out, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n").ok()?;
                        out.write_all(bytes).ok()?;
                        let _ = out.shutdown(std::net::Shutdown::Write);
                        let _ = reader.read(&mut [0; 16]);
                        return None;
                    }
                    if path.ends_with("?named") {
                        range = None;
                    }
                    let head = match range.filter(|_| ranges && only_if.is_none_or(|t| t == tag)) {
                        Some((a, b)) => {
                            let b = b.map_or(bytes.len(), |b| (b + 1).min(bytes.len()));
                            write!(out, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{}/{}\r\n", b - 1, bytes.len()).ok()?;
                            (a, b)
                        }
                        None => {
                            write!(out, "HTTP/1.1 200 OK\r\n").ok()?;
                            (0, bytes.len())
                        }
                    };
                    if path.ends_with("?named") {
                        write!(out, "Content-Disposition: attachment; filename=\"x\"; filename*=UTF-8''..%2F..%2FThe%20%E2%82%AC%20book.pdf\r\n").ok()?;
                    }
                    write!(out, "Content-Type: {kind}\r\nContent-Length: {}\r\nETag: {tag}\r\nConnection: close\r\n\r\n", head.1 - head.0).ok()?;
                    let mut most = match cut.swap(0, Relaxed) {
                        0 => usize::MAX,
                        n => n as usize,
                    };
                    for chunk in bytes[head.0..head.1].chunks(16 << 10) {
                        let chunk = &chunk[..chunk.len().min(most)];
                        out.write_all(chunk).ok()?;
                        sent.fetch_add(chunk.len() as u64, Relaxed);
                        most -= chunk.len();
                        if most == 0 || off.load(Relaxed) {
                            return None;
                        }
                        let wait = slow.load(Relaxed);
                        if wait > 0 {
                            std::thread::sleep(Duration::from_micros(wait));
                        }
                    }
                    let _ = out.flush();
                    let mut rest = [0; 16];
                    let _ = out.shutdown(std::net::Shutdown::Write);
                    let _ = reader.read(&mut rest);
                    Some(())
                });
            }
        });
        site
    }

    /// It lives as long as the process, its files as long as the folder.
    pub fn store_in(folder: &Path) -> &'static Store {
        Store::new(folder.join("home"), Some(folder.join("saved")))
    }

    fn new_store(name: &str) -> (Scratch, &'static Store) {
        let folder = Scratch::new(&format!("links {name}"));
        let store = store_in(&folder);
        (folder, store)
    }

    pub fn data(size: usize) -> Vec<u8> {
        let mut n = 7u64;
        (0..size).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (n >> 33) as u8 }).collect()
    }

    fn read(body: &mut dyn Body, at: u64, size: usize) -> Result<Vec<u8>, Error> {
        body.seek(SeekFrom::Start(at))?;
        let mut all = vec![0; size];
        let mut n = 0;
        while n < size {
            match body.read(&mut all[n..]) {
                Ok(0) => break,
                Ok(more) => n += more,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        all.truncate(n);
        Ok(all)
    }

    fn file(opened: Result<Opened, String>) -> Box<dyn Body> {
        match opened.unwrap() {
            Opened::File(body) => body,
            _ => panic!("a stream"),
        }
    }

    #[track_caller]
    fn until(mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "too slow");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// What has come of a stream counts, also when nothing of it was joined yet.
    #[test]
    fn pieces_that_are_here_count() {
        let folder = Scratch::new("pieces");
        let saved = Saved { url: "https://count.example/a.m3u8".into(), file: folder.join("a.mkv"), stream: true, ..Default::default() };
        std::fs::create_dir_all(saved.pieces()).unwrap();
        let list: String = (0..10).map(|i| format!("#EXTINF:4,\n{i}.ts\n")).collect();
        note_list(&format!("#EXTM3U\n{list}#EXT-X-ENDLIST\n"), &saved.url);
        for i in 0..3 {
            std::fs::write(saved.pieces().join(piece_name(&format!("https://count.example/{i}.ts"), (0, None))), "x").unwrap();
        }
        // One that is still being written, and one of another film.
        std::fs::write(saved.pieces().join("other.new"), "x").unwrap();
        assert_eq!(saved.stream_share(), 0.3);
        assert_eq!(saved.pieces_here(), [(0.0, 0.3)]);
        // After a jump.
        std::fs::write(saved.pieces().join(piece_name("https://count.example/7.ts", (0, None))), "x").unwrap();
        assert_eq!(saved.pieces_here(), [(0.0, 0.3), (0.7, 0.8)]);
        std::fs::remove_file(saved.pieces().join(piece_name("https://count.example/7.ts", (0, None)))).unwrap();
        assert_eq!(Saved { share: 0.5, ..saved.clone() }.stream_share(), 0.5);
        assert!(!saved.stirs());
        stir(Some(&saved.pieces()));
        assert!(saved.stirs());
    }

    #[test]
    fn ranges_join() {
        let mut r = Ranges::default();
        r.add(10, 20);
        r.add(30, 40);
        assert_eq!((r.run(15), r.run(20), r.run(5)), (5, 0, 0));
        assert_eq!(r.missing(0, 50), Some((0, 10)));
        assert_eq!(r.missing(12, 50), Some((20, 30)));
        assert_eq!(r.missing(35, 50), Some((40, 50)));
        r.add(20, 30);
        assert_eq!(r, Ranges(vec![(10, 40)]));
        r.add(0, 100);
        assert_eq!((r.total(), r.missing(0, 100)), (100, None));
        r.add(200, 200);
        assert_eq!(r.0.len(), 1);
    }

    /// Plays from the middle first, goes on after the connection is lost and after it was closed,
    /// and ends with the whole file.
    #[test]
    fn saves_what_it_plays() {
        let (_folder, store) = new_store("plays");
        let film = data(12 << 20);
        let site = site(vec![("/films/My%20film.mp4", "video/mp4", film.clone())], true);
        let url = format!("{}/films/My%20film.mp4?key=1", site.address);
        site.slow.store(400, Relaxed);
        site.cut.store(1 << 20, Relaxed);
        let never = AtomicBool::new(false);
        let mut body = file(store.open(&url, &never));
        assert_eq!(read(&mut *body, 0, 1000).unwrap(), film[..1000]);
        let start = Instant::now();
        assert_eq!(read(&mut *body, 9 << 20, 5000).unwrap(), film[9 << 20..][..5000]);
        assert!(start.elapsed() < Duration::from_millis(1500), "the part that is watched comes first: {:?}", start.elapsed());
        let saved = store.find(&url).unwrap();
        assert!(saved.part().exists() && !saved.file.exists() && saved.name == "My film.mp4");
        drop(body);
        until(|| lock(&store.live).is_empty());
        let had = store.find(&url).unwrap().have();
        assert!(had > 0 && had < film.len() as u64);

        // Under a new key the same file goes on.
        site.slow.store(0, Relaxed);
        let before = site.sent.load(Relaxed);
        let url = format!("{}/films/My%20film.mp4?key=2", site.address);
        let mut body = file(store.open(&url, &never));
        until(|| store.finished(&url).is_some());
        assert!(site.sent.load(Relaxed) - before < film.len() as u64 - had + (4 << 20), "nothing is fetched twice");
        assert_eq!(read(&mut *body, 5 << 20, 5000).unwrap(), film[5 << 20..][..5000]);
        assert!(std::fs::read(store.finished(&url).unwrap()).unwrap() == film);
        // From now on the site is not needed.
        site.off.store(true, Relaxed);
        assert_eq!(read(&mut *file(store.open(&url, &never)), 100, 50).unwrap(), film[100..150]);
        assert_eq!(store.saved().len(), 1);
        drop(body);
        store.delete(&url).unwrap();
        assert!(store.saved().is_empty() && !saved.file.exists());
    }

    /// After a pause nothing comes, what is here can be read, and then it goes on.
    #[test]
    fn pauses() {
        let (_folder, store) = new_store("pause");
        let film = data(6 << 20);
        let site = site(vec![("/p.mp4", "video/mp4", film.clone())], true);
        site.slow.store(3000, Relaxed);
        let url = format!("{}/p.mp4", site.address);
        let mut body = file(store.open(&url, &AtomicBool::new(false)));
        read(&mut *body, 0, 1000).unwrap();
        links::pause(&url);
        until(|| lock(&lock(&store.live)[&url].state).workers.is_empty());
        let had = store.progress(&url).unwrap().have;
        std::thread::sleep(Duration::from_millis(300));
        assert!(store.progress(&url).unwrap().have == had && had < film.len() as u64 && store.is_open(&url));
        assert_eq!(read(&mut *body, 500, 100).unwrap(), film[500..600]);
        let (_, size, run) = store.peek(&url).unwrap();
        assert!(size == film.len() as u64 && run(500) == had - 500 && run(5 << 20) == 0);
        body.seek(SeekFrom::Start(5 << 20)).unwrap();
        assert_eq!(body.read(&mut [0; 9]).unwrap_err().kind(), ErrorKind::Interrupted);
        site.slow.store(0, Relaxed);
        links::pause_flag(&url).store(false, Relaxed);
        store.start(&url);
        assert_eq!(read(&mut *body, 5 << 20, 100).unwrap(), film[5 << 20..][..100]);
        until(|| store.finished(&url).is_some());
        assert!(std::fs::read(store.finished(&url).unwrap()).unwrap() == film);
    }

    /// Some sites give the whole file only, from its start.
    #[test]
    fn copes_with_simple_sites() {
        let (_folder, store) = new_store("simple");
        let film = data(3 << 20);
        let site = site(vec![("/a", "audio/mpeg", film.clone()), ("/page", "text/html; charset=utf-8", b"<html>".to_vec())], false);
        let never = AtomicBool::new(false);
        let url = format!("{}/a", site.address);
        let mut body = file(store.open(&url, &never));
        assert_eq!(read(&mut *body, 2 << 20, 5000).unwrap(), film[2 << 20..][..5000]);
        until(|| store.finished(&url).is_some());
        assert!(store.finished(&url).unwrap().ends_with("a.mp3"));
        let why = |path: &str| store.open(&format!("{}{path}", site.address), &never).err().unwrap();
        assert!(why("/page").contains("web page") && why("/none").contains("nothing at this link"));
        site.off.store(true, Relaxed);
        assert!(why("/other").contains("could not be reached"));
    }

    /// The connection is lost for longer, then comes back.
    #[test]
    fn says_when_it_is_cut_off() {
        let (_folder, store) = new_store("lost");
        let film = data(6 << 20);
        let site = site(vec![("/f.mkv", "video/x-matroska", film.clone())], true);
        site.slow.store(2000, Relaxed);
        let url = format!("{}/f.mkv", site.address);
        let mut body = file(store.open(&url, &AtomicBool::new(false)));
        read(&mut *body, 0, 1000).unwrap();
        site.off.store(true, Relaxed);
        assert!(read(&mut *body, 5 << 20, 1000).is_err());
        (site.off.store(false, Relaxed), site.slow.store(0, Relaxed));
        body.try_again();
        assert_eq!(read(&mut *body, 5 << 20, 1000).unwrap(), film[5 << 20..][..1000]);
        until(|| store.finished(&url).is_some());
        assert!(std::fs::read(store.finished(&url).unwrap()).unwrap() == film);
    }

    fn hold(store: &'static Store, url: &str, connections: usize, wish: &Wish) -> Hold {
        match store.hold(url, connections, wish, &AtomicBool::new(false)).unwrap() {
            Held::File(hold) => hold,
            Held::Stream => panic!("a stream"),
        }
    }

    fn is_file(store: &Store, url: &str, bytes: &[u8]) -> bool {
        store.finished(url).is_some_and(|f| std::fs::read(f).unwrap() == bytes)
    }

    /// Over many connections, ended in the middle as if the program was killed, and gone on by another.
    #[test]
    fn many_connections_make_one_file() {
        let (_folder, store) = new_store("many");
        let film = data(24 << 20);
        let site = site(vec![("/big.zip", "application/zip", film.clone())], true);
        site.slow.store(6000, Relaxed);
        let url = format!("{}/big.zip", site.address);
        let wish = Wish { folder: store.home.parent().unwrap().join("to"), ..Default::default() };
        let held = hold(store, &url, 8, &wish);
        // Those open now: the most there ever were may count the first look too, which the site sees end a little late.
        until(|| site.open.load(Relaxed) == 8 && store.progress(&url).unwrap().have > 9 << 20);
        let (_, lines) = store.map(&url);
        assert!(lines.len() == 8 && lines.iter().all(|l| l.from <= l.at && l.at <= l.to), "{lines:?}");
        store.note_all();
        // What another program would find.
        let again = Store::new(store.home.clone(), None);
        let had = again.find(&url).unwrap().have();
        assert!(had > 0 && !again.find(&url).unwrap().done);
        site.off.store(true, Relaxed);
        std::mem::forget(held);
        std::thread::sleep(Duration::from_millis(300));
        (site.off.store(false, Relaxed), site.slow.store(0, Relaxed));
        let before = site.sent.load(Relaxed);
        links::pause(&url);
        std::thread::sleep(Duration::from_millis(300));
        links::go_on(&url);
        let _held = hold(again, &url, 5, &wish);
        until(|| again.finished(&url).is_some());
        assert!(is_file(again, &url, &film));
        assert!(site.sent.load(Relaxed) - before < film.len() as u64 - had + (6 << 20), "only what is missing is fetched");
        let file = again.finished(&url).unwrap();
        assert_eq!(file, wish.folder.join("big.zip"));
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", file.display())).unwrap().contains("ZoneId=3"));
    }

    #[test]
    fn keeps_to_what_a_site_allows() {
        let (_folder, store) = new_store("few");
        let film = data(12 << 20);
        let site = site(vec![("/f.bin", "application/octet-stream", film.clone())], true);
        site.slow.store(1500, Relaxed);
        site.most.store(2, Relaxed);
        site.cut.store(1 << 20, Relaxed);
        let url = format!("{}/f.bin", site.address);
        let held = hold(store, &url, 8, &Wish::default());
        until(|| store.finished(&url).is_some());
        assert!(is_file(store, &url, &film) && held.error().is_none() && site.highest.load(Relaxed) == 2);
        // Turned away each time, it would ask far more often.
        assert!(site.asked.load(Relaxed) < 60, "{}", site.asked.load(Relaxed));
    }

    /// Two different files must never become one.
    #[test]
    fn notices_another_file() {
        let (_folder, store) = new_store("other");
        let film = data(8 << 20);
        let site = site(vec![("/f.iso", "application/octet-stream", film.clone())], true);
        site.slow.store(4000, Relaxed);
        let url = format!("{}/f.iso", site.address);
        let held = hold(store, &url, 4, &Wish::default());
        until(|| store.progress(&url).unwrap().have > 2 << 20);
        drop(held);
        until(|| lock(&store.live).is_empty());
        assert!(store.find(&url).unwrap().have() > 0);
        (site.version.store(1, Relaxed), site.slow.store(0, Relaxed));
        let why = match store.hold(&url, 4, &Wish::default(), &AtomicBool::new(false)) {
            Err(why) => why,
            Ok(Held::File(held)) => {
                until(|| held.error().is_some());
                held.error().unwrap()
            }
            _ => panic!(),
        };
        assert!(why.contains("another file at this link") && store.finished(&url).is_none(), "{why}");
        until(|| lock(&store.live).is_empty());
        store.start_over(&url);
        let _held = hold(store, &url, 4, &Wish::default());
        until(|| store.finished(&url).is_some());
        assert!(is_file(store, &url, &film.iter().map(|b| !b).collect::<Vec<_>>()));
    }

    #[test]
    fn signs_in_and_takes_names_and_sizes_as_they_come() {
        let (_folder, store) = new_store("special");
        let film = data(3 << 20);
        let site = site(vec![("/f.bin", "application/octet-stream", film.clone())], true);
        let link = |end: &str| format!("{}/f.bin?{end}", site.address);
        let never = AtomicBool::new(false);

        let why = Store::probe(&link("login"), &Access::default(), &never).unwrap_err();
        assert!(why.contains("a name and a password"), "{why}");
        let access = Access { user: "me".into(), password: "secret".into(), ..Default::default() };
        assert_eq!(Store::probe(&link("login"), &access, &never).unwrap().size, Some(film.len() as u64));
        let _a = hold(store, &link("login"), 3, &Wish { access: access.clone(), ..Default::default() });
        until(|| is_file(store, &link("login"), &film));
        let list = std::fs::read_to_string(store.home.join("links.json")).unwrap();
        assert!(!list.contains("secret") && store.access(&link("login")) == access, "a password is not written down plainly");

        // A name must not lead out of the folder.
        assert_eq!(Store::probe(&link("named"), &Access::default(), &never).unwrap().name, "The € book.pdf");
        let _b = hold(store, &link("named"), 3, &Wish::default());
        until(|| is_file(store, &link("named"), &film));
        assert_eq!(store.finished(&link("named")).unwrap(), store.folder().join("The € book.pdf"));

        let found = Store::probe(&link("nosize"), &Access::default(), &never).unwrap();
        assert!(found.size.is_none() && !found.parts);
        let _c = hold(store, &link("nosize"), 3, &Wish::default());
        until(|| is_file(store, &link("nosize"), &film));
    }

    /// A sound file with a tone, or with noise so that every part differs.
    fn wave(seconds: usize, seed: u32) -> Vec<u8> {
        let (rate, mut n) = (48_000u32, seed);
        let body: Vec<u8> = (0..rate as usize * seconds * 2).flat_map(|_| {
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            ((n >> 18) as i16 - 8192).to_le_bytes()
        }).collect();
        let mut all = b"RIFF".to_vec();
        all.extend((body.len() as u32 + 36).to_le_bytes());
        all.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        all.extend(rate.to_le_bytes());
        all.extend((rate * 4).to_le_bytes());
        all.extend(b"\x04\0\x10\0data");
        all.extend((body.len() as u32).to_le_bytes());
        all.extend(body);
        all
    }

    /// Two sounds take the place of a film and its sound: the same to FFmpeg, and easily made.
    fn two_parts(id: &str, site: &Site, films: [&[u8]; 2], end: &str) -> String {
        let piece = |n: usize| sites::Piece {
            tag: n.to_string(),
            address: format!("{}/{n}?{end}", site.address),
            end: ["wav", "wave"][n].into(),
            size: films[n].len() as u64,
            height: 720,
            ..Default::default()
        };
        let link = format!("https://www.youtube.com/watch?v={id}");
        sites::keep(sites::Page { link: link.clone(), title: format!("Film {id}"), author: "Someone".into(), films: vec![piece(0)], sounds: vec![piece(1)], ..Default::default() });
        sites::with(&link, "1080p")
    }

    fn sound_in(file: &Path, stream: usize) -> Vec<u8> {
        let mut input = super::super::ffmpeg::Input::open(&file.to_string_lossy(), &Default::default()).unwrap();
        let mut all = Vec::new();
        while let Ok(packet) = input.read() {
            let p = packet.get();
            if p.stream_index as usize == stream {
                all.extend_from_slice(unsafe { std::slice::from_raw_parts(p.data, p.size as usize) });
            }
        }
        all
    }

    #[test]
    fn a_film_in_two_files_becomes_one() {
        let (_folder, store) = new_store("two");
        let films = [wave(70, 1), wave(70, 2)];
        let site = site(vec![("/0", "video/mp4", films[0].clone()), ("/1", "audio/mp4", films[1].clone())], true);
        let link = two_parts("aaaaaaaaaaa", &site, [&films[0], &films[1]], "steps");
        let size = (films[0].len() + films[1].len()) as u64;
        assert!(films[0].len() as u64 > STEP[1], "more than one step");
        site.slow.store(3_000, Relaxed);

        // It begins, is paused, and is closed.
        let held = hold(store, &link, 6, &Wish::default());
        until(|| store.progress(&link).is_some_and(|p| p.have > size / 10 && p.size == size));
        assert!(store.is_open(&link) && store.saved().len() == 1 && store.map(&link).1.len() > 2, "several connections");
        until(|| !store.map(&link).0.is_empty());
        drop(held);
        until(|| !store.is_open(&link));
        let saved = store.find(&link).unwrap();
        assert!((size / 10..size).contains(&saved.have()) && saved.name == "Film aaaaaaaaaaa.mkv", "{}", saved.name);
        store.save(&store.saved());
        let store = Store::new(store.home.clone(), store.folder.clone());
        assert_eq!(store.find(&link).unwrap().have(), saved.have());

        // The addresses have run out meanwhile, and new ones are asked for.
        site.sent.store(0, Relaxed);
        two_parts("aaaaaaaaaaa", &site, [&films[0], &films[1]], "old");
        let held = hold(store, &link, 6, &Wish::default());
        two_parts("aaaaaaaaaaa", &site, [&films[0], &films[1]], "steps");
        site.slow.store(0, Relaxed);
        until(|| store.finished(&link).is_some());
        assert_eq!(held.error(), None);
        assert!(site.sent.load(Relaxed) < size - saved.have() + (8 << 20), "what was here is not fetched again");
        let file = store.finished(&link).unwrap();
        for (n, film) in films.iter().enumerate() {
            assert!(sound_in(&file, n) == film[44..], "part {n}");
        }
        let input = super::super::ffmpeg::Input::open(&file.to_string_lossy(), &Default::default()).unwrap();
        assert_eq!((input.note(None, c"title").as_deref(), input.streams().len()), (Some("Film aaaaaaaaaaa"), 2));
        drop((input, held));
        until(|| !store.is_open(&link));
        assert!(!saved.pieces().exists() && !saved.part().exists());
        store.delete(&link).unwrap();
        assert!(!file.exists() && store.is_empty());
    }

    /// `TOOLBOX_LINK="https://... https://..." cargo test loads_from_a_site -- --ignored --nocapture`
    /// loads each for 40 seconds at most, and looks at what came.
    #[test]
    #[ignore]
    fn loads_from_a_site() {
        let store = super::store();
        assert!(store.home.starts_with(std::env::temp_dir()) && store.is_empty(), "not the store of the user");
        let connections = std::env::var("TOOLBOX_LINES").ok().and_then(|n| n.parse().ok()).unwrap_or(8);
        for link in std::env::var("TOOLBOX_LINK").unwrap().split(' ') {
            let link = sites::tidy(link).unwrap();
            let start = Instant::now();
            let held = match store.hold(&link, connections, &Wish { titles: "en".into(), ..Default::default() }, &AtomicBool::new(false)) {
                Ok(Held::File(held)) => held,
                Ok(Held::Stream) => {
                    let ready = start.elapsed();
                    let saved = store.find(&link).unwrap();
                    // Stopped after a moment, then gone on with.
                    let first = join::join(&saved, &Default::default(), || start.elapsed() < ready + Duration::from_secs(5)).is_some();
                    let pieces = || std::fs::read_dir(saved.pieces()).map_or(0, |d| d.count());
                    println!("whole at once: {first}, {} pieces are here", pieces());
                    let again = Instant::now();
                    let done = first || join::join(&saved, &Default::default(), || start.elapsed() < Duration::from_secs(50)).is_some();
                    println!("then {:.1?} more", again.elapsed());
                    let now = store.find(&link).unwrap();
                    println!("{}: a stream, begun after {ready:.1?}, whole: {done}, {} MB, {:.0}% after {:.1?}", now.name, now.size >> 20, now.share * 100.0, start.elapsed());
                    if let Some(file) = store.finished(&link) {
                        let input = super::super::ffmpeg::Input::open(&file.to_string_lossy(), &Default::default()).unwrap();
                        println!("  {:?} s, title {:?}, {:?}, {:?}", input.duration(), input.note(None, c"title"), (0..input.streams().len()).map(|i| input.parameters(i).unwrap().format()).collect::<Vec<_>>(), super::super::subs::beside(&file.to_string_lossy()));
                    }
                    continue;
                }
                Err(why) => { println!("{link}: {why}"); continue }
            };
            let ready = start.elapsed();
            let (mut most, mut told) = (0, Instant::now());
            while store.finished(&link).is_none() && held.error().is_none() && start.elapsed() < Duration::from_secs(40) {
                std::thread::sleep(Duration::from_millis(100));
                most = most.max(store.progress(&link).map_or(0, |p| p.speed));
                if std::env::var("TOOLBOX_LINES").is_ok() && told.elapsed() > Duration::from_secs(2) {
                    told = Instant::now();
                    let (have, lines) = store.map(&link);
                    let lines: Vec<_> = lines.iter().map(|l| format!("{:.1}-{:.1}-{:.1} {}K", l.from as f32 / 1e6, l.at as f32 / 1e6, l.to as f32 / 1e6, l.speed >> 10)).collect();
                    println!("{:.0?} {:?} {lines:?} {:?}", start.elapsed(), have.iter().map(|h| (h.0 / 100_000, h.1 / 100_000)).collect::<Vec<_>>(), news());
                }
            }
            let saved = store.find(&link).unwrap();
            println!("{}: {} of {} MB, begun after {ready:.1?}, now {:.1?}, at most {} KB/s, {:?}, {:?}", saved.name, store.progress(&link).map_or(saved.have(), |p| p.have) >> 20, saved.size >> 20, start.elapsed(), most >> 10, held.error(), news());
            if let Some(file) = store.finished(&link) {
                match super::super::ffmpeg::Input::open(&file.to_string_lossy(), &Default::default()) {
                    Ok(input) => println!("  {:?} s, title {:?}, {:?}", input.duration(), input.note(None, c"title"), (0..input.streams().len()).map(|i| input.parameters(i).unwrap().format()).collect::<Vec<_>>()),
                    Err(code) => println!("  no film: {code}"),
                }
                println!("  beside it: {:?}", super::super::subs::beside(&file.to_string_lossy()));
            }
        }
        // Only what was loaded here is taken away.
        store.saved().iter().for_each(|s| store.delete(&s.url).unwrap());
    }

    #[test]
    fn a_film_in_two_files_plays_while_it_comes() {
        use super::super::ffmpeg::{AVERROR_EOF, AVMEDIA_TYPE_AUDIO, Input};
        let (_folder, store) = new_store("side");
        let films = [wave(60, 3), wave(60, 4)];
        let site = site(vec![("/0", "video/mp4", films[0].clone()), ("/1", "audio/mp4", films[1].clone())], true);
        let link = two_parts("bbbbbbbbbbb", &site, [&films[0], &films[1]], "steps");
        site.slow.store(1_000, Relaxed);
        let stop: Arc<AtomicBool> = Default::default();
        let Ok(Opened::Pair(bodies)) = store.open(&link, &stop) else { panic!("not two") };
        let mut all = bodies.into_iter().map(|b| Input::arriving(b, "x.wav", &stop).unwrap());
        let mut input = all.next().unwrap();
        input.beside(all.next().unwrap());
        assert_eq!((input.streams().len(), input.best(AVMEDIA_TYPE_AUDIO), input.duration().unwrap().round()), (2, Some(0), 60.0));
        // Both come in the order of time.
        let next = |input: &mut Input| {
            let packet = input.read()?;
            Ok::<_, i32>((packet.get().stream_index as usize, packet.get().pts as f64 / 48000.0))
        };
        let (mut seen, mut time) = ([0u32; 2], 0.0);
        for _ in 0..200 {
            let (stream, at) = next(&mut input).unwrap();
            seen[stream] += 1;
            assert!(at >= time - 0.001, "{at} after {time}");
            time = at;
        }
        assert!(seen[0].abs_diff(seen[1]) <= 2, "{seen:?}");
        // A place far ahead is fetched first.
        assert!(input.seek(50.0));
        let places: Vec<_> = (0..4).map(|_| next(&mut input).unwrap()).collect();
        assert!(places.iter().all(|p| (49.0..51.0).contains(&p.1)) && places.iter().any(|p| p.0 == 1), "{places:?}");
        assert!(store.find(&link).is_some_and(|s| !s.done), "it was played before it was here");
        // Only one of them.
        input.only(|i| i == 1);
        assert!(input.seek(59.0));
        site.slow.store(0, Relaxed);
        let mut count = 0;
        let end = loop {
            match next(&mut input) {
                Ok((stream, _)) => { assert_eq!(stream, 1); count += 1 }
                Err(code) => break code,
            }
        };
        assert!(end == AVERROR_EOF && count > 5);
        // Meanwhile the rest comes, and the file is made though the player still reads.
        until(|| store.finished(&link).is_some());
        drop(input);
    }

    #[test]
    fn a_film_in_two_files_can_be_moved_and_begun_anew() {
        let (_folder, store) = new_store("movetwo");
        let films = [wave(20, 5), wave(20, 6)];
        let site = site(vec![("/0", "video/mp4", films[0].clone()), ("/1", "audio/mp4", films[1].clone())], true);
        let link = two_parts("ccccccccccc", &site, [&films[0], &films[1]], "steps");
        site.slow.store(4_000, Relaxed);
        let some = || {
            let held = hold(store, &link, 3, &Wish { name: "My: film.mp4".into(), ..Default::default() });
            until(|| store.progress(&link).is_some_and(|p| p.have > 2 << 20));
            drop(held);
            until(|| !store.is_open(&link));
            store.find(&link).unwrap()
        };
        let before = some();
        assert_eq!(before.name, "My  film.mkv");
        let to = store.folder().join("else where");
        store.move_to(&link, &to).unwrap();
        let after = store.find(&link).unwrap();
        assert!(!before.pieces().exists() && after.pieces().starts_with(&to) && after.have() == before.have());
        assert!(after.parts.iter().all(|p| p.part().exists() && p.part().starts_with(&to)));
        store.start_over(&link);
        assert_eq!(store.find(&link).unwrap().have(), 0);
        some();
        // Taken off the list and put back, it goes on where it was.
        let kept = store.forget(&link).unwrap();
        assert!(store.is_empty());
        store.put_back(kept);
        site.slow.store(0, Relaxed);
        let _held = hold(store, &link, 3, &Wish::default());
        until(|| store.finished(&link).is_some());
        let file = store.finished(&link).unwrap();
        assert!(sound_in(&file, 1) == films[1][44..] && file.starts_with(&to));
    }

    #[test]
    fn keeps_to_its_limit() {
        let (_folder, store) = new_store("limit");
        let film = data(3 << 20);
        let site = site(vec![("/f.bin", "application/octet-stream", film.clone())], true);
        let url = format!("{}/f.bin", site.address);
        let start = Instant::now();
        let held = hold(store, &url, 4, &Wish::default());
        held.set_limit(1 << 20);
        until(|| store.finished(&url).is_some());
        let time = start.elapsed().as_secs_f32();
        assert!((1.6..5.0).contains(&time) && is_file(store, &url, &film), "{time}");
    }
}
