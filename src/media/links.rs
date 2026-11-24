//! Things to play that are no file on this computer: a web address, or one file of a torrent. The
//! queue, the history and the playlists hold them as text beside the paths of files.

use super::ffmpeg::Body;
use super::web::Opened;
use super::{join, sites, subs, torrent, web};
use crate::tray;
use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What the user gave to be played.
#[derive(Debug, PartialEq)]
pub enum Link {
    /// The address of a film, a song or a stream.
    Web(String),
    /// A magnet link, or the address or path of a torrent file, which is still to be looked into.
    Torrent(String),
}

fn starts(text: &str, with: &str) -> bool {
    text.get(..with.len()).is_some_and(|s| s.eq_ignore_ascii_case(with))
}

pub fn is_web(path: &str) -> bool {
    starts(path, "http://") || starts(path, "https://")
}

pub fn is_torrent(path: &str) -> bool {
    starts(path, "magnet:")
}

pub fn is_link(path: &str) -> bool {
    is_web(path) || is_torrent(path)
}

pub fn is_torrent_file(path: &str) -> bool {
    let end = Path::new(path.split(['?', '#']).next().unwrap_or(path)).extension();
    end.is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
}

/// What a link is remembered by: a torrent by its content, whatever else is in the link.
pub fn key(link: &str) -> String {
    // A film is the same in every quality.
    torrent::key_of(link).unwrap_or_else(|| format!("web:{}", if sites::wants_sound(link) || !sites::is_youtube(link) { link } else { sites::plain(link) }))
}

/// Another window than the first learns of downloads that came or were completed since.
pub fn look_again() {
    if tray::is_guest() {
        torrent::shelf().look_again();
        web::store().look_again();
    }
}

/// The same for a file on this computer that came from a link, and whether all of it is here.
pub fn key_of_file(path: &str) -> Option<(String, bool)> {
    let path = Path::new(path);
    let of = torrent::shelf().link_of(path).or_else(|| web::store().link_of(path).map(|link| (link, true)));
    of.map(|(link, done)| (key(&link), done))
}

/// Whether two paths lead to the same place, whichever way they are written.
pub fn same_place(a: &Path, b: &Path) -> bool {
    let text = |p: &Path| p.to_string_lossy().replace('/', "\\");
    text(a).eq_ignore_ascii_case(&text(b))
}

/// Whether there is something to play: links are taken to work until they are tried.
pub fn is_there(path: &str) -> bool {
    is_link(path) || Path::new(path).exists()
}

/// The file on this computer that a path or link stands for: itself, or what a torrent brought once
/// all of it is here.
pub fn local(path: &str) -> Option<PathBuf> {
    match () {
        _ if is_torrent(path) => torrent::shelf().finished(path),
        _ if is_web(path) => web::store().finished(path),
        _ => Some(path.into()),
    }
}

/// What has arrived of a link so far, to be read beside the player without fetching anything. A part
/// that is not here is an error.
pub fn peek(link: &str) -> Option<Box<dyn Body>> {
    let (file, size, run) = if is_torrent(link) { torrent::shelf().peek(link)? } else { web::store().peek(link)? };
    Some(Box::new(Here { file, size, run, at: 0 }))
}

/// Which parts of a film or song are here while it is downloaded, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Stands {
    /// Of a file with this size.
    Bytes(Vec<(u64, u64)>, u64),
    /// Of a stream, as shares of all its pieces.
    Shares(Vec<(f32, f32)>),
}

/// `None` when all of it is here, or nothing is known.
pub fn stands(link: &str) -> Option<Stands> {
    if !is_link(link) || local(link).is_some() {
        return None;
    }
    if is_torrent(link) { torrent::shelf().stands(link) } else { web::store().stands(link) }
}

/// How many bytes are here from a place on.
pub type Run = Box<dyn Fn(u64) -> u64 + Send>;

struct Here {
    file: std::fs::File,
    size: u64,
    run: Run,
    at: u64,
}

impl Body for Here {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.size {
            return Ok(0);
        }
        let most = (self.run)(self.at).min(to.len() as u64) as usize;
        if most == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let read = std::os::windows::fs::FileExt::seek_read(&self.file, &mut to[..most], self.at)?;
        self.at += read as u64;
        Ok(read)
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
        }
        .ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }

    fn size(&self) -> Option<u64> {
        Some(self.size)
    }
}

/// The link, or all films or songs of its torrent.
pub fn with_others(link: &str, plays: impl Fn(&str) -> bool) -> Vec<String> {
    let list = torrent::shelf().kept(link).filter(|_| is_torrent(link)).map(|k| k.to_play(plays)).unwrap_or_default();
    // The torrent may have been deleted, and the name in an older link differ.
    let same = |l: &String| if key(l) == key(link) { link.to_owned() } else { l.clone() };
    let list: Vec<String> = list.iter().map(same).collect();
    if list.iter().any(|l| l == link) { list } else { vec![link.to_owned()] }
}

/// Subtitle files that belong to a film.
pub fn subtitles(path: &str) -> Vec<String> {
    if is_torrent(path) {
        return torrent::shelf().subtitles(path);
    }
    // Those of a film from the web are here before the film is.
    let coming = || web::store().find(path).filter(|_| sites::is_site(path)).map(|s| s.file);
    local(path).or_else(coming).map(|p| subs::beside(&p.to_string_lossy())).unwrap_or_default()
}

/// How far a link has come.
pub struct Coming {
    /// 0 to 1.
    pub share: f32,
    /// Bytes a second.
    pub speed: u64,
    pub people: usize,
    pub torrent: bool,
    pub paused: bool,
}

/// What a link is called in the list of what was saved: the hash of its torrent, or itself.
pub fn id_of(link: &str) -> String {
    torrent::hash_in(link).filter(|_| is_torrent(link)).unwrap_or_else(|| link.to_owned())
}

/// Whether the user paused a download. Everything that fetches holds one of these and looks at it.
pub fn pause_flag(id: &str) -> Arc<AtomicBool> {
    flags().get_or_insert_with(paused_before).entry(id.to_owned()).or_default().clone()
}

type Flags = HashMap<String, Arc<AtomicBool>>;

fn flags() -> std::sync::MutexGuard<'static, Option<Flags>> {
    static FLAGS: Mutex<Option<Flags>> = Mutex::new(None);
    FLAGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The list of what is paused, which outlives the program.
fn paused_file() -> Option<PathBuf> {
    (!cfg!(test)).then(|| crate::places::links().join("paused.json"))
}

fn paused_before() -> Flags {
    let text = paused_file().and_then(|f| std::fs::read(f).ok());
    let ids: Vec<String> = text.and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    ids.into_iter().map(|id| (id, Arc::new(AtomicBool::new(true)))).collect()
}

fn set_paused(id: &str, on: bool) {
    if pause_flag(id).swap(on, Relaxed) == on {
        return;
    }
    let Some(file) = paused_file() else { return };
    let ids: Vec<String> = flags().iter().flatten().filter(|f| f.1.load(Relaxed)).map(|f| f.0.clone()).collect();
    if let (Some(folder), Ok(text)) = (file.parent(), serde_json::to_vec(&ids)) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(&file, text);
    }
}

pub fn is_paused(id: &str) -> bool {
    pause_flag(id).load(Relaxed)
}

/// Whether something reads it, such as a player, so that it comes when it is not paused.
pub fn is_open(id: &str) -> bool {
    if is_web(id) { web::store().is_open(id) } else { torrent::shelf().is_open(id) }
}

/// Nothing more of it comes over the network. What is here still plays.
pub fn pause(id: &str) {
    set_paused(id, true);
    stop_fetching(id);
    if !is_web(id) {
        torrent::shelf().mind_the_pause(id);
    }
}

pub fn go_on(id: &str) {
    set_paused(id, false);
    if is_web(id) {
        web::store().start(id);
    } else {
        torrent::shelf().mind_the_pause(id);
    }
}

/// `None` when nothing of it is saved, as of a broadcast.
pub fn coming(link: &str) -> Option<Coming> {
    let torrent = is_torrent(link);
    let paused = is_paused(&id_of(link));
    let progress = if torrent { torrent::shelf().progress(link) } else { web::store().progress(link) };
    if local(link).is_some() {
        return Some(Coming { share: 1.0, speed: 0, people: 0, torrent, paused: false });
    }
    if let Some(p) = progress {
        return Some(Coming { share: (p.have as f32 / p.size.max(1) as f32).min(0.99), speed: p.speed, people: p.people, torrent, paused });
    }
    let saved = web::store().find(link).filter(|s| s.stream)?;
    Some(Coming { share: saved.stream_share(), speed: 0, people: 0, torrent, paused })
}

/// What is fetched to its end without being played, by its name in the list, and how to stop it.
static FETCHING: Mutex<Option<HashMap<String, Arc<AtomicBool>>>> = Mutex::new(None);

fn fetching() -> MutexGuard<'static, Option<HashMap<String, Arc<AtomicBool>>>> {
    FETCHING.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_fetching(id: &str) -> bool {
    fetching().as_ref().is_some_and(|f| f.contains_key(id))
}

pub fn stop_fetching(id: &str) {
    if let Some(stop) = fetching().as_mut().and_then(|f| f.remove(id)) {
        stop.store(true, Relaxed);
    }
}

/// Fetches these links to their end, one after another.
pub fn fetch_rest(id: &str, links: Vec<String>, wake: eframe::egui::Context) {
    go_on(id);
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(before) = fetching().get_or_insert_default().insert(id.to_owned(), stop.clone()) {
        before.store(true, Relaxed);
    }
    let id = id.to_owned();
    std::thread::spawn(move || {
        for link in &links {
            fetch(link, &stop);
        }
        // Unless it was stopped, and perhaps begun again since.
        if !stop.load(Relaxed) {
            stop_fetching(&id);
        }
        wake.request_repaint();
    });
}

fn fetch(link: &str, stop: &Arc<AtomicBool>) {
    const MOMENT: Duration = Duration::from_millis(500);
    /// Moments without a byte before it is tried anew, and how often that is done.
    const QUIET: u32 = 60;
    const TRIES: u32 = 5;
    let go_on = || !stop.load(Relaxed) && local(link).is_none();
    for _ in 0..TRIES {
        if !go_on() {
            return;
        }
        let opened = if is_torrent(link) { torrent::shelf().open(link, stop).map(Opened::File) } else { web::store().open(link, stop) };
        match opened {
            // It comes for as long as it is open.
            Ok(_open @ (Opened::File(_) | Opened::Pair(_))) => {
                let (mut had, mut quiet) = (0.0, 0);
                while go_on() && quiet < QUIET {
                    std::thread::sleep(MOMENT);
                    let share = coming(link).map_or(0.0, |c| c.share);
                    // Few people may have a torrent, and come only now and then.
                    quiet = if share != had || is_torrent(link) { 0 } else { quiet + 1 };
                    had = share;
                }
            }
            Ok(Opened::Stream { .. }) => {
                if let Some(saved) = web::store().find(link) {
                    join::join(&saved, stop, || !stop.load(Relaxed));
                }
            }
            Err(_) => {}
        }
        for _ in 0..10 {
            if go_on() {
                std::thread::sleep(MOMENT);
            }
        }
    }
}

/// What the user typed or pasted, if it can be a link.
pub fn read(text: &str) -> Option<Link> {
    // With a link come other lines, when more than it was marked.
    text.lines().take(50).find_map(read_line)
}

fn read_line(text: &str) -> Option<Link> {
    // As it stands in the source of a page.
    let text = text.replace("&amp;", "&");
    // Words may stand before a magnet link.
    let text = text.to_ascii_lowercase().find("magnet:?").map_or(&*text, |at| &text[at..]);
    let text = text.trim().trim_matches(['"', '\'', '<', '>']).trim();
    if text.is_empty() {
        return None;
    }
    if is_torrent(text) {
        let text = &text.replace("%3A", ":").replace("%3a", ":");
        return torrent::hash_in(text).map(|_| Link::Torrent(text.to_owned()));
    }
    if text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(Link::Torrent(format!("magnet:?xt=urn:btih:{text}")));
    }
    // As copied from the address bar of a browser that leaves out the start.
    let address = if starts(text, "www.") { format!("https://{text}") } else { text.to_owned() };
    if is_web(&address) {
        let host = address.split("//").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("");
        if host.is_empty() || address.contains(' ') {
            return None;
        }
        if let Some(link) = sites::tidy(&address) {
            return Some(Link::Web(link));
        }
        return Some(if is_torrent_file(&address) { Link::Torrent(address) } else { Link::Web(address) });
    }
    (is_torrent_file(text) && Path::new(text).is_file()).then(|| Link::Torrent(text.to_owned()))
}

/// "%20" back to a space.
pub fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// So that a name can stand in a link.
pub fn encoded(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    text.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The name of the file that a link leads to, with its extension when it has one, or else the site.
/// The trackers that a magnet link names.
pub fn trackers_in(link: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for tracker in link.split(['?', '&']).filter_map(|p| p.strip_prefix("tr=")).map(decoded) {
        if !tracker.is_empty() && !all.contains(&tracker) {
            all.push(tracker);
        }
    }
    all
}

pub fn file_name(link: &str) -> String {
    if is_torrent(link) {
        let name = link.split(['?', '&']).find_map(|p| p.strip_prefix("dn="));
        return name.map_or_else(|| "Torrent".to_owned(), |n| decoded(&n.replace('+', " ")));
    }
    if sites::is_site(link) {
        return sites::file_name(link);
    }
    let rest = link.split("//").nth(1).unwrap_or(link);
    let mut parts = rest.split(['?', '#']).next().unwrap_or(rest).split('/');
    let site = parts.next().unwrap_or(rest);
    // "index.m3u8" says nothing, but the folder it is in may.
    let empty = |n: &&str| n.is_empty() || ["index", "master", "playlist"].contains(&n.split('.').next().unwrap_or(""));
    let name = parts.rev().find(|n| !empty(n)).unwrap_or(site);
    decoded(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_paste() {
        let web = |s: &str| Some(Link::Web(s.into()));
        assert_eq!(read(" https://a.example/film.mp4\r\n"), web("https://a.example/film.mp4"));
        assert_eq!(read("www.a.example/x"), web("https://www.a.example/x"));
        assert_eq!(read("\"HTTP://a.example/film.mkv?key=1\""), web("HTTP://a.example/film.mkv?key=1"));
        let hash = "0123456789abcdef0123456789ABCDEF01234567";
        assert_eq!(read(hash), Some(Link::Torrent(format!("magnet:?xt=urn:btih:{hash}"))));
        let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Some+Film");
        assert_eq!(read(&magnet), Some(Link::Torrent(magnet.clone())));
        assert_eq!(read("https://a.example/x.torrent?a=1"), Some(Link::Torrent("https://a.example/x.torrent?a=1".into())));
        assert_eq!(read(&format!("Magnet: magnet:?xt=urn%3Abtih%3A{hash}&amp;dn=A")), Some(Link::Torrent(format!("magnet:?xt=urn:btih:{hash}&dn=A"))));
        assert_eq!(read("Some film\n\n  https://a.example/film.mp4 \n"), web("https://a.example/film.mp4"));
        for no in ["", "hello", "https://", "C:\\none.torrent", "magnet:?dn=x", "file:///C:/x.mp4", "https://a.example/one two"] {
            assert_eq!(read(no), None, "{no}");
        }
    }

    /// A download goes on without the player until it is whole, or until it is stopped.
    #[test]
    fn fetches_the_rest() {
        let film: Vec<u8> = (0..4 << 20).map(|n: u32| (n.wrapping_mul(2654435761) >> 24) as u8).collect();
        let site = web::tests::site(vec![("/rest.mp4", "video/mp4", film.clone())], true);
        let link = format!("{}/rest.mp4", site.address);
        site.slow.store(20_000, Relaxed);
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let start = std::time::Instant::now();
            while !done() {
                assert!(start.elapsed() < Duration::from_secs(20), "too slow: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        fetch_rest(&link, vec![link.clone()], Default::default());
        wait("beginning", &|| coming(&link).is_some_and(|c| c.share > 0.05));
        assert!(is_fetching(&link) && local(&link).is_none());
        stop_fetching(&link);
        wait("stopping", &|| web::store().progress(&link).is_none());
        assert!(!is_fetching(&link) && web::store().find(&link).is_some_and(|s| s.have() > 0 && !s.done));
        fetch_rest(&link, vec![link.clone()], Default::default());
        wait("going on", &|| coming(&link).is_some_and(|c| c.share > 0.4));
        pause(&link);
        wait("a pause", &|| !is_open(&link));
        assert!(coming(&link).is_none() && is_paused(&link) && !is_fetching(&link));
        site.slow.store(0, Relaxed);
        fetch_rest(&link, vec![link.clone()], Default::default());
        assert!(!is_paused(&link));
        wait("the end", &|| local(&link).is_some() && !is_fetching(&link));
        assert!(std::fs::read(local(&link).unwrap()).unwrap() == film);
        assert_eq!(coming(&link).unwrap().share, 1.0);
        web::store().delete(&link).unwrap();
    }

    /// `TOOLBOX_LINK=https://... cargo test asks_a_site -- --ignored --nocapture` only asks what is there.
    #[test]
    #[ignore]
    fn asks_a_site() {
        match web::store().open(&std::env::var("TOOLBOX_LINK").unwrap(), &AtomicBool::new(false)) {
            Ok(Opened::Pair(all)) => println!("files of {:?} bytes", all.iter().map(|b| b.size()).collect::<Vec<_>>()),
            Ok(Opened::File(body)) => println!("a file of {:?} bytes", body.size()),
            Ok(Opened::Stream { url, .. }) => println!("a stream at {url}"),
            Err(why) => println!("{why}"),
        }
    }

    #[test]
    fn links_have_names() {
        assert_eq!(file_name("https://a.example/films/My%20Film%20%281%29.mkv?x=/y.mp4"), "My Film (1).mkv");
        assert_eq!(file_name("https://a.example/live/news/index.m3u8"), "news");
        assert_eq!(file_name("https://a.example"), "a.example");
        assert_eq!(file_name("magnet:?xt=urn:btih:00&so=1&dn=A%20%26%20B.mkv"), "A & B.mkv");
        assert_eq!(decoded(&encoded("فیلم & 100%.mkv")), "فیلم & 100%.mkv");
        assert_eq!(decoded("100%"), "100%");
    }
}
