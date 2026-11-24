//! Films and songs from torrents, played while they arrive. Parts are fetched in the order they are
//! played, and kept until the user deletes them, so that nothing is fetched or written twice. Nothing
//! goes over the network before the user opens a torrent, and it stops when the file is closed. A file
//! that is all here plays from the disk like any other.

use super::ffmpeg::Body;
use super::web::{runtime, unless};
use super::{library, links};
use crate::{places, tray, win};
use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::dht::Id20;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState, torrent_from_bytes,
};
use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, SeekFrom};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt};
use windows::Win32::UI::Shell::FOLDERID_Downloads;

/// What is sent to others, in bytes a second, while a film from a torrent is open.
const UPLOAD: u32 = 100 << 10;
/// How long to look for someone who has the torrent.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 90 });

/// Before a torrent that waits is looked for anew.
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });
/// Subtitles are small. Anything larger with such a name is something else.
const SUBTITLE: u64 = 10 << 20;

type Handle = Arc<ManagedTorrent>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Its place in the folder of the torrent.
    pub path: PathBuf,
    pub size: u64,
    /// All of it is here.
    #[serde(default)]
    pub done: bool,
    /// Bytes that are here, as last seen.
    #[serde(default)]
    pub have: u64,
}

/// A torrent the user opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub hash: String,
    pub name: String,
    /// Made for this torrent alone.
    pub folder: PathBuf,
    pub parts: Vec<Part>,
    /// The files that the user wants, when the download manager has it.
    #[serde(default)]
    pub wanted: Option<Vec<usize>>,
    /// Trackers that the user added.
    #[serde(default)]
    pub trackers: Vec<String>,
    /// The folder was there before the torrent, and stays.
    #[serde(default)]
    pub borrowed: bool,
}

impl Kept {
    /// How one of its files stands in the queue and in the history.
    pub fn link(&self, i: usize) -> String {
        let name = self.parts[i].path.file_name().map_or_else(|| self.name.clone(), |n| n.to_string_lossy().into_owned());
        format!("magnet:?xt=urn:btih:{}&so={i}&dn={}", self.hash, links::encoded(&name))
    }

    /// Its films or songs, in the order people count.
    pub fn to_play(&self, plays: impl Fn(&str) -> bool) -> Vec<String> {
        let mut list: Vec<usize> = (0..self.parts.len()).filter(|&i| plays(&self.parts[i].path.to_string_lossy())).collect();
        let largest = list.iter().map(|&i| self.parts[i].size).max().unwrap_or(0);
        let is_sample = |i: usize| {
            self.parts[i].size < largest / 10 && self.parts[i].path.to_string_lossy().to_ascii_lowercase().contains("sample")
        };
        list.retain(|&i| !is_sample(i));
        list.sort_by(|&a, &b| library::natural(&self.parts[a].path.to_string_lossy(), &self.parts[b].path.to_string_lossy()));
        list.into_iter().map(|i| self.link(i)).collect()
    }

    /// How much of these files is here, and how large they are together.
    pub fn come(&self, links: &[String]) -> (u64, u64) {
        let parts = links.iter().filter_map(|l| self.parts.get(index_in(l)?));
        parts.fold((0, 0), |(have, size), p| (have + if p.done { p.size } else { p.have }, size + p.size))
    }

    #[cfg(test)]
    fn have(&self) -> u64 {
        self.parts.iter().map(|p| if p.done { p.size } else { p.have }).sum()
    }

    /// The files that are wanted: those the user chose, or what a player has begun, or else all.
    pub fn chosen(&self) -> Vec<usize> {
        let all = 0..self.parts.len();
        if let Some(wanted) = &self.wanted {
            return all.filter(|i| wanted.contains(i)).collect();
        }
        let begun: Vec<usize> = all.clone().filter(|&i| self.parts[i].have > 0 || self.parts[i].done).collect();
        if begun.is_empty() { all.collect() } else { begun }
    }

    /// How much of the files that are wanted is here, and how large they are together.
    pub fn come_of_wanted(&self) -> (u64, u64) {
        self.chosen().into_iter().map(|i| &self.parts[i]).fold((0, 0), |(have, size), p| (have + if p.done { p.size } else { p.have.min(p.size) }, size + p.size))
    }

    /// The film and all subtitles.
    fn with_subtitles(&self, i: usize) -> HashSet<usize> {
        let is_subtitle = |p: &Part| p.size <= SUBTITLE && super::subs::is_subtitle(&p.path);
        (0..self.parts.len()).filter(|&n| n == i || is_subtitle(&self.parts[n])).collect()
    }
}

/// How far a file has come.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub have: u64,
    pub size: u64,
    /// Bytes a second.
    pub speed: u64,
    pub people: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    torrents: Vec<Kept>,
    /// Where new ones go, when the user chose a place.
    #[serde(default)]
    folder: Option<PathBuf>,
}

/// How it reaches others. The tests stay on this computer.
pub struct Net {
    pub open: bool,
    pub peers: Vec<SocketAddr>,
}

/// How torrents reach others, from the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Others may connect to this computer. Windows asks the user about it the first time.
    pub listen: bool,
    /// 0 for any port that is free.
    pub port: u16,
    /// Asks the router to let others in.
    pub router: bool,
    pub dht: bool,
    pub local: bool,
    pub peers: usize,
    /// A SOCKS5 address, or empty.
    pub proxy: String,
    /// The address of a list of who is not to be spoken to, or empty.
    pub blocklist: String,
}

impl Default for Rules {
    fn default() -> Self {
        Self { listen: false, port: 0, router: false, dht: true, local: false, peers: 100, proxy: String::new(), blocklist: String::new() }
    }
}

/// How a torrent is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// What is here is being compared with the torrent.
    pub checking: bool,
    pub error: Option<String>,
    pub down: u64,
    pub up: u64,
    /// Sent since it was last started.
    pub sent: u64,
    pub people: usize,
    /// How many are known that could be asked.
    pub known: usize,
    pub have: u64,
    pub size: u64,
    pub finished: bool,
}

/// Someone who has the torrent or wants it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peer {
    pub address: String,
    pub program: String,
    pub way: &'static str,
    /// In bytes, since it was connected.
    pub down: u64,
    pub up: u64,
}

/// The pieces of a torrent: which are here, and which belong to files that are not wanted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pieces {
    pub have: Vec<bool>,
    pub size: u64,
}

impl Pieces {
    /// The stretches that are here of a file that begins at `from`, counted from its own start.
    fn within(&self, from: u64, size: u64) -> Vec<(u64, u64)> {
        let mut all: Vec<(u64, u64)> = Vec::new();
        for (i, _) in self.have.iter().enumerate().filter(|p| *p.1) {
            let start = i as u64 * self.size;
            let (a, b) = (start.max(from), (start + self.size).min(from + size));
            if a >= b {
                continue;
            }
            match all.last_mut() {
                Some(last) if last.1 == a - from => last.1 = b - from,
                _ => all.push((a - from, b - from)),
            }
        }
        all
    }
}

pub struct Shelf {
    /// The program's own files about torrents.
    home: PathBuf,
    list: Mutex<List>,
    net: Net,
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    /// How many readers each torrent has. It rests when it has none.
    readers: tokio::sync::Mutex<HashMap<String, usize>>,
    handles: Mutex<HashMap<String, Handle>>,
    /// The same as `readers`, to be asked at any time.
    open: Mutex<HashMap<String, usize>>,
    rules: Mutex<Rules>,
    /// The list knows more than what is on the drive.
    unsaved: AtomicBool,
}

/// The one of this program. Made at the first use, which reads its list and nothing else.
pub fn shelf() -> &'static Shelf {
    static SHELF: OnceLock<&'static Shelf> = OnceLock::new();
    static LOOK: OnceLock<&'static Shelf> = OnceLock::new();
    if tray::is_guest() {
        return LOOK.get_or_init(|| Shelf::new(places::torrents(), Net { open: false, peers: Vec::new() }));
    }
    SHELF.get_or_init(|| {
        let home = crate::scratch::home("test torrents").unwrap_or_else(places::torrents);
        Shelf::new(home, Net { open: !cfg!(test), peers: Vec::new() })
    })
}

/// The hash in a magnet link, which names the torrent. Older links write it in another alphabet.
pub fn hash_in(link: &str) -> Option<String> {
    let at = link.to_ascii_lowercase().find("urn:btih:")? + "urn:btih:".len();
    let hash: String = link[at..].chars().take_while(char::is_ascii_alphanumeric).collect();
    let hash = hash.to_ascii_lowercase();
    match hash.len() {
        40 => Some(hash),
        32 => {
            // Eight letters of five bits each are ten signs of four.
            let bits = |part: &[u8]| part.iter().try_fold(0u64, |all, c| Some(all << 5 | b"abcdefghijklmnopqrstuvwxyz234567".iter().position(|b| b == c)? as u64));
            hash.as_bytes().chunks(8).map(|part| Some(format!("{:010x}", bits(part)?))).collect()
        }
        _ => None,
    }
}

fn index_in(link: &str) -> Option<usize> {
    link.split(['?', '&']).find_map(|p| p.strip_prefix("so="))?.parse().ok()
}

/// "bt:hash/3" for a file of a torrent.
pub fn key_of(link: &str) -> Option<String> {
    links::is_torrent(link).then(|| Some(format!("bt:{}/{}", hash_in(link)?, index_in(link)?)))?
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

fn said(e: impl std::fmt::Display) -> String {
    format!("The torrent could not be opened: {e:#}")
}

/// A name that Windows takes for a folder.
fn folder_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(100).collect();
    let clean = clean.trim_matches([' ', '.']);
    if clean.is_empty() { "Torrent".into() } else { clean.into() }
}

/// Whether a path from a torrent stays in its folder and can be written on Windows.
fn is_safe(path: &Path) -> bool {
    path.components().count() > 0
        && path.components().all(|c| match c {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                !name.contains(['<', '>', ':', '"', '|', '?', '*']) && !name.chars().any(char::is_control) && !name.ends_with(['.', ' '])
            }
            _ => false,
        })
}

/// Which pieces are here, as the library writes it down. It does so only now and then, and what came
/// since would come again.
fn bits_of(session: &Arc<Session>, handle: &Handle) -> Option<Vec<u8>> {
    let (have, _) = Api::new(session.clone(), None).api_dump_haves(TorrentIdOrHash::Id(handle.id())).ok()?;
    Some(have.as_raw_slice().to_vec())
}

fn write_bits(file: &Path, bits: &[u8]) {
    if std::fs::read(file).is_ok_and(|old| old == bits) {
        return;
    }
    // In place, as the library has it open.
    let _ = std::fs::File::options().write(true).create(true).truncate(false).open(file).and_then(|f| std::io::Write::write_all(&mut &f, bits));
}

impl Shelf {
    /// It lives as long as the program.
    pub fn new(home: PathBuf, net: Net) -> &'static Self {
        let list = Self::listed(&home).unwrap_or_default();
        Box::leak(Box::new(Self {
            home,
            list: Mutex::new(list),
            net,
            session: Default::default(),
            readers: Default::default(),
            handles: Default::default(),
            open: Default::default(),
            rules: Default::default(),
            unsaved: Default::default(),
        }))
    }

    fn listed(home: &Path) -> Option<List> {
        std::fs::read_to_string(home.join("list.json")).ok().and_then(|t| serde_json::from_str(&t).ok())
    }

    /// Takes in what the first window wrote since. Only for another window, which writes nothing.
    pub fn look_again(&self) {
        if let Some(list) = Self::listed(&self.home) {
            *lock(&self.list) = list;
        }
    }

    fn save(&self, list: &List) {
        if tray::is_guest() {
            return;
        }
        self.unsaved.store(false, Relaxed);
        if let Ok(text) = serde_json::to_string(list) {
            let _ = places::write_safely(&self.home.join("list.json"), text.as_bytes());
        }
    }

    /// Where the library keeps which pieces are here.
    fn bits_file(&self, hash: &str) -> PathBuf {
        self.home.join("session").join(format!("{hash}.bitv"))
    }

    fn torrent_file(&self, hash: &str) -> PathBuf {
        self.home.join(format!("{hash}.torrent"))
    }

    pub fn torrents(&self) -> Vec<Kept> {
        lock(&self.list).torrents.clone()
    }

    pub fn kept_by(&self, hash: &str) -> Option<Kept> {
        lock(&self.list).torrents.iter().find(|k| k.hash == hash).cloned()
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.list).torrents.is_empty()
    }

    pub fn kept(&self, link: &str) -> Option<Kept> {
        let hash = hash_in(link)?;
        lock(&self.list).torrents.iter().find(|k| k.hash == hash).cloned()
    }

    /// The link of the torrent that brings this file, and whether all of the file is here.
    pub fn link_of(&self, file: &Path) -> Option<(String, bool)> {
        let list = lock(&self.list);
        let of = |k: &Kept| k.parts.iter().position(|p| links::same_place(&k.folder.join(&p.path), file)).map(|i| (k.link(i), k.parts[i].done, k.parts[i].size));
        let (link, done, size) = list.torrents.iter().find_map(of)?;
        // Another file may have taken its place.
        std::fs::metadata(file).is_ok_and(|m| m.len() == size).then_some((link, done))
    }

    /// Where new torrents are saved.
    pub fn folder(&self) -> PathBuf {
        let chosen = lock(&self.list).folder.clone();
        chosen.unwrap_or_else(|| {
            let base = if cfg!(test) || places::is_apart() { Some(self.home.clone()) } else { win::known_folder(&FOLDERID_Downloads) };
            let base = base.unwrap_or_else(|| self.home.clone());
            // Under the old name of the program, for whoever has films there.
            let was = base.join("Windows Toolbox");
            if was.is_dir() { was } else { base.join("Power Explorer") }
        })
    }

    pub fn set_folder(&self, to: PathBuf) {
        let mut list = lock(&self.list);
        list.folder = Some(to);
        self.save(&list);
    }

    /// The file on the disk, once all of it is there.
    pub fn finished(&self, link: &str) -> Option<PathBuf> {
        let (kept, i) = (self.kept(link)?, index_in(link)?);
        let part = kept.parts.get(i).filter(|p| p.done)?;
        let path = kept.folder.join(&part.path);
        std::fs::metadata(&path).is_ok_and(|m| m.len() == part.size).then_some(path)
    }

    /// A file of a torrent while it comes, and which parts of it are here.
    pub fn peek(&'static self, link: &str) -> Option<(std::fs::File, u64, links::Run)> {
        let (kept, i) = (self.kept(link)?, index_in(link)?);
        let part = kept.parts.get(i)?;
        let handle = lock(&self.handles).get(&kept.hash).cloned()?;
        let session = self.session.try_lock().ok()?.clone()?;
        let (begins, piece) = handle
            .with_metadata(|m| m.file_infos.get(i).map(|f| (f.offset_in_torrent, m.lengths().default_piece_length() as u64)))
            .ok()??;
        let size = part.size;
        let file = std::fs::File::open(kept.folder.join(&part.path)).ok()?;
        let (api, id) = (Api::new(session, None), TorrentIdOrHash::Id(handle.id()));
        let run = move |at: u64| {
            let Ok((pieces, count)) = api.api_dump_haves(id) else { return 0 };
            let first = (begins + at) / piece;
            let here = (first..count as u64).take_while(|&p| pieces[p as usize]).take(64).count() as u64;
            ((first + here) * piece).saturating_sub(begins + at).min(size - at)
        };
        Some((file, size, Box::new(run)))
    }

    /// Subtitles from the torrent that belong to the film, once they are here.
    pub fn subtitles(&self, link: &str) -> Vec<String> {
        let (Some(kept), Some(i)) = (self.kept(link), index_in(link)) else { return Vec::new() };
        let Some(film) = kept.parts.get(i) else { return Vec::new() };
        let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let alone = kept.to_play(|p| library::is_media(p) && !library::is_audio(p)).len() == 1;
        let fits = |p: &&Part| p.done && super::subs::is_subtitle(&p.path) && (alone || stem(&p.path).starts_with(&stem(&film.path)));
        let mut list: Vec<String> = kept.parts.iter().filter(fits).map(|p| kept.folder.join(&p.path).to_string_lossy().into_owned()).collect();
        list.sort();
        list
    }

    /// Looks into a magnet link, or the address or path of a torrent file. This can take a while, as
    /// others must be found who have it. Setting `stop` ends it, with an empty error.
    pub fn find(&'static self, what: &str, stop: &AtomicBool) -> Result<Kept, String> {
        self.find_with(what, stop, None)
    }

    /// Looks into a torrent without keeping anything of it.
    pub fn look(&'static self, what: &str, stop: &AtomicBool) -> Result<(Kept, Vec<u8>), String> {
        let bytes = self.bytes_of(what, stop)?;
        Ok((self.read(&bytes)?, bytes))
    }

    /// Looks for as long as it takes until someone is there who has it.
    pub fn wait_for(&'static self, what: &str, stop: &AtomicBool) -> Result<Vec<u8>, String> {
        loop {
            let found = self.bytes_of(what, stop);
            if found.is_ok() || stop.load(Relaxed) {
                return found;
            }
            // Without a connection, or when all who were known refuse, it ends at once.
            let next = Instant::now() + AGAIN;
            while Instant::now() < next {
                if stop.load(Relaxed) {
                    return found;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    /// `base` is where its folder is made, when not at the usual place.
    fn find_with(&'static self, what: &str, stop: &AtomicBool, base: Option<&Path>) -> Result<Kept, String> {
        if let Some(kept) = links::is_torrent(what).then(|| self.kept(what)).flatten() {
            return Ok(kept);
        }
        self.keep(&self.bytes_of(what, stop)?, base)
    }

    fn bytes_of(&'static self, what: &str, stop: &AtomicBool) -> Result<Vec<u8>, String> {
        // Looked into before, and perhaps deleted since.
        let known = hash_in(what).filter(|_| links::is_torrent(what)).and_then(|h| std::fs::read(self.torrent_file(&h)).ok());
        let bytes = if let Some(known) = known {
            known
        } else if links::is_link(what) {
            let look = async {
                let session = self.session().await?;
                let options = AddTorrentOptions { list_only: true, initial_peers: self.peers(), ..Default::default() };
                let found = tokio::time::timeout(PATIENCE, session.add_torrent(AddTorrent::from_url(what), Some(options))).await;
                match found.map_err(|_| "Nobody who has this torrent could be found. Try again later, or try another link.")?.map_err(said)? {
                    AddTorrentResponse::ListOnly(r) => Ok(r.torrent_bytes.to_vec()),
                    _ => Err(said("no list of files")),
                }
            };
            runtime().block_on(unless(|| stop.load(Relaxed), look))?
        } else {
            // A torrent of a million pieces has less than this.
            if std::fs::metadata(what).map_err(said)?.len() > 64 << 20 {
                return Err("This is not a torrent file, or it is damaged.".into());
            }
            std::fs::read(what).map_err(said)?
        };
        Ok(bytes)
    }

    /// What is in a torrent. It has no folder yet.
    fn read(&self, bytes: &[u8]) -> Result<Kept, String> {
        let torrent = torrent_from_bytes(bytes).map_err(|_| "This is not a torrent file, or it is damaged.")?;
        let hash = torrent.info_hash.as_string();
        let info = torrent.info.data.validate().map_err(said)?;
        let parts: Vec<Part> =
            info.iter_file_details().map(|f| Part { path: f.filename.to_pathbuf(), size: f.len, done: false, have: 0 }).collect();
        if parts.iter().any(|p| !is_safe(&p.path)) {
            return Err("This torrent has file names that Windows does not allow.".into());
        }
        let first = parts.first().map(|p| p.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()).unwrap_or_default();
        let name = info.name().map(|n| n.into_owned()).filter(|n| !n.is_empty()).unwrap_or(first);
        Ok(Kept { hash, name, folder: PathBuf::new(), parts, wanted: None, trackers: Vec::new(), borrowed: false })
    }

    /// Puts a torrent on the list, with a new folder of its own in `base` or the usual place.
    pub fn keep(&self, bytes: &[u8], base: Option<&Path>) -> Result<Kept, String> {
        let kept = self.read(bytes)?;
        let base = base.map_or_else(|| self.folder(), Path::to_path_buf);
        let mut list = lock(&self.list);
        if let Some(kept) = list.torrents.iter().find(|k| k.hash == kept.hash) {
            return Ok(kept.clone());
        }
        // Never one that is there already, so that no file of the user is written over.
        let plain = folder_name(&kept.name);
        let folder = (1..)
            .map(|n| base.join(if n == 1 { plain.clone() } else { format!("{plain} ({n})") }))
            .find(|f| !f.exists() && list.torrents.iter().all(|k| k.folder != *f))
            .unwrap_or(base);
        std::fs::create_dir_all(&self.home).and_then(|()| std::fs::write(self.torrent_file(&kept.hash), bytes)).map_err(said)?;
        let kept = Kept { folder, ..kept };
        list.torrents.insert(0, kept.clone());
        self.save(&list);
        Ok(kept)
    }

    fn peers(&self) -> Option<Vec<SocketAddr>> {
        (!self.net.peers.is_empty()).then(|| self.net.peers.clone())
    }

    /// Goes online, the first time.
    async fn session(&self) -> Result<Arc<Session>, String> {
        let mut session = self.session.lock().await;
        if let Some(session) = &*session {
            return Ok(session.clone());
        }
        let new = Session::new_with_opts(self.folder(), self.options()).await.map_err(said)?;
        *session = Some(new.clone());
        Ok(new)
    }

    fn options(&self) -> SessionOptions {
        let folder = self.home.join("session");
        // It would take up all torrents of the last time by itself. What it knows of the parts that
        // are here is in other files, and stays.
        let _ = std::fs::remove_file(folder.join("session.json"));
        let rules = lock(&self.rules).clone();
        let mut options = SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json { folder: Some(folder) }),
            // For the players nothing listens, which would need a hole in the firewall.
            listen: rules.listen.then(|| {
                let own: std::net::IpAddr = if self.net.open { std::net::Ipv6Addr::UNSPECIFIED.into() } else { std::net::Ipv4Addr::LOCALHOST.into() };
                ListenerOptions {
                    listen_addr: SocketAddr::new(own, rules.port),
                    enable_upnp_port_forwarding: rules.router && self.net.open,
                    ipv4_only: !self.net.open,
                    ..Default::default()
                }
            }),
            connect: (!rules.proxy.is_empty()).then(|| ConnectionOptions { proxy_url: Some(rules.proxy.clone()), ..Default::default() }),
            blocklist_url: (!rules.blocklist.is_empty()).then(|| rules.blocklist.clone()),
            peer_limit: Some(rules.peers.clamp(5, 1000)),
            disable_local_service_discovery: !(rules.local && self.net.open),
            disable_trackers: !self.net.open,
            ratelimits: LimitsConfig { upload_bps: NonZeroU32::new(UPLOAD), download_bps: None },
            ..Default::default()
        };
        match &mut options.dht {
            Some(dht) if self.net.open && rules.dht => {
                // Any port that is free. The one of the last time is in the list of nodes, and another
                // window of this program may have it.
                dht.port = Some(0);
                if let Some(kept) = &mut dht.persistence {
                    kept.config_filename = Some(self.home.join("nodes.json"));
                }
            }
            dht => *dht = None,
        }
        options
    }

    /// Opens a file of a torrent to be read, from the disk when it is all there. Setting `stop` ends
    /// it, with an empty error.
    pub fn open(&'static self, link: &str, stop: &AtomicBool) -> Result<Box<dyn Body>, String> {
        if let Some(file) = self.finished(link).and_then(|f| std::fs::File::open(f).ok()) {
            return Ok(Box::new(file));
        }
        let kept = self.find(link, stop)?;
        let i = index_in(link).filter(|&i| i < kept.parts.len()).ok_or_else(|| said("no such file in it"))?;
        let open = async {
            let wanted = kept.with_subtitles(i);
            let (handle, using) = self.begin(&kept, wanted, None).await?;
            let stream = handle.clone().stream(i).await.map_err(said)?;
            Ok(Reader { stream: Box::new(stream), handle, size: kept.parts[i].size, _using: using })
        };
        Ok(Box::new(runtime().block_on(unless(|| stop.load(Relaxed), open))?))
    }

    /// Keeps a torrent going for the download manager, with the files that are wanted: until they are
    /// here, and then for the others. It rests when the answer is dropped.
    pub fn hold(&'static self, hash: &str, limits: (u64, u64), stop: &AtomicBool) -> Result<Hold, String> {
        let kept = self.torrents().into_iter().find(|k| k.hash == hash).ok_or_else(|| said("it is not on the list"))?;
        let wanted: HashSet<usize> = kept.chosen().into_iter().collect();
        let begin = async { self.begin(&kept, wanted, Some(limits)).await };
        let (_, using) = runtime().block_on(unless(|| stop.load(Relaxed), begin))?;
        Ok(Hold { _using: using })
    }

    /// Adds a torrent to the session or wakes it, with these files beside those that are wanted already.
    async fn begin(&'static self, kept: &Kept, wanted: HashSet<usize>, limits: Option<(u64, u64)>) -> Result<(Handle, Using), String> {
        {
            let session = self.session().await?;
            let using = Using::new(self, &kept.hash);
            let paused = links::pause_flag(&kept.hash);
            let mut readers = self.readers.lock().await;
            *readers.entry(kept.hash.clone()).or_default() += 1;
            let id = TorrentIdOrHash::Hash(Id20::from_str(&kept.hash).map_err(said)?);
            let handle = match session.get(id) {
                Some(handle) => {
                    handle.wait_until_initialized().await.map_err(said)?;
                    let before: HashSet<usize> = handle.only_files().map_or_else(|| (0..kept.parts.len()).collect(), |f| f.into_iter().collect());
                    let all: HashSet<usize> = before.union(&wanted).copied().collect();
                    if all != before {
                        session.update_only_files(&handle, &all).await.map_err(said)?;
                    }
                    if handle.is_paused() && !paused.load(Relaxed) {
                        session.unpause(&handle).await.map_err(said)?;
                    }
                    handle
                }
                None => {
                    // The parts noted as here must still be: the user may have deleted the files.
                    let gone = kept.parts.iter().any(|p| p.have > 0 && !kept.folder.join(&p.path).exists());
                    if gone {
                        let _ = std::fs::remove_file(self.bits_file(&kept.hash));
                    }
                    let bytes = std::fs::read(self.torrent_file(&kept.hash)).map_err(said)?;
                    let begun = (0..kept.parts.len()).filter(|&n| limits.is_none() && kept.parts[n].have > 0 && !gone);
                    let options = AddTorrentOptions {
                        only_files: Some(wanted.iter().copied().chain(begun).collect::<HashSet<_>>().into_iter().collect()),
                        overwrite: true,
                        paused: paused.load(Relaxed),
                        output_folder: Some(kept.folder.to_string_lossy().into_owned()),
                        initial_peers: self.peers(),
                        trackers: (!kept.trackers.is_empty()).then(|| kept.trackers.clone()),
                        ratelimits: limits.map_or_else(LimitsConfig::default, |(down, up)| LimitsConfig { download_bps: rate(down), upload_bps: rate(up) }),
                        ..Default::default()
                    };
                    let added = session.add_torrent(AddTorrent::from_bytes(bytes), Some(options)).await.map_err(said)?;
                    added.into_handle().ok_or_else(|| said("it was not added"))?
                }
            };
            lock(&self.handles).insert(kept.hash.clone(), handle.clone());
            drop(readers);
            Ok((handle, using))
        }
    }

    // --- For the download manager ---

    /// How it reaches others. Changes hold from the next session on, see [`Self::renew`].
    pub fn set_rules(&self, rules: Rules) -> bool {
        let mut own = lock(&self.rules);
        let news = *own != rules;
        *own = rules;
        news
    }

    /// Ends the session, so that the next use begins one by the new rules. False while something is in
    /// use.
    pub fn renew(&'static self) -> bool {
        runtime().block_on(async {
            let readers = self.readers.lock().await;
            if readers.values().any(|n| *n > 0) || lock(&self.open).values().any(|n| *n > 0) {
                return false;
            }
            let mut session = self.session.lock().await;
            for (hash, handle) in std::mem::take(&mut *lock(&self.handles)) {
                self.note(&hash, &handle);
                if let Some(bits) = session.as_ref().and_then(|s| bits_of(s, &handle)) {
                    write_bits(&self.bits_file(&hash), &bits);
                }
            }
            if let Some(session) = session.take() {
                session.stop().await;
            }
            true
        })
    }

    /// Bytes a second for all torrents together. 0 is no limit.
    pub fn set_limits(&self, down: u64, up: u64) {
        let Ok(session) = self.session.try_lock() else { return };
        if let Some(session) = &*session {
            session.ratelimits.set_download_bps(rate(down));
            session.ratelimits.set_upload_bps(rate(up));
        }
    }

    /// What the players send when only they have torrents open.
    pub const FOR_PLAYERS: u64 = UPLOAD as u64;

    /// The port that others reach, once there is one.
    pub fn port(&self) -> Option<u16> {
        self.session.try_lock().ok()?.as_ref()?.listen_addr().map(|a| a.port())
    }

    fn handle(&self, hash: &str) -> Option<Handle> {
        lock(&self.handles).get(hash).cloned()
    }

    /// How it does, or `None` when it is not in use.
    pub fn state(&self, hash: &str) -> Option<State> {
        let handle = self.handle(hash)?;
        self.note(hash, &handle);
        let stats = handle.stats();
        let live = stats.live.as_ref();
        let people = live.map(|l| &l.snapshot.peer_stats);
        Some(State {
            checking: matches!(stats.state, TorrentStatsState::Initializing { .. }),
            error: stats.error,
            down: live.map_or(0, |l| l.download_speed.as_bytes()),
            up: live.map_or(0, |l| l.upload_speed.as_bytes()),
            sent: stats.uploaded_bytes,
            people: people.map_or(0, |p| p.live as usize),
            known: people.map_or(0, |p| p.seen as usize),
            have: stats.progress_bytes,
            size: stats.total_bytes,
            finished: stats.finished,
        })
    }

    pub fn peers_of(&self, hash: &str) -> Vec<Peer> {
        let Some(live) = self.handle(hash).and_then(|h| h.live()) else { return Vec::new() };
        let peers = live.per_peer_stats_snapshot(Default::default()).peers;
        let peers = peers.into_iter().map(|(address, p)| Peer {
            address,
            program: p.client_name.unwrap_or_default(),
            way: p.conn_kind.map_or("", |k| if format!("{k:?}").to_ascii_lowercase().contains("utp") { "uTP" } else { "TCP" }),
            down: p.counters.fetched_bytes,
            up: p.counters.uploaded_bytes,
        });
        peers.collect()
    }

    pub fn pieces(&self, hash: &str) -> Option<Pieces> {
        let handle = self.handle(hash)?;
        let session = self.session.try_lock().ok()?.clone()?;
        let (have, count) = Api::new(session, None).api_dump_haves(TorrentIdOrHash::Id(handle.id())).ok()?;
        let size = handle.with_metadata(|m| m.lengths().default_piece_length() as u64).ok()?;
        Some(Pieces { have: (0..count as usize).map(|i| have[i]).collect(), size })
    }

    /// Which parts of one of its files are here. Only while it runs.
    pub fn stands(&self, link: &str) -> Option<links::Stands> {
        let (hash, i) = (hash_in(link)?, index_in(link)?);
        let (pieces, kept) = (self.pieces(&hash)?, self.kept(link)?);
        let from: u64 = kept.parts.get(..i)?.iter().map(|p| p.size).sum();
        let size = kept.parts.get(i)?.size;
        Some(links::Stands::Bytes(pieces.within(from, size), size))
    }

    /// The trackers in the torrent file and those the user added.
    pub fn trackers(&self, hash: &str) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        if let Ok(bytes) = std::fs::read(self.torrent_file(hash))
            && let Ok(torrent) = torrent_from_bytes(&bytes)
        {
            all.extend(torrent.iter_announce().map(|t| String::from_utf8_lossy(t.as_ref()).into_owned()));
        }
        all.extend(self.torrents().into_iter().find(|k| k.hash == hash).map(|k| k.trackers).unwrap_or_default());
        let mut seen = HashSet::new();
        all.retain(|t| !t.is_empty() && seen.insert(t.clone()));
        all
    }

    fn change(&self, hash: &str, act: impl FnOnce(&mut Kept)) {
        let mut list = lock(&self.list);
        if let Some(kept) = list.torrents.iter_mut().find(|k| k.hash == hash) {
            act(kept);
            self.save(&list);
        }
    }

    /// Asks these too, from the next start of the torrent on.
    pub fn add_trackers(&self, hash: &str, new: &[String]) {
        self.change(hash, |k| {
            for tracker in new {
                if !k.trackers.contains(tracker) {
                    k.trackers.push(tracker.clone());
                }
            }
        });
    }

    /// Chooses the files to fetch, also while it runs.
    pub fn set_wanted(&'static self, hash: &str, wanted: Vec<usize>) {
        self.change(hash, |k| k.wanted = Some(wanted.clone()));
        let hash = hash.to_owned();
        runtime().spawn(async move {
            let _readers = self.readers.lock().await;
            let (Some(handle), Some(session)) = (self.handle(&hash), self.session.lock().await.clone()) else { return };
            let _ = handle.wait_until_initialized().await;
            let _ = session.update_only_files(&handle, &wanted.into_iter().collect()).await;
        });
    }

    /// Takes a torrent out of the session, so that the next start begins with new trackers and limits.
    /// `check` when what is here is to be compared with the torrent anew, which reads all of it.
    pub fn let_go(&'static self, hash: &str, check: bool) {
        let bits = self.bits_file(hash);
        // The library throws away what it knows of the pieces.
        let mut known = None;
        runtime().block_on(async {
            let _readers = self.readers.lock().await;
            let handle = lock(&self.handles).remove(hash);
            if let (Some(handle), Some(session)) = (handle, self.session.lock().await.clone()) {
                // It may be comparing the files, which takes long.
                known = std::fs::read(&bits).ok();
                let _ = tokio::time::timeout(Duration::from_secs(2), handle.wait_until_initialized()).await;
                if !handle.is_paused() {
                    let _ = session.pause(&handle).await;
                }
                self.note(hash, &handle);
                known = bits_of(&session, &handle).or(known);
                let _ = session.delete(TorrentIdOrHash::Id(handle.id()), false).await;
            }
            if check {
                let _ = std::fs::remove_file(&bits);
                // They are begun, and more is not known until it was looked at.
                self.change(hash, |k| k.parts.iter_mut().for_each(|p| (p.done, p.have) = (false, p.have.min(1))));
            } else if let Some(known) = known {
                write_bits(&bits, &known);
            }
        });
    }

    /// Takes something off the list. The files stay. Gives what is needed to put it back.
    pub fn forget(&'static self, hash: &str) -> Option<Kept> {
        self.let_go(hash, false);
        let mut list = lock(&self.list);
        let at = list.torrents.iter().position(|k| k.hash == hash)?;
        let kept = list.torrents.remove(at);
        self.save(&list);
        Some(kept)
    }

    pub fn put_back(&self, kept: Kept) {
        let mut list = lock(&self.list);
        if list.torrents.iter().all(|k| k.hash != kept.hash) {
            list.torrents.insert(0, kept);
            self.save(&list);
        }
    }

    /// Makes a torrent of a file or folder and writes it to `to`. Everything is read once. Then it is
    /// on the list, ready to be sent to others from where it lies.
    pub fn make(&'static self, from: &Path, to: &Path, trackers: Vec<String>, stop: &AtomicBool) -> Result<Kept, String> {
        let make = async {
            let options = CreateTorrentOptions { trackers, ..Default::default() };
            create_torrent(from, options, &BlockingSpawner::new(1)).await.map_err(said)
        };
        let made = runtime().block_on(unless(|| stop.load(Relaxed), make))?;
        let bytes = made.as_bytes().map_err(said)?;
        std::fs::write(to, &bytes).map_err(|e| format!("The file could not be saved: {e}"))?;
        let mut kept = self.read(&bytes)?;
        // A folder is itself the place of its files. A single file lies in its folder.
        kept.folder = if from.is_dir() { from.to_owned() } else { from.parent().unwrap_or(from).to_owned() };
        kept.borrowed = true;
        for part in &mut kept.parts {
            (part.done, part.have) = (true, part.size);
        }
        std::fs::create_dir_all(&self.home).and_then(|()| std::fs::write(self.torrent_file(&kept.hash), &bytes)).map_err(said)?;
        self.put_back(kept.clone());
        Ok(kept)
    }

    /// Writes down how far all have come, as the program may end at once.
    pub fn note_all(&self) {
        let handles: Vec<(String, Handle)> = lock(&self.handles).iter().map(|(h, t)| (h.clone(), t.clone())).collect();
        let session = self.session.try_lock().ok().and_then(|s| s.clone());
        for (hash, handle) in &handles {
            self.note(hash, handle);
            if let Some(bits) = session.as_ref().and_then(|s| bits_of(s, handle)) {
                write_bits(&self.bits_file(hash), &bits);
            }
        }
        self.save(&lock(&self.list));
    }

    /// A reader is done. The torrent rests once the last one is.
    async fn release(&self, hash: String) {
        let mut readers = self.readers.lock().await;
        let left = readers.get_mut(&hash).map_or(0, |n| {
            *n = n.saturating_sub(1);
            *n
        });
        let handle = lock(&self.handles).get(&hash).cloned();
        if let (0, Some(handle), Some(session)) = (left, handle, self.session.lock().await.clone()) {
            let _ = handle.wait_until_initialized().await;
            self.rest(&hash, &handle, &session).await;
        }
    }

    async fn rest(&self, hash: &str, handle: &Handle, session: &Arc<Session>) {
        self.note(hash, handle);
        let _ = session.pause(handle).await;
        // Now that nothing more comes, this is written to the list.
        self.note(hash, handle);
        if let Some(bits) = bits_of(session, handle) {
            write_bits(&self.bits_file(hash), &bits);
        }
    }

    pub fn is_open(&self, hash: &str) -> bool {
        lock(&self.open).get(hash).is_some_and(|n| *n > 0)
    }

    /// Rests or goes on, as the user wants it by now.
    pub fn mind_the_pause(&'static self, hash: &str) {
        let hash = hash.to_owned();
        runtime().spawn(async move {
            let readers = self.readers.lock().await;
            let handle = lock(&self.handles).get(&hash).cloned();
            let (Some(handle), Some(session)) = (handle, self.session.lock().await.clone()) else { return };
            let _ = handle.wait_until_initialized().await;
            let rest = links::is_paused(&hash) || readers.get(&hash).is_none_or(|n| *n == 0);
            if rest && !handle.is_paused() {
                self.rest(&hash, &handle, &session).await;
            } else if !rest && handle.is_paused() {
                let _ = session.unpause(&handle).await;
            }
        });
    }

    /// Looks for people anew. The library asks someone it lost again after seconds, then minutes, then an hour. With a
    /// new start it forgets that, and asks everyone who may have the torrent at once.
    pub fn seek_anew(&'static self, hash: &str) {
        let hash = hash.to_owned();
        runtime().spawn(async move {
            // Kept to the end, so that nothing begins or rests in between.
            let readers = self.readers.lock().await;
            let handle = lock(&self.handles).get(&hash).cloned();
            let (Some(handle), Some(session)) = (handle, self.session.lock().await.clone()) else { return };
            let unused = links::is_paused(&hash) || readers.get(&hash).is_none_or(|n| *n == 0);
            // Neither while the files are checked, nor after an error.
            if unused || handle.live().is_none() && !handle.is_paused() {
                return;
            }
            if !handle.is_paused() {
                self.rest(&hash, &handle, &session).await;
            }
            let _ = session.unpause(&handle).await;
        });
    }

    /// Writes down what has arrived, when a file is complete or the torrent rests.
    fn note(&self, hash: &str, handle: &Handle) -> Option<(Vec<u64>, u64, usize)> {
        let stats = handle.stats();
        // While the library looks what is here it knows nothing yet.
        if stats.file_progress.is_empty() || matches!(stats.state, TorrentStatsState::Initializing { .. }) {
            return None;
        }
        let (speed, people) = stats.live.as_ref().map_or((0, 0), |l| (l.download_speed.as_bytes(), l.snapshot.peer_stats.live as usize));
        let mut list = lock(&self.list);
        let resting = stats.live.is_none();
        let mut news = false;
        if let Some(kept) = list.torrents.iter_mut().find(|k| k.hash == hash) {
            for (part, have) in kept.parts.iter_mut().zip(&stats.file_progress) {
                let done = *have >= part.size;
                // The first time it is written that something is here.
                news |= part.done != done || part.have == 0 && *have > 0;
                if part.have != *have {
                    self.unsaved.store(true, Relaxed);
                }
                (part.done, part.have) = (done, *have);
            }
        }
        // While it comes in, the drive is spared. The rest is written once it rests.
        if news || resting && self.unsaved.load(Relaxed) {
            self.save(&list);
        }
        Some((stats.file_progress, speed, people))
    }

    /// How far a file has come that is being fetched, or `None` when it is not.
    pub fn progress(&self, link: &str) -> Option<Progress> {
        let (hash, i) = (hash_in(link)?, index_in(link)?);
        let handle = lock(&self.handles).get(&hash).cloned()?;
        let part = self.kept(link)?.parts.get(i)?.clone();
        if handle.is_paused() {
            return self.is_open(&hash).then_some(Progress { have: part.have, size: part.size, speed: 0, people: 0 });
        }
        let size = part.size;
        let (have, speed, people) = self.note(&hash, &handle).unwrap_or_default();
        Some(Progress { have: have.get(i).copied().unwrap_or(0), size, speed, people })
    }

    /// Deletes what was fetched, for good. The user was asked.
    pub fn delete(&'static self, hash: &str) -> Result<(), String> {
        let Some(kept) = self.torrents().into_iter().find(|k| k.hash == hash) else { return Ok(()) };
        runtime().block_on(async {
            // One that was just closed may still be about to rest.
            let _readers = self.readers.lock().await;
            let handle = lock(&self.handles).remove(hash);
            if let (Some(handle), Some(session)) = (handle, self.session.lock().await.clone()) {
                let _ = session.delete(TorrentIdOrHash::Id(handle.id()), false).await;
            }
        });
        let _ = std::fs::remove_file(self.home.join("session").join(format!("{hash}.bitv")));
        // Only the files of the torrent, and then folders that are empty.
        let mut folders: HashSet<PathBuf> = HashSet::from([kept.folder.clone()]);
        let mut why = None;
        for part in kept.parts.iter().filter(|p| is_safe(&p.path)) {
            let path = kept.folder.join(&part.path);
            // The last hold on it may take a moment to go.
            let gone = (0..20).any(|n| {
                if n > 0 {
                    std::thread::sleep(Duration::from_millis(100));
                }
                match std::fs::remove_file(&path) {
                    Ok(()) => true,
                    Err(e) if e.kind() == ErrorKind::NotFound => true,
                    Err(e) => {
                        why = Some(e.to_string());
                        false
                    }
                }
            });
            if !gone {
                return Err(format!("The file could not be deleted: {}", why.unwrap_or_default()));
            }
            folders.extend(path.ancestors().skip(1).take_while(|a| a.starts_with(&kept.folder)).map(Path::to_path_buf));
        }
        let mut folders: Vec<PathBuf> = folders.into_iter().filter(|f| !kept.borrowed || *f != kept.folder).collect();
        folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
        for folder in folders {
            let _ = std::fs::remove_dir(folder);
        }
        let mut list = lock(&self.list);
        list.torrents.retain(|k| k.hash != hash);
        self.save(&list);
        Ok(())
    }
}

fn rate(bytes: u64) -> Option<NonZeroU32> {
    // The library sends pieces of 16 KB, and one has to fit in a second.
    let least = if bytes == 0 { 0 } else { 32 << 10 };
    NonZeroU32::new(bytes.clamp(least, u32::MAX as u64) as u32)
}

/// Keeps a torrent going that nobody plays.
pub struct Hold {
    _using: Using,
}

/// Held by a reader. The torrent rests when the last one goes.
struct Using {
    shelf: &'static Shelf,
    hash: String,
}

impl Using {
    fn new(shelf: &'static Shelf, hash: &str) -> Self {
        *lock(&shelf.open).entry(hash.to_owned()).or_default() += 1;
        Self { shelf, hash: hash.to_owned() }
    }
}

impl Drop for Using {
    fn drop(&mut self) {
        let (shelf, hash) = (self.shelf, std::mem::take(&mut self.hash));
        if let Some(n) = lock(&shelf.open).get_mut(&hash) {
            *n = n.saturating_sub(1);
        }
        runtime().spawn(async move { shelf.release(hash).await });
    }
}

/// What the library reads with. It keeps the name of the kind to itself.
trait Arriving: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> Arriving for T {}

/// A file of a torrent, read while it arrives.
struct Reader {
    stream: Box<dyn Arriving>,
    handle: Handle,
    size: u64,
    _using: Using,
}

impl Body for Reader {
    /// Waits a moment for the part to arrive. `Interrupted` when it did not.
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let stream = &mut self.stream;
        let read = runtime().block_on(async { tokio::time::timeout(Duration::from_millis(100), stream.read(to)).await });
        match read {
            Ok(done) => done,
            Err(_) => match self.handle.stats().error {
                // Such as a full disk.
                Some(why) => Err(Error::other(why)),
                None => Err(ErrorKind::Interrupted.into()),
            },
        }
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        runtime().block_on(self.stream.seek(to))
    }

    fn size(&self) -> Option<u64> {
        Some(self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librqbit::{CreateTorrentOptions, ListenerOptions, create_torrent, spawn_utils::BlockingSpawner};

    fn data(size: usize) -> Vec<u8> {
        let mut n = 3u64;
        (0..size).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (n >> 33) as u8 }).collect()
    }

    fn read(body: &mut dyn Body, at: u64, size: usize) -> Vec<u8> {
        body.seek(SeekFrom::Start(at)).unwrap();
        let (mut all, mut n, start) = (vec![0; size], 0, Instant::now());
        while n < size {
            assert!(start.elapsed() < Duration::from_secs(20), "nothing comes");
            match body.read(&mut all[n..]) {
                Ok(0) => break,
                Ok(more) => n += more,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => panic!("{e}"),
            }
        }
        all
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(25), "too slow: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn names_stay_in_their_folder() {
        for good in ["a.mkv", "b/c d.mkv", "فیلم.mkv"] {
            assert!(is_safe(Path::new(good)), "{good}");
        }
        for bad in ["", "../a", "C:/a", "/a", "a/../b", "a:b", "what?.mkv", "a. "] {
            assert!(!is_safe(Path::new(bad)), "{bad}");
        }
        assert_eq!(folder_name("A: film? "), "A  film");
        assert_eq!(folder_name("..."), "Torrent");
    }

    #[test]
    fn plays_the_films_in_order() {
        let part = |path: &str, size| Part { path: path.into(), size, done: false, have: 0 };
        let kept = Kept {
            hash: "ab".repeat(20),
            name: "Show".into(),
            folder: "x".into(),
            parts: vec![part("E10.mkv", 900), part("E2.mkv", 1000), part("Sample/e2 sample.mkv", 5), part("E2.srt", 1), part("read.txt", 1)],
            ..Default::default()
        };
        let links = kept.to_play(|p| p.ends_with(".mkv"));
        let names: Vec<String> = links.iter().map(|l| links::file_name(l)).collect();
        assert_eq!(names, ["E2.mkv", "E10.mkv"]);
        let pieces = Pieces { have: vec![true, true, false, true], size: 10 };
        assert_eq!((pieces.within(5, 30), pieces.within(15, 8)), (vec![(0, 15), (25, 30)], vec![(0, 5)]));
        // The same hash in the letters of older links.
        assert_eq!(hash_in(&format!("magnet:?xt=urn:btih:{}", "VOV2XK5L".repeat(4))), Some("ab".repeat(20)));
        assert_eq!(hash_in(&format!("magnet:?xt=urn:btih:{}", "1".repeat(32))), None);
        assert_eq!((hash_in(&links[0]), index_in(&links[0])), (Some("ab".repeat(20)), Some(1)));
        assert_eq!(kept.with_subtitles(1), HashSet::from([1, 3]));
    }

    /// An older window of the program may still be open, as after an update. Nothing goes to the network.
    #[test]
    fn opens_beside_another_window() {
        let home = crate::scratch::Scratch::new("windows home");
        let shelf = Shelf::new(home.to_path_buf(), Net { open: true, peers: Vec::new() });
        let open = || async {
            let mut options = shelf.options();
            options.disable_trackers = true;
            let dht = options.dht.as_mut().unwrap();
            dht.bootstrap_addrs = Some(Vec::new());
            dht.persistence.as_mut().unwrap().dump_interval = Some(Duration::from_millis(100));
            Session::new_with_opts(home.join("films"), options).await.unwrap()
        };
        runtime().block_on(async {
            let first = open().await;
            // Until its port is written down.
            while !home.join("nodes.json").exists() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let second = open().await;
            assert_ne!(first.get_dht().unwrap().listen_addr(), second.get_dht().unwrap().listen_addr());
            first.stop().await;
            second.stop().await;
        });
    }

    /// From one session to another on this computer: a torrent plays from its middle, rests when it is
    /// closed, goes on, is a whole file in the end, and is deleted without touching anything else.
    #[test]
    fn plays_from_others() {
        let base = crate::scratch::Scratch::new("torrent");
        let from = base.join("from").join("Film");
        std::fs::create_dir_all(&from).unwrap();
        let film = data(40 << 20);
        std::fs::write(from.join("Film.mkv"), &film).unwrap();
        std::fs::write(from.join("Film.en.srt"), "1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();
        std::fs::write(from.join("other.bin"), data(3 << 20)).unwrap();
        let (_giver, bytes, address) = runtime().block_on(async {
            let made = create_torrent(&from, CreateTorrentOptions { piece_length: Some(256 << 10), ..Default::default() }, &BlockingSpawner::new(2)).await.unwrap();
            let bytes = made.as_bytes().unwrap();
            let options = SessionOptions {
                dht: None,
                listen: Some(ListenerOptions { listen_addr: "127.0.0.1:0".parse().unwrap(), ..Default::default() }),
                disable_local_service_discovery: true,
                disable_trackers: true,
                ratelimits: LimitsConfig { upload_bps: NonZeroU32::new(12 << 20), download_bps: None },
                ..Default::default()
            };
            let giver = Session::new_with_opts(base.join("from"), options).await.unwrap();
            let add = AddTorrentOptions { overwrite: true, output_folder: Some(from.to_string_lossy().into_owned()), ..Default::default() };
            let handle = giver.add_torrent(AddTorrent::from_bytes(bytes.clone()), Some(add)).await.unwrap().into_handle().unwrap();
            handle.wait_until_completed().await.unwrap();
            let address = giver.listen_addr().unwrap();
            (giver, bytes, address)
        });
        let net = || Net { open: false, peers: vec![address] };
        let home = base.join("home");
        let shelf = Shelf::new(home.clone(), net());
        let never = AtomicBool::new(false);

        // A file of the user with the same name is in the way.
        std::fs::create_dir_all(shelf.folder().join("Film")).unwrap();
        std::fs::write(shelf.folder().join("Film").join("Film.mkv"), "mine").unwrap();

        // Only the hash is known: the rest comes from the other session.
        let hash = torrent_from_bytes(&bytes).unwrap().info_hash.as_string();
        let kept = shelf.find(&format!("magnet:?xt=urn:btih:{hash}"), &never).unwrap();
        let links = kept.to_play(library::is_media);
        assert_eq!(links.len(), 1);
        let link = &links[0];
        let start = Instant::now();
        let mut body = shelf.open(link, &never).unwrap();
        assert!(read(&mut *body, 30 << 20, 100_000) == film[30 << 20..][..100_000]);
        let progress = shelf.progress(link).unwrap();
        println!("middle after {} ms: {progress:?}", start.elapsed().as_millis());
        assert!(progress.have < 30 << 20, "the part that is watched comes first");
        let (file, size, run) = shelf.peek(link).unwrap();
        let mut some = [0; 1000];
        std::os::windows::fs::FileExt::seek_read(&file, &mut some, 30 << 20).unwrap();
        assert!(size == film.len() as u64 && run(30 << 20) >= 100_000 && some == film[30 << 20..][..1000]);
        assert_eq!(run(28 << 20), 0, "this part did not come yet");
        links::pause(&hash);
        shelf.mind_the_pause(&hash);
        until("a pause", || lock(&shelf.handles)[&hash].is_paused());
        // Pieces that were on their way are still written.
        std::thread::sleep(Duration::from_millis(500));
        let still = shelf.progress(link).unwrap().have;
        assert!(still < 38 << 20 && read(&mut *body, 30 << 20, 1000) == film[30 << 20..][..1000], "what is here still plays");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(shelf.progress(link).unwrap().have, still);
        links::pause_flag(&hash).store(false, Relaxed);
        shelf.mind_the_pause(&hash);
        until("going on", || shelf.progress(link).unwrap().have > still);
        drop(body);
        until("rest", || shelf.progress(link).is_none());
        std::thread::sleep(Duration::from_millis(300));
        let had = shelf.kept(link).unwrap().have();
        assert!(had > 0 && shelf.finished(link).is_none(), "{had}");

        // As after the program was started again: it goes on, and by itself nothing did.
        let again = Shelf::new(home, net());
        assert!(again.progress(link).is_none() && again.kept(link).unwrap().have() == had);
        let mut body = again.open(link, &never).unwrap();
        assert!(read(&mut *body, 0, 1000) == film[..1000]);
        let first = again.progress(link).unwrap().have;
        assert!(first + (2 << 20) >= had, "what was here is still here: {first} of {had}");
        until("the end", || { again.progress(link); again.finished(link).is_some() });
        drop(body);
        let file = again.finished(link).unwrap();
        assert!(std::fs::read(&file).unwrap() == film);
        let of = |file: &Path| again.link_of(file).map(|(l, done)| (links::key(&l), done));
        assert_eq!(of(&file), Some((links::key(link), true)), "the file is known by its torrent");
        assert_eq!(of(Path::new(&file.to_string_lossy().to_uppercase())), Some((links::key(link), true)));
        assert_eq!(of(&file.with_file_name("else.mkv")), None);
        until("subtitles", || { again.progress(link); again.subtitles(link).len() == 1 });
        let kept = again.kept(link).unwrap();
        assert!(!kept.parts.iter().any(|p| p.done && p.path.ends_with("other.bin")), "only what is wanted is fetched");
        again.delete(&hash).unwrap();
        assert!(!kept.folder.exists() && again.torrents().is_empty());
        assert_eq!(std::fs::read_to_string(again.folder().join("Film").join("Film.mkv")).unwrap(), "mine");
    }

    /// `TOOLBOX_LINK="magnet:?..." cargo test looks_into_a_link -- --ignored --nocapture` only asks what is in it.
    #[test]
    #[ignore]
    fn looks_into_a_link() {
        let home = crate::scratch::Scratch::new("look");
        let shelf = Shelf::new(home.to_path_buf(), Net { open: true, peers: Vec::new() });
        let start = Instant::now();
        let kept = shelf.find(&std::env::var("TOOLBOX_LINK").unwrap(), &AtomicBool::new(false));
        println!("{} ms: {kept:#?}", start.elapsed().as_millis());
    }
}
