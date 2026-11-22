//! What the player remembers: where each file was left, what was chosen for it, the queue, the
//! folders and playlists. One file for each player, in the user's program data.

use super::links;
use crate::tray;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How much of each end of a file makes up its fingerprint.
const ENDS: u64 = 64 << 10;
/// Fewer seconds in than this is not worth coming back to.
const WORTH: f64 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// One file the player has opened.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Seen {
    /// Its size and a hash of its ends: the same however it is named or wherever it is moved. Or its link.
    pub key: String,
    /// What else it is known by: a film that was downloaded has its link, and the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    pub path: String,
    /// The link of what was opened last as a file, or the other way round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<String>,
    #[serde(default)]
    pub title: String,
    pub size: u64,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    pub finished: bool,
    /// It was seen to the end once, even if it was started again since.
    #[serde(default)]
    pub watched: bool,
    /// When it was last played, in seconds since 1970.
    pub last: u64,
    #[serde(default)]
    pub video: bool,
    /// The audio track chosen, by stream number.
    #[serde(default)]
    pub audio: Option<u32>,
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Seconds the subtitles are shifted by.
    #[serde(default)]
    pub delay: f64,
    #[serde(default = "one")]
    pub rate: f64,
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

fn full() -> f64 {
    1.0
}

impl Seen {
    /// Where to begin the next time: the start again once it was seen to the end.
    pub fn resume_at(&self) -> Option<f64> {
        (!self.finished && self.position >= WORTH).then_some(self.position)
    }

    /// It is left here now.
    pub fn leave_at(&mut self, position: f64, duration: f64) {
        self.position = position;
        self.finished = finished(position, duration);
        self.watched |= self.finished;
        self.last = now();
        if duration > 0.0 {
            self.duration = duration;
        }
    }

    pub fn is(&self, key: &str) -> bool {
        self.key == key || self.also.iter().any(|k| k == key)
    }

    fn know(&mut self, key: String) {
        if !self.is(&key) {
            self.also.push(key);
        }
    }

    /// Takes in what was remembered of the same film under another name. What was played last counts, but not when
    /// it was left again at once.
    fn take_in(&mut self, mut other: Seen) {
        let key = self.key.clone();
        let rank = |s: &Seen| (s.finished || s.position >= WORTH, s.last, s.position);
        if rank(&other) > rank(self) {
            std::mem::swap(self, &mut other);
        }
        let known = std::mem::take(&mut self.also).into_iter().chain([std::mem::replace(&mut self.key, key)]);
        for key in known.chain(other.also).chain([other.key]) {
            self.know(key);
        }
        self.beside = if links::is_link(&self.path) != links::is_link(&other.path) { Some(other.path) } else { self.beside.take().or(other.beside) };
        self.last = self.last.max(other.last);
        self.watched |= other.watched;
        self.size = self.size.max(other.size);
        if self.title.is_empty() {
            self.title = other.title;
        }
    }

    /// How far it got, 0 to 1.
    pub fn progress(&self) -> f32 {
        if self.finished {
            1.0
        } else if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
}

/// Past 95 %, or in the last 30 seconds of something long, it counts as seen.
pub fn finished(position: f64, duration: f64) -> bool {
    duration > 0.0 && (position >= duration * 0.95 || (duration > 120.0 && duration - position <= 30.0))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Playlist {
    pub name: String,
    pub paths: Vec<String>,
}

/// What was open when the program closed.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub queue: Vec<String>,
    pub at: usize,
    pub position: f64,
    /// The player page was the one open.
    #[serde(default)]
    pub on_page: bool,
    /// The list of the library that was open.
    #[serde(default)]
    pub view: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Memory {
    #[serde(default)]
    pub files: Vec<Seen>,
    #[serde(default)]
    pub session: Session,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default = "full")]
    pub volume: f64,
    #[serde(default)]
    pub muted: bool,
    /// Quiet sound is made louder.
    #[serde(default = "yes")]
    pub even: bool,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub repeat: Repeat,
    /// Off: nothing is written down, and what was is forgotten.
    #[serde(default = "yes")]
    pub remember: bool,
    /// As it was when this window last read or wrote the file. What differs is what it changed.
    #[serde(skip)]
    base: Option<Box<Memory>>,
    /// Everything is to go, also what other windows wrote.
    #[serde(skip)]
    forgot: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            session: Session::default(),
            folders: Vec::new(),
            playlists: Vec::new(),
            volume: full(),
            muted: false,
            even: true,
            shuffle: false,
            repeat: Repeat::Off,
            remember: true,
            base: None,
            forgot: false,
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// All that a file or link is known by: the link that it came from, and the file wherever it lies.
fn keys(path: &str) -> Vec<String> {
    links::look_again();
    if links::is_link(path) {
        let file = links::local(path).and_then(|f| fingerprint(&f.to_string_lossy()));
        return std::iter::once(links::key(path)).chain(file).collect();
    }
    match links::key_of_file(path) {
        // Its ends are still to come.
        Some((link, false)) => vec![link],
        of => of.map(|(link, _)| link).into_iter().chain(fingerprint(path)).collect(),
    }
}

/// A file's size and a hash of its first and last 64 KB, as text. Cheap: two small reads.
pub fn fingerprint(path: &str) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut bytes = Vec::with_capacity(2 * ENDS as usize);
    (&mut file).take(ENDS).read_to_end(&mut bytes).ok()?;
    if size > 2 * ENDS {
        use std::io::{Seek, SeekFrom};
        file.seek(SeekFrom::Start(size - ENDS)).ok()?;
        file.take(ENDS).read_to_end(&mut bytes).ok()?;
    } else if size > ENDS {
        file.take(ENDS).read_to_end(&mut bytes).ok()?;
    }
    Some(format!("{size:x}-{:032x}", xxhash_rust::xxh3::xxh3_128(&bytes)))
}

impl Memory {
    pub fn load_from(places: &[PathBuf]) -> Self {
        let mut read = Self::read(places).unwrap_or_default();
        read.base = Some(Box::new(read.clone()));
        read.unite();
        read
    }

    /// Older versions remembered a download and its file apart.
    fn unite(&mut self) {
        let paths: Vec<String> = self.files.iter().map(|s| s.path.clone()).filter(|p| !links::is_link(p)).collect();
        for path in paths {
            let Some((link, done)) = links::key_of_file(&path) else { continue };
            let Some(from) = self.files.iter().position(|s| s.path == path && !s.is(&link)) else { continue };
            if !self.files.iter().any(|s| s.is(&link)) {
                continue;
            }
            let file = self.files.remove(from);
            let key = file.key.clone();
            if let Some(film) = self.files.iter_mut().find(|s| s.is(&link)) {
                film.take_in(file);
                if !done {
                    // It was made of ends that had not come yet.
                    film.also.retain(|k| *k != key);
                }
            }
        }
    }

    fn read(places: &[PathBuf]) -> Option<Self> {
        places.iter().find_map(|p| std::fs::read_to_string(p).ok()).and_then(|text| serde_json::from_str(&text).ok())
    }

    /// Takes in what other windows wrote since, and gives what is to be written. With `guest` the
    /// last session stays that of the first window.
    fn join(&mut self, disk: Self, guest: bool) -> Self {
        let base = self.base.take().map_or_else(Self::default, |b| *b);
        let find = |list: &[Seen], key: &str| list.iter().find(|s| s.key == key).cloned();
        let mut files = Vec::new();
        for mine in &self.files {
            let (old, new) = (find(&base.files, &mine.key), find(&disk.files, &mine.key));
            let same = old.as_ref() == Some(mine);
            files.extend(match new {
                // Another window took it out.
                None => (!same).then(|| mine.clone()),
                Some(new) if same || new.last > mine.last => Some(new),
                Some(_) => Some(mine.clone()),
            });
        }
        // What only the others know. What was known here before was taken out here.
        let news = disk.files.iter().filter(|d| find(&self.files, &d.key).is_none() && find(&base.files, &d.key).is_none());
        files.extend(news.cloned());
        self.files = files;
        fn newer<T: PartialEq>(mine: T, base: &T, disk: T) -> T {
            if mine == *base { disk } else { mine }
        }
        self.folders = newer(std::mem::take(&mut self.folders), &base.folders, disk.folders);
        self.playlists = newer(std::mem::take(&mut self.playlists), &base.playlists, disk.playlists);
        self.remember = newer(self.remember, &base.remember, disk.remember);
        if !self.remember {
            self.files.clear();
        }
        // How this window plays stays as it is, and is only written when it was changed here.
        let mut out = self.clone();
        out.session = if guest { disk.session } else { newer(out.session, &base.session, disk.session) };
        out.volume = newer(out.volume, &base.volume, disk.volume);
        out.muted = newer(out.muted, &base.muted, disk.muted);
        out.even = newer(out.even, &base.even, disk.even);
        out.shuffle = newer(out.shuffle, &base.shuffle, disk.shuffle);
        out.repeat = newer(out.repeat, &base.repeat, disk.repeat);
        out
    }

    /// Written to a new file that then takes the old one's place, so a crash cannot leave half of it.
    pub fn save_to(&mut self, places: &[PathBuf]) {
        // One window at a time.
        let _turn = tray::turn("Memory");
        let out = match Self::read(places) {
            Some(disk) if !std::mem::take(&mut self.forgot) => self.join(disk, tray::is_guest()),
            _ => self.clone(),
        };
        self.base = None;
        self.base = Some(Box::new(self.clone()));
        let Ok(text) = serde_json::to_string(&out) else { return };
        for place in places {
            if let Some(folder) = place.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let fresh = place.with_extension("json.new");
            if std::fs::write(&fresh, &text).is_ok() && std::fs::rename(&fresh, place).is_ok() {
                return;
            }
            let _ = std::fs::remove_file(fresh);
        }
    }

    /// Forgets every file and the queue, but keeps the folders, playlists and settings.
    pub fn forget(&mut self) {
        self.files.clear();
        self.session = Session::default();
        self.forgot = true;
    }

    /// The record of this file, found by its fingerprint, so a renamed or moved file is still known, or by the link
    /// it came from. Made when it is new. The path is brought up to date.
    pub fn seen(&mut self, path: &str) -> Option<&mut Seen> {
        self.seen_by(keys(path), path)
    }

    fn seen_by(&mut self, keys: Vec<String>, path: &str) -> Option<&mut Seen> {
        let first = keys.first()?.clone();
        let found: Vec<usize> = (0..self.files.len()).filter(|&i| keys.iter().any(|k| self.files[i].is(k))).collect();
        let at = match found.split_first() {
            Some((&at, more)) => {
                for &i in more.iter().rev() {
                    let other = self.files.remove(i);
                    self.files[at].take_in(other);
                }
                at
            }
            None => {
                self.files.push(Seen { key: first, path: path.to_owned(), rate: 1.0, ..Seen::default() });
                self.files.len() - 1
            }
        };
        let seen = &mut self.files[at];
        keys.into_iter().for_each(|k| seen.know(k));
        if !links::is_link(path) {
            seen.size = std::fs::metadata(path).map_or(seen.size, |m| m.len());
        }
        let before = std::mem::replace(&mut seen.path, path.to_owned());
        if links::is_link(&before) != links::is_link(path) {
            seen.beside = Some(before);
        }
        Some(seen)
    }

    /// The record of a path, without reading the file.
    pub fn by_path(&self, path: &str) -> Option<&Seen> {
        let is = |p: &str| p.eq_ignore_ascii_case(path);
        self.files.iter().find(|s| is(&s.path)).or_else(|| self.files.iter().find(|s| s.beside.as_deref().is_some_and(is)))
    }

    /// Files started but not seen to the end, the latest first.
    pub fn unfinished(&self) -> Vec<&Seen> {
        let mut list: Vec<&Seen> = self.files.iter().filter(|s| s.resume_at().is_some()).collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.last));
        list
    }

    /// The files played, the latest first.
    pub fn recent(&self) -> Vec<&Seen> {
        let mut list: Vec<&Seen> = self.files.iter().filter(|s| s.last > 0).collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.last));
        list
    }

    /// Files whose path no longer leads to them get their new path, when a file in `found` has
    /// the same size and fingerprint. Returns how many were found again.
    pub fn find_again(&mut self, found: &[String]) -> usize {
        let lost: Vec<usize> = (0..self.files.len()).filter(|&i| !links::is_there(&self.files[i].path)).collect();
        if lost.is_empty() {
            return 0;
        }
        let mut again = 0;
        for path in found {
            let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else { continue };
            if !lost.iter().any(|&i| self.files[i].size == size && !Path::new(&self.files[i].path).exists()) {
                continue;
            }
            let Some(key) = fingerprint(path) else { continue };
            if let Some(&i) = lost.iter().find(|&&i| self.files[i].is(&key)) {
                self.files[i].path = path.clone();
                again += 1;
            }
        }
        again
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same film of a torrent is known again, however its link is written.
    #[test]
    fn links_are_remembered() {
        let mut memory = Memory::default();
        let hash = "ab".repeat(20);
        memory.seen(&format!("magnet:?xt=urn:btih:{hash}&so=2&dn=Film.mkv")).unwrap().position = 600.0;
        let again = memory.seen(&format!("magnet:?xt=urn:btih:{}&so=2&dn=Other%20name.mkv", hash.to_uppercase())).unwrap();
        (again.duration, again.last) = (3600.0, 5);
        assert_eq!((again.position, again.resume_at().is_some()), (600.0, true));
        memory.seen(&format!("magnet:?xt=urn:btih:{hash}&so=3&dn=Next.mkv")).unwrap();
        memory.seen("https://a.example/film.mp4?part=1").unwrap().position = 1.0;
        assert_eq!(memory.files.len(), 3);
        assert_eq!(memory.find_again(&[]), 0);
        assert_eq!(memory.unfinished().len(), 1);
    }

    /// A film that is played while it is downloaded, and later opened from its folder, has one place.
    #[test]
    fn a_download_and_its_file_are_one() {
        let link = format!("magnet:?xt=urn:btih:{}&so=0&dn=Film.mkv", "cd".repeat(20));
        let (torrent, print) = (links::key(&link), "5-ab".to_owned());
        let old = |key: &str, path: &str, position: f64, last: u64| Seen { key: key.into(), path: path.into(), position, last, ..Seen::default() };
        let both = || vec![torrent.clone(), print.clone()];
        let mut memory = Memory { files: vec![old(&print, "C:/Film.mkv", 421.0, 10), old("b", "b", 9.0, 5), old(&torrent, &link, 440.0, 20)], ..Memory::default() };
        assert_eq!(memory.seen_by(both(), "C:/Film.mkv").unwrap().position, 440.0, "where it was played last");
        assert_eq!(memory.files.len(), 2);

        let folder = crate::scratch::Scratch::new("one film");
        let place = [folder.join("video.json")];
        Memory { files: vec![old(&print, "C:/Film.mkv", 7743.0, 10), old(&torrent, &link, 0.5, 20)], ..Memory::default() }.save_to(&place);
        let (mut first, mut second) = (Memory::load_from(&place), Memory::load_from(&place));
        let seen = first.seen_by(both(), &link).unwrap();
        assert_eq!((seen.position, seen.last), (7743.0, 20), "a start that was left at once is no place");
        for path in ["c:/film.mkv", &link] {
            assert_eq!(first.by_path(path).unwrap().position, 7743.0);
        }
        first.save_to(&place);
        // The other window does not bring the second one back.
        second.save_to(&place);
        let mut last = Memory::load_from(&place);
        assert!(last.files.len() == 1 && second.files == last.files);
        // Taken off the list of downloads, and moved.
        assert_eq!(last.seen_by(vec![print.clone()], "D:/Other.mkv").unwrap().position, 7743.0);
        assert_eq!(last.files.len(), 1);
    }

    #[test]
    fn a_moved_file_is_known_by_its_fingerprint() {
        let folder = crate::scratch::Scratch::new("memory");
        std::fs::create_dir_all(folder.join("moved")).unwrap();
        let first = folder.join("film.mp4");
        let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&first, &bytes).unwrap();
        let first = first.to_string_lossy().into_owned();

        let mut memory = Memory::default();
        let seen = memory.seen(&first).unwrap();
        seen.position = 600.0;
        seen.duration = 5400.0;
        let key = seen.key.clone();

        let moved = folder.join("moved").join("renamed.mp4").to_string_lossy().into_owned();
        std::fs::rename(&first, &moved).unwrap();
        assert_eq!(memory.find_again(std::slice::from_ref(&moved)), 1);
        assert_eq!(memory.by_path(&moved).unwrap().key, key);
        let seen = memory.seen(&moved).unwrap();
        assert_eq!(seen.resume_at(), Some(600.0));
        assert_eq!(memory.files.len(), 1);

        // Saved and read back, through a new file that takes the old one's place.
        let place = [folder.join("media.json")];
        memory.save_to(&place);
        memory.save_to(&place);
        let back = Memory::load_from(&place);
        assert_eq!(back.files.len(), 1);
        assert_eq!(back.files[0].position, 600.0);
        assert!(!folder.join("media.json.new").exists());
    }

    /// Two windows, each with its own copy in memory and one file for both.
    #[test]
    fn windows_do_not_undo_each_other() {
        let folder = crate::scratch::Scratch::new("windows");
        let place = [folder.join("video.json")];
        let seen = |key: &str, position: f64, last: u64| Seen { key: key.into(), path: key.into(), position, last, ..Seen::default() };
        let mut first = Memory::load_from(&place);
        first.files = vec![seen("a", 10.0, 1), seen("b", 10.0, 1), seen("c", 10.0, 1)];
        first.save_to(&place);
        let mut second = Memory::load_from(&place);
        // Each plays a film of its own. One takes a film out and changes how loud it is.
        first.files[0].position = 500.0;
        first.files.push(seen("d", 1.0, 9));
        first.save_to(&place);
        second.files[1].position = 700.0;
        second.files.retain(|s| s.key != "c");
        (second.volume, second.folders) = (1.5, vec!["films".into()]);
        second.save_to(&place);
        first.muted = true;
        first.save_to(&place);
        let on_disk = Memory::load_from(&place);
        let all: Vec<_> = on_disk.files.iter().map(|s| (s.key.as_str(), s.position)).collect();
        assert_eq!(all, [("a", 500.0), ("b", 700.0), ("d", 1.0)]);
        assert!(on_disk.muted && on_disk.volume == 1.5 && on_disk.folders == ["films"] && first.folders == ["films"]);
        assert_eq!(first.volume, 1.0, "the other window is not made louder");
        // What is cleared in one does not come back from the other.
        second.forget();
        second.save_to(&place);
        first.save_to(&place);
        assert!(Memory::load_from(&place).files.is_empty());
    }

    #[test]
    fn the_end_counts_as_seen() {
        assert!(!finished(60.0, 5400.0));
        assert!(finished(5380.0, 5400.0));
        assert!(finished(96.0, 100.0));
        // A short clip is not seen just because its last 30 seconds are all of it.
        assert!(!finished(10.0, 40.0));
        let seen = Seen { position: 3.0, duration: 100.0, ..Seen::default() };
        assert_eq!(seen.resume_at(), None);
    }

    #[test]
    fn old_files_read_with_defaults() {
        let memory: Memory = serde_json::from_str(r#"{"files":[{"key":"a","path":"p","size":1,"position":9,"duration":20,"finished":false,"last":5}]}"#).unwrap();
        assert!(memory.remember);
        assert_eq!(memory.files[0].rate, 1.0);
        assert!(memory.volume == 1.0 && memory.even);
    }
}
