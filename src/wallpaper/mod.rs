//! Wallpapers: free pictures from the internet for the desktop, by hand or every day by itself. See docs/design/wallpapers.md.

mod desktop;
pub mod sources;
mod turns;

pub use desktop::own_back;
pub use sources::{Found, Picture, Source, What};
pub use turns::run;

use crate::{places, tray, win};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// What the desktop looked like before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    position: i32,
    /// Each screen, as Windows calls it, with its picture.
    screens: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// After so many hours another picture comes by itself. 24 is a new one each day, 0 is never.
    pub every: u32,
    pub from: Source,
    pub now: Option<Picture>,
    /// The seconds since 1970 when it came.
    pub since: u64,
    pub kept: Vec<Picture>,
    pub before: Option<Before>,
    /// What came by itself lately, so that it does not come again soon.
    seen: Vec<String>,
}

const RUN: &str = r"Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Windows Toolbox Wallpaper";

fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Settings {
    fn file() -> PathBuf {
        places::data().join("wallpaper.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Changes them, one program after the other.
    pub fn change(how: impl FnOnce(&mut Settings)) -> Self {
        let _turn = tray::turn("Wallpaper settings");
        let mut settings = Self::load();
        how(&mut settings);
        if let Ok(text) = serde_json::to_string(&settings) {
            let _ = places::write_safely(&Self::file(), text.as_bytes());
        }
        settings
    }

    pub fn keeps(&self, picture: &Picture) -> bool {
        self.kept.iter().any(|k| (k.source, &k.id) == (picture.source, &picture.id))
    }

    /// Whether it is time for another picture.
    fn is_due(&self, now: u64) -> bool {
        match self.every {
            0 => false,
            _ if self.since > now + 3600 => true,
            // On another day, also when that is only an hour later.
            24.. => win::local_time(now)[..10] != win::local_time(self.since)[..10],
            hours => now >= self.since + hours as u64 * 3600,
        }
    }
}

/// Puts a picture into the user's own ones, or takes it out.
pub fn keep(picture: &Picture) {
    Settings::change(|s| {
        if s.keeps(picture) {
            s.kept.retain(|k| (k.source, &k.id) != (picture.source, &picture.id));
        } else {
            s.kept.insert(0, picture.clone());
        }
    });
}

/// Makes a picture the wallpaper. It waits for the internet.
pub fn put(picture: &Picture) -> Result<(), String> {
    desktop::put(picture)?;
    Settings::change(|s| (s.now, s.since) = (Some(picture.clone()), clock()));
    Ok(())
}

/// Saves the picture where the user finds it, and gives the file.
pub fn save(picture: &Picture) -> Result<PathBuf, String> {
    let folder = win::pictures().ok_or("Windows does not say where your pictures are.")?.join("Wallpapers");
    save_in(&folder, picture, &sources::file(picture)?)
}

fn save_in(folder: &std::path::Path, picture: &Picture, bytes: &[u8]) -> Result<PathBuf, String> {
    let bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let words: String = picture.title.chars().map(|c| if bad(c) { ' ' } else { c }).take(80).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = words.trim_matches(['.', ' ']);
    let name = if name.is_empty() { "Picture" } else { name };
    let free = (1..).map(|n| if n == 1 { folder.join(format!("{name}.jpg")) } else { folder.join(format!("{name} {n}.jpg")) });
    let file = free.into_iter().find(|f| !f.exists() || std::fs::read(f).is_ok_and(|b| b == bytes)).ok_or("")?;
    places::write_safely(&file, bytes).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Lets a new picture come by itself, or not any more.
pub fn turn(every: u32, from: Source) {
    Settings::change(|s| (s.every, s.from) = (every, from));
    tell_windows(every > 0);
    if every > 0 {
        start();
    }
    turns::hear();
}

fn tell_windows(on: bool) {
    if !places::is_apart() {
        let exe = std::env::current_exe().unwrap_or_default();
        let command = format!("\"{}\" --wallpaper", exe.display());
        win::set_own_string(RUN, RUN_NAME, on.then_some(&command));
    }
}

/// Starts what changes it when that is wanted and does not run, as after an update.
pub fn start() {
    if !places::is_apart() && Settings::load().every > 0 && !turns::runs() {
        let _ = crate::search::things::own(&["--wallpaper"]);
    }
}

/// Takes out what Windows was told, for when the program is removed.
pub fn forget_in_windows() {
    win::set_own_string(RUN, RUN_NAME, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_comes_in_time() {
        let day = 1_790_000_000;
        let s = |every| Settings { every, since: day, ..Default::default() };
        assert!(!s(0).is_due(day + 1_000_000));
        assert!(!s(1).is_due(day + 3599) && s(1).is_due(day + 3600));
        assert!(!s(24).is_due(day) && s(24).is_due(day + 86_400));
        assert!(s(1).is_due(day - 9_000), "the clock was put back");
        // What an older version wrote is no trouble.
        let old: Settings = serde_json::from_str(r#"{"on":true,"film":"C:\\a.mp4","fit":false,"screens":{}}"#).unwrap();
        assert_eq!(old, Settings::default());
    }

    #[test]
    fn it_is_saved_under_its_name() {
        let folder = crate::scratch::Scratch::new("wallpaper");
        let p = Picture { title: "A lake: \"Zell\" / Austria?".into(), ..Default::default() };
        let name = |f: PathBuf| f.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(save_in(&folder, &p, b"one").unwrap()), "A lake Zell Austria.jpg");
        assert_eq!(name(save_in(&folder, &p, b"one").unwrap()), "A lake Zell Austria.jpg", "not twice");
        assert_eq!(name(save_in(&folder, &p, b"two").unwrap()), "A lake Zell Austria 2.jpg");
        assert_eq!(name(save_in(&folder, &Picture::default(), b"x").unwrap()), "Picture.jpg");
    }
}
