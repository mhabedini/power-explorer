//! New versions. Once a day the program asks GitHub, where its releases are, whether there is a newer one. What is new stands in
//! the text of each release (see `CHANGELOG.md`), and is shown before anything is downloaded. On the word of the user the setup of
//! the new version is downloaded, compared with the checksum that GitHub has for it, and started with `--update`: it closes this
//! program, puts the new one in its place, and opens that.

use crate::downloads::sums::{self, Counter, Sum};
use crate::install::Place;
use crate::media::web;
use crate::payload::Payload;
use crate::{places, tray, win};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The page of all versions, for a program that was not installed.
pub const PAGE: &str = "https://github.com/mhabedini/power-explorer/releases";
const LIST: &str = "https://api.github.com/repos/mhabedini/power-explorer/releases?per_page=30";
const FROM: &str = "https://github.com/";
const SETUP: &str = "PowerExplorerSetup.exe";
/// The word with which the setup of the new version starts.
pub const WORD: &str = "--update";

const DAY: u64 = 24 * 60 * 60;
/// Without a byte for this long the connection is taken for dead.
const SILENCE: Duration = Duration::from_secs(30);
/// No list of releases and no setup is larger.
const MOST_LIST: usize = 8 << 20;
const MOST_SETUP: u64 = 1 << 30;

// --- Versions ---

/// Three numbers, and whether it is the finished version, which comes after its betas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3], bool);

impl Version {
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches(['v', 'V']);
        let (numbers, rest) = text.split_once(['-', '+']).map_or((text, None), |(n, r)| (n, Some(r)));
        let mut parts = numbers.split('.').map(|n| n.parse().ok());
        let three = [parts.next()??, parts.next()??, parts.next()??];
        (parts.next().is_none()).then_some(Self(three, rest.is_none()))
    }

    fn own() -> Self {
        Self::read(env!("CARGO_PKG_VERSION")).unwrap_or(Self([0; 3], true))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

// --- What is new ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    New,
    Better,
    Fixed,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::New, Kind::Better, Kind::Fixed];

    fn of(heading: &str) -> Option<Self> {
        let heading = heading.trim().trim_end_matches(':').to_lowercase();
        match heading.as_str() {
            "new" | "new features" | "added" => Some(Kind::New),
            "better" | "improved" | "changed" => Some(Kind::Better),
            "fixed" | "fixes" => Some(Kind::Fixed),
            _ => None,
        }
    }
}

/// One thing that changed. In the text it is a line like "- **Title.** What it does."
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: Kind,
    pub title: String,
    pub text: String,
}

/// The changes in the text of a release: the lists below the headings New, Better and Fixed. Everything else is left out.
pub fn changes(body: &str) -> Vec<Change> {
    let mut kind = None;
    let mut found: Vec<(Kind, String)> = Vec::new();
    let mut open = false;
    for line in body.lines() {
        let text = line.trim();
        if text.starts_with('#') {
            (kind, open) = (Kind::of(text.trim_start_matches('#')), false);
        } else if let Some(item) = text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
            open = kind.is_some();
            found.extend(kind.map(|k| (k, item.trim().to_owned())));
        } else if text.is_empty() {
            open = false;
        } else if open && let Some((_, last)) = found.last_mut() {
            // A long line goes on in the next one.
            last.push(' ');
            last.push_str(text);
        }
    }
    found.truncate(80);
    found.into_iter().map(|(kind, item)| Change::of(kind, &item)).filter(|c| !(c.title.is_empty() && c.text.is_empty())).collect()
}

impl Change {
    fn of(kind: Kind, item: &str) -> Self {
        let parted = item.strip_prefix("**").and_then(|i| i.split_once("**"));
        let (title, text) = parted.unwrap_or(("", item));
        let title = plain(title).trim_end_matches(['.', ':']).to_owned();
        Self { kind, title, text: plain(text.trim_start_matches([':', '.'])) }
    }
}

/// Without the signs of Markdown, and never endless.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    // Of a link only its words.
    while let Some((before, from)) = rest.split_once('[') {
        out.push_str(before);
        match from.split_once("](").and_then(|(words, to)| Some((words, to.split_once(')')?.1))) {
            Some((words, after)) => {
                out.push_str(words);
                rest = after;
            }
            None => {
                out.push('[');
                rest = from;
            }
        }
    }
    out.push_str(rest);
    let out = out.replace("**", "").replace('`', "");
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 400 { words.chars().take(399).collect::<String>() + "…" } else { words }
}

// --- The releases on GitHub ---

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    size: u64,
    /// Like "sha256:5a14…".
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    browser_download_url: String,
}

/// A version that is newer than this one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Next {
    pub version: String,
    /// Of all the versions that this one goes over, the newest first.
    pub changes: Vec<Change>,
    /// Its page on GitHub.
    pub page: String,
    pub size: u64,
    link: String,
    sha256: String,
}

impl Next {
    fn number(&self) -> Option<Version> {
        Version::read(&self.version)
    }

    pub fn of(&self, kind: Kind) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(move |c| c.kind == kind)
    }
}

/// The newest finished version above `own`, with what is new since `own`. One without its setup is not ready yet.
fn choose(all: Vec<Release>, own: Version, from: &str) -> Option<Next> {
    let mut newer: Vec<(Version, Release)> = all
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| Some((Version::read(&r.tag_name)?, r)))
        .filter(|(v, _)| v.1 && *v > own)
        .collect();
    newer.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
    let setup = |r: &Release| {
        let asset = r.assets.iter().find(|a| a.name == SETUP)?;
        let sum = asset.digest.as_deref()?.strip_prefix("sha256:")?.to_ascii_lowercase();
        let good = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) && asset.browser_download_url.starts_with(from);
        (good && (1..MOST_SETUP).contains(&asset.size)).then(|| (asset.browser_download_url.clone(), asset.size, sum))
    };
    let (at, (link, size, sha256)) = newer.iter().enumerate().find_map(|(i, (_, r))| Some((i, setup(r)?)))?;
    let (version, release) = &newer[at];
    let page = if release.html_url.starts_with(FROM) { release.html_url.clone() } else { PAGE.to_owned() };
    let changes = newer[at..].iter().flat_map(|(_, r)| changes(r.body.as_deref().unwrap_or_default())).take(120).collect();
    Some(Next { version: version.to_string(), changes, page, size, link, sha256 })
}

/// For a test the list comes from elsewhere, but only in a program that is kept apart from the user's, which installs nothing.
fn source() -> (String, &'static str) {
    let test = std::env::var("TOOLBOX_UPDATES").ok().filter(|_| places::is_apart());
    test.map_or((LIST.to_owned(), FROM), |list| (list, "http://127.0.0.1"))
}

/// Asks for it now, and waits for the answer. `Ok(None)` when this is the newest version.
fn ask(list: &str, from: &str, own: Version) -> Result<Option<Next>, String> {
    let away = |_| "GitHub could not be reached. Check your internet connection.".to_owned();
    let strange = || "GitHub does not answer as it should. Try again later.".to_owned();
    let all = web::runtime().block_on(async {
        let request = web::client().get(list).header("accept", "application/vnd.github+json").send();
        let mut answer = tokio::time::timeout(SILENCE, request).await.map_err(|_| away(()))?.map_err(|_| away(()))?;
        match answer.status().as_u16() {
            200 => {}
            404 => return Err("There is no version of Power Explorer on GitHub yet.".to_owned()),
            403 | 429 => return Err("GitHub gets too many requests from your internet address. Try again in some minutes.".to_owned()),
            _ => return Err(strange()),
        }
        let mut all = Vec::new();
        while let Some(chunk) = tokio::time::timeout(SILENCE, answer.chunk()).await.map_err(|_| away(()))?.map_err(|_| away(()))? {
            all.extend_from_slice(&chunk);
            if all.len() > MOST_LIST {
                return Err(strange());
            }
        }
        Ok(all)
    })?;
    let releases: Vec<Release> = serde_json::from_slice(&all).map_err(|_| strange())?;
    Ok(choose(releases, own, from))
}

// --- The setup of the new version ---

fn folder() -> PathBuf {
    places::data().join("update")
}

/// A file that nobody may change, rename or delete for as long as this is open. Reading and starting it is allowed.
pub fn hold(file: &Path) -> std::io::Result<File> {
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(file)
}

/// Whether the file is the one that GitHub has.
fn is_whole(file: &Path, next: &Next) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.len() == next.size) && sums::of(file, Sum::Sha256, |_| true).is_some_and(|s| s == next.sha256)
}

/// Downloads the setup, unless it is there already. `got` is told how many bytes there are, and says whether to go on.
/// An empty error means that the user stopped it.
fn fetch(next: &Next, folder: &Path, got: impl Fn(u64) -> bool) -> Result<(PathBuf, File), String> {
    let version = next.number().ok_or("GitHub does not answer as it should. Try again later.")?;
    let to = folder.join(format!("PowerExplorerSetup-{version}.exe"));
    let not_written = |e: std::io::Error| format!("The update could not be saved: {}", win::why(&e));
    if !is_whole(&to, next) {
        std::fs::create_dir_all(folder).map_err(not_written)?;
        let fresh = to.with_extension("new");
        let done = write(next, &fresh, got, not_written);
        if done.is_err() {
            let _ = std::fs::remove_file(&fresh);
        }
        done?;
        std::fs::rename(&fresh, &to).map_err(not_written)?;
    }
    // Looked at again once nobody can change it any more.
    let held = hold(&to).map_err(not_written)?;
    if is_whole(&to, next) && matches!(Payload::of(&to), Some(Payload::Packed { .. })) {
        return Ok((to, held));
    }
    drop(held);
    let _ = std::fs::remove_file(&to);
    Err("The update did not arrive as it is on GitHub, so it was deleted. Try again.".into())
}

fn write(next: &Next, to: &Path, got: impl Fn(u64) -> bool, not_written: impl Fn(std::io::Error) -> String) -> Result<(), String> {
    let away = || "The connection to GitHub broke off. Try again.".to_owned();
    let changed = || "The update did not arrive as it is on GitHub, so it was deleted. Try again.".to_owned();
    let mut file = File::create(to).map_err(&not_written)?;
    let mut sum = Counter::new(Sum::Sha256).ok_or_else(changed)?;
    let mut all = 0;
    web::runtime().block_on(async {
        let request = web::client().get(&next.link).send();
        let mut answer = tokio::time::timeout(SILENCE, request).await.map_err(|_| away())?.map_err(|_| away())?;
        if !answer.status().is_success() {
            return Err(away());
        }
        while let Some(chunk) = tokio::time::timeout(SILENCE, answer.chunk()).await.map_err(|_| away())?.map_err(|_| away())? {
            all += chunk.len() as u64;
            if all > next.size {
                return Err(changed());
            }
            sum.add(&chunk).ok_or_else(changed)?;
            file.write_all(&chunk).map_err(&not_written)?;
            if !got(all) {
                return Err(String::new());
            }
        }
        Ok(())
    })?;
    file.sync_all().map_err(&not_written)?;
    if all < next.size {
        return Err(away());
    }
    if sum.end().is_none_or(|s| s != next.sha256) { Err(changed()) } else { Ok(()) }
}

/// Setups that were used, or that are older than this program.
fn clean(folder: &Path, own: Version) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let version = name.strip_prefix("PowerExplorerSetup-").and_then(Version::read);
        if version.is_some_and(|v| v <= own) {
            let _ = std::fs::remove_file(file);
        }
    }
    // Only when it is empty.
    let _ = std::fs::remove_dir(folder);
}

// --- What the window shows ---

/// What is remembered from day to day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Look for new versions by itself.
    look: bool,
    /// When GitHub answered last, in seconds since 1970.
    asked: u64,
    next: Option<Next>,
    /// The version that the user was told of.
    told: String,
    /// The version that ran last.
    ran: String,
    /// This is the version that was `next`, and the user has not seen yet what is new in it.
    fresh: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self { look: true, asked: 0, next: None, told: String::new(), ran: String::new(), fresh: false }
    }
}

impl Kept {
    fn file() -> PathBuf {
        places::data().join("update.json")
    }

    fn load() -> Self {
        let kept: Self = std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let now = kept.clone().at(Version::own());
        if now != kept {
            now.save();
        }
        now
    }

    /// As it is for the program of this version, which may be a newer one than last time.
    fn at(mut self, own: Version) -> Self {
        let next = self.next.as_ref().and_then(Next::number);
        if Version::read(&self.ran).is_some_and(|ran| ran < own) {
            self.fresh = next == Some(own);
        }
        self.ran = own.to_string();
        self.fresh &= next == Some(own);
        if !self.fresh && next.is_none_or(|n| n <= own) {
            self.next = None;
        }
        self
    }

    /// When it cannot be written, it is only asked for again.
    fn save(&self) {
        if let Ok(text) = serde_json::to_vec(self) {
            let _ = places::write_safely(&Self::file(), &text);
        }
    }

    /// A clock that was set back must not keep it from looking.
    fn is_due(&self, now: u64) -> bool {
        self.look && now.abs_diff(self.asked) >= DAY
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Rest,
    Asking,
    /// The user asked, and this is the newest version.
    Newest,
    /// The user asked, and there was no answer.
    Unanswered(String),
    /// So many bytes are here.
    Loading(u64),
    /// Its setup is open.
    Installing,
    Failed(String),
}

struct State {
    kept: Kept,
    stage: Stage,
    stop: bool,
}

/// What there is to show.
#[derive(Clone)]
pub struct View {
    pub next: Option<Next>,
    /// `next` is the version that runs now.
    pub fresh: bool,
    pub stage: Stage,
    pub look: bool,
    /// When GitHub answered last, in seconds since 1970, or 0.
    pub asked: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(act: impl FnOnce(&mut State) -> R) -> R {
    act(lock().get_or_insert_with(|| State { kept: Kept::load(), stage: Stage::Rest, stop: false }))
}

pub fn view() -> View {
    with(|s| View { next: s.kept.next.clone(), fresh: s.kept.fresh, stage: s.stage.clone(), look: s.kept.look, asked: s.kept.asked })
}

/// Whether there is something new to show: a newer version (false), or what is new in this one (true).
pub fn news() -> Option<bool> {
    with(|s| s.kept.next.is_some().then_some(s.kept.fresh))
}

/// Whether the user is still to be told of the newer version.
pub fn is_untold() -> bool {
    with(|s| !s.kept.fresh && s.kept.next.as_ref().is_some_and(|n| n.version != s.kept.told))
}

pub fn told() {
    with(|s| {
        s.kept.told = s.kept.next.as_ref().map(|n| n.version.clone()).unwrap_or_default();
        s.kept.save();
    });
}

/// The user has read what is new in this version.
pub fn seen() {
    with(|s| {
        if std::mem::take(&mut s.kept.fresh) {
            s.kept.next = None;
            s.kept.save();
        }
    });
}

pub fn set_look(on: bool) {
    with(|s| {
        s.kept.look = on;
        s.kept.save();
    });
}

/// Only an installed program can be replaced by its setup. One that was unpacked for once is left alone.
pub fn is_installed() -> bool {
    let same = |place: Place| std::env::current_exe().is_ok_and(|e| e.as_os_str().eq_ignore_ascii_case(place.exe()));
    places::is_apart() || Place::everyone().is_some_and(same)
}

// --- At work ---

/// Looks once a day for as long as the program runs. Only for the first window.
pub fn start() {
    if places::is_apart() && std::env::var_os("TOOLBOX_UPDATES").is_none() || !is_installed() {
        return;
    }
    let _ = std::thread::Builder::new().name("updates".into()).spawn(|| {
        // Opening the window comes first.
        std::thread::sleep(Duration::from_secs(if places::is_apart() { 1 } else { 20 }));
        clean(&folder(), Version::own());
        loop {
            if with(|s| s.kept.is_due(now())) {
                look(false);
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    });
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Asks GitHub. When the user did not ask for it, nothing is said unless there is a new version.
pub fn look(by_hand: bool) {
    let free = with(|s| {
        let free = !matches!(s.stage, Stage::Asking | Stage::Loading(_) | Stage::Installing);
        if free && by_hand {
            s.stage = Stage::Asking;
        }
        free
    });
    if !free {
        return;
    }
    std::thread::spawn(move || {
        let (list, from) = source();
        let found = ask(&list, from, Version::own());
        with(|s| {
            let said = match found {
                Ok(next) => {
                    let stage = if next.is_some() { Stage::Rest } else { Stage::Newest };
                    s.kept.asked = now();
                    // What is new in this version stays until it was seen.
                    if next.is_some() || !s.kept.fresh {
                        (s.kept.next, s.kept.fresh) = (next, false);
                    }
                    s.kept.save();
                    stage
                }
                Err(why) => Stage::Unanswered(why),
            };
            if s.stage == Stage::Asking {
                s.stage = said;
            }
        });
        tray::wake();
    });
}

/// Downloads the setup of the new version, and starts it.
pub fn go() {
    let next = with(|s| {
        if s.kept.fresh || matches!(s.stage, Stage::Loading(_) | Stage::Installing) {
            return None;
        }
        let next = s.kept.next.clone()?;
        (s.stage, s.stop) = (Stage::Loading(0), false);
        Some(next)
    });
    let Some(next) = next else { return };
    std::thread::spawn(move || {
        let last = std::cell::Cell::new(Instant::now());
        let got = |bytes| {
            let go_on = with(|s| {
                s.stage = Stage::Loading(bytes);
                !s.stop
            });
            if last.get().elapsed() > Duration::from_millis(100) {
                last.set(Instant::now());
                tray::wake();
            }
            go_on
        };
        let stage = match fetch(&next, &folder(), got) {
            Ok((setup, held)) => {
                with(|s| s.stage = Stage::Installing);
                tray::wake();
                install(&setup, held)
            }
            Err(why) if why.is_empty() => Stage::Rest,
            Err(why) => Stage::Failed(why),
        };
        with(|s| s.stage = stage);
        tray::wake();
    });
}

/// Starts the setup and waits for it. It closes this program, so an end that this still sees is one that changed nothing, and
/// the setup has said why. Until then nobody may put another file in its place.
fn install(setup: &Path, held: File) -> Stage {
    if places::is_apart() {
        std::thread::sleep(Duration::from_secs(3));
        return Stage::Rest;
    }
    let ended = std::process::Command::new(setup).arg(WORD).spawn().and_then(|mut child| child.wait());
    drop(held);
    match ended {
        Ok(_) => Stage::Rest,
        Err(e) => Stage::Failed(format!("The setup could not be started: {}", win::why(&e))),
    }
}

pub fn stop() {
    with(|s| s.stop = true);
}

/// The made-up states for the picture tour, one after the other.
pub fn pretend(step: usize) {
    let body = "### New\n- **Updates from GitHub.** Power Explorer tells you when there is a new version and what is new in it, and installs it on one press.\n\
        - **The Island goes anywhere.** Drag it to any place on any of your screens. It stays where you leave it.\n\
        - **12 more languages.** Among them Spanish, French, German, Arabic, Chinese and Japanese.\n\
        ### Better\n- With many open tabs, the cross that closes one appears when you point at it.\n\
        ### Fixed\n- The search now shows the right icon for each app of Power Explorer.";
    let next = Next { version: "0.2.0".into(), changes: changes(body), page: PAGE.into(), size: 99_373_866, link: String::new(), sha256: String::new() };
    let kept = Kept { asked: now(), next: Some(next), ran: Version::own().to_string(), ..Default::default() };
    let (kept, stage) = match step {
        0 => (Kept { told: "0.2.0".into(), ..kept }, Stage::Rest),
        1 => (kept, Stage::Loading(41_200_000)),
        2 => (kept, Stage::Installing),
        3 => (kept, Stage::Failed("The connection to GitHub broke off. Try again.".into())),
        4 => (Kept { fresh: true, ..kept }, Stage::Rest),
        5 => (Kept { next: None, ..kept }, Stage::Newest),
        6 => (Kept { next: None, look: false, ..kept }, Stage::Unanswered("There is no version of Power Explorer on GitHub yet.".into())),
        _ => (kept, Stage::Rest),
    };
    *lock() = Some(State { kept, stage, stop: false });
}

#[cfg(test)]
mod tests;
