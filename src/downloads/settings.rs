//! What the user chose for the downloads, and the hours at which something holds.

use crate::media::{library, torrent};
use crate::{places, win};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::FOLDERID_Downloads;

/// Days and a time of day. From 22:00 to 6:00 goes over midnight, and belongs to the day it begins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hours {
    pub on: bool,
    /// Sunday first, as Windows counts.
    pub days: [bool; 7],
    /// In minutes after midnight.
    pub from: u32,
    pub to: u32,
}

impl Default for Hours {
    fn default() -> Self {
        Self { on: false, days: [true; 7], from: 60, to: 7 * 60 }
    }
}

impl Hours {
    pub fn holds(&self, day: usize, minute: u32) -> bool {
        let on = |day: usize| self.days[day % 7];
        if self.from < self.to {
            on(day) && (self.from..self.to).contains(&minute)
        } else {
            on(day) && minute >= self.from || on(day + 6) && minute < self.to
        }
    }

    pub fn hold_now(&self) -> bool {
        let t = unsafe { GetLocalTime() };
        self.holds(t.wDayOfWeek as usize, t.wHour as u32 * 60 + t.wMinute as u32)
    }
}

/// What to do when everything is here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Then {
    #[default]
    Nothing,
    Sleep,
    ShutDown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Goes on near the clock while the window is closed.
    pub tray: bool,
    /// The user was told so once.
    pub told: bool,
    pub notices: bool,
    /// Tells when a link to a file was copied.
    pub watch: bool,
    /// Shows the window for a new download when a browser hands one over.
    pub ask: bool,
    pub folder: Option<PathBuf>,
    /// Each kind of file in a folder of its own.
    pub by_kind: bool,
    /// Where files lie until they are complete.
    pub aside: Option<PathBuf>,
    pub connections: usize,
    pub at_once: usize,
    pub tries: u32,
    pub proxy: String,
    /// Kilobytes a second. 0 is no limit.
    pub down: u64,
    pub up: u64,
    /// Other limits at these hours.
    pub slow: Hours,
    pub slow_down: u64,
    pub slow_up: u64,
    /// Lets others connect to this computer.
    pub listen: bool,
    pub port: u16,
    pub router: bool,
    pub dht: bool,
    pub local: bool,
    pub peers: usize,
    pub blocklist: String,
    /// Sends to others after a torrent is complete, until one of the two is reached. 0 is without.
    pub seed: bool,
    pub ratio: f32,
    pub hours: u32,
    pub queue: Hours,
    pub then: Then,
    /// Of films from YouTube: the height, 0 for the best, and the language of subtitles, or empty.
    pub height: u32,
    pub titles: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tray: true,
            told: false,
            notices: true,
            watch: true,
            ask: true,
            folder: None,
            by_kind: false,
            aside: None,
            connections: 8,
            at_once: 3,
            tries: 7,
            proxy: String::new(),
            down: 0,
            up: 0,
            slow: Hours { from: 8 * 60, to: 18 * 60, ..Default::default() },
            slow_down: 1024,
            slow_up: 100,
            listen: true,
            port: 0,
            router: false,
            dht: true,
            local: true,
            peers: 100,
            blocklist: String::new(),
            seed: true,
            ratio: 1.0,
            hours: 24,
            queue: Hours::default(),
            then: Then::Nothing,
            height: 1080,
            titles: String::new(),
        }
    }
}

impl Settings {
    /// Numbers that make sense, whatever stands in the file.
    pub fn mended(mut self) -> Self {
        self.connections = self.connections.clamp(1, 16);
        self.at_once = self.at_once.clamp(1, 20);
        self.tries = self.tries.clamp(1, 50);
        self.peers = self.peers.clamp(5, 500);
        self.ratio = if self.ratio.is_finite() { self.ratio.clamp(0.0, 100.0) } else { 1.0 };
        self.hours = self.hours.min(24 * 365);
        for hours in [&mut self.slow, &mut self.queue] {
            (hours.from, hours.to) = (hours.from % 1440, hours.to % 1440);
        }
        self
    }

    pub fn base(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| {
            let own = if cfg!(test) || places::is_apart() { None } else { win::known_folder(&FOLDERID_Downloads) };
            own.unwrap_or_else(|| places::downloads().join("files"))
        })
    }

    /// Where a new file goes.
    pub fn folder_for(&self, kind: Kind) -> PathBuf {
        if self.by_kind { self.base().join(kind.folder()) } else { self.base() }
    }

    /// Bytes a second now, down and up.
    pub fn limits(&self) -> (u64, u64) {
        let (down, up) = if self.slow.on && self.slow.hold_now() { (self.slow_down, self.slow_up) } else { (self.down, self.up) };
        (down << 10, up << 10)
    }

    /// `own` when the download manager has torrents. The players never let others in.
    pub fn torrent_rules(&self, own: bool) -> torrent::Rules {
        torrent::Rules {
            listen: own && self.listen,
            port: self.port,
            router: self.router,
            dht: self.dht,
            local: own && self.local,
            peers: self.peers,
            // The library speaks to no other kind.
            proxy: if self.proxy.starts_with("socks5") { self.proxy.replace("socks5h:", "socks5:") } else { String::new() },
            blocklist: self.blocklist.clone(),
        }
    }
}

/// What a file is, by its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Music,
    Documents,
    Programs,
    Archives,
    #[default]
    Other,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Video, Kind::Music, Kind::Documents, Kind::Programs, Kind::Archives, Kind::Other];

    pub fn of(name: &str) -> Self {
        const DOCUMENTS: [&str; 22] = [
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt", "epub", "mobi", "djvu", "csv", "md",
            "tex", "azw3", "xps", "pages", "html",
        ];
        const PROGRAMS: [&str; 11] = ["exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "apk", "bat", "cmd", "ps1", "jar"];
        const ARCHIVES: [&str; 18] = [
            "zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "tar", "zst", "cab", "iso", "img", "lz", "lzma", "wim", "vhd", "vhdx", "dmg",
        ];
        // Older parts of an archive in pieces.
        let end = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let in_list = |list: &[&str]| list.contains(&end.as_str());
        match () {
            _ if in_list(&DOCUMENTS) => Kind::Documents,
            _ if in_list(&PROGRAMS) => Kind::Programs,
            _ if in_list(&ARCHIVES) || end.len() == 3 && end.starts_with('r') && end[1..].bytes().all(|b| b.is_ascii_digit()) => Kind::Archives,
            _ if library::is_audio(name) => Kind::Music,
            _ if library::is_media(name) => Kind::Video,
            _ => Kind::Other,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Video => "Videos",
            Kind::Music => "Music",
            Kind::Documents => "Documents",
            Kind::Programs => "Programs",
            Kind::Archives => "Archives",
            Kind::Other => "Other",
        }
    }

    /// The name of its folder, the same in every language.
    fn folder(self) -> &'static str {
        self.name()
    }

    pub fn glyph(self) -> char {
        match self {
            Kind::Video => '\u{E714}',
            Kind::Music => '\u{EC4F}',
            Kind::Documents => '\u{E8A5}',
            Kind::Programs => '\u{ECAA}',
            Kind::Archives => '\u{F012}',
            Kind::Other => '\u{E7C3}',
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_go_over_midnight() {
        let mut days = [false; 7];
        days[5] = true;
        let night = Hours { on: true, days, from: 22 * 60, to: 6 * 60 };
        assert!(night.holds(5, 23 * 60) && night.holds(6, 60));
        assert!(!night.holds(5, 60) && !night.holds(6, 23 * 60) && !night.holds(6, 6 * 60));
        let day = Hours { on: true, days, from: 60, to: 120 };
        assert!(day.holds(5, 60) && !day.holds(5, 120) && !day.holds(4, 60));
        // Sunday follows Saturday.
        days = [false; 7];
        days[6] = true;
        assert!(Hours { days, ..night }.holds(0, 0));
    }

    #[test]
    fn files_have_a_kind() {
        for (name, kind) in [
            ("a.MP4", Kind::Video),
            ("a.flac", Kind::Music),
            ("a.pdf", Kind::Documents),
            ("setup.exe", Kind::Programs),
            ("a.tar.gz", Kind::Archives),
            ("a.r07", Kind::Archives),
            ("a.jpg", Kind::Other),
            ("none", Kind::Other),
        ] {
            assert_eq!(Kind::of(name), kind, "{name}");
        }
    }

    #[test]
    fn settings_survive_and_are_mended() {
        let s: Settings = serde_json::from_str(r#"{"connections":99,"at_once":0,"ratio":-3.0,"new_one":1}"#).unwrap();
        let s = s.mended();
        assert_eq!((s.connections, s.at_once, s.ratio, s.tries), (16, 1, 0.0, 7));
        assert_eq!(serde_json::from_str::<Settings>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        let s = Settings { proxy: "socks5h://a:1".into(), ..s };
        assert_eq!(s.torrent_rules(true).proxy, "socks5://a:1");
        assert!(!s.torrent_rules(false).listen);
    }
}
