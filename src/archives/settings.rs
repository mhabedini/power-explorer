//! What the user chose for archives, and the passwords that were saved.

use super::make::{Kind, Making, Method};
use super::stream::lock;
use super::Same;
use crate::{places, win};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// So many archives are worked on at the same time.
    pub at_once: usize,
    /// Opens the folder when something was unpacked.
    pub show_after: bool,
    pub same: Same,
    /// Finished downloads that are archives are unpacked.
    pub downloads: bool,
    /// And then the archive goes to the Recycle Bin, when everything came out whole.
    pub downloads_recycle: bool,
    pub presets: Vec<Preset>,
    /// How the last one was made.
    pub last: Making,
    pub recent: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub making: Making,
}

impl Default for Settings {
    fn default() -> Self {
        Self { at_once: 2, show_after: true, same: Same::Ask, downloads: false, downloads_recycle: false, presets: Vec::new(), last: Making::default(), recent: Vec::new() }
    }
}

const RECENT: usize = 12;

impl Settings {
    fn mended(mut self) -> Self {
        self.at_once = self.at_once.clamp(1, 4);
        self.recent.truncate(RECENT);
        let clean = |m: Making| Making { password: None, ..m }.mended();
        self.last = clean(self.last);
        self.presets.retain(|p| !p.name.trim().is_empty());
        for preset in &mut self.presets {
            preset.making = clean(std::mem::take(&mut preset.making));
        }
        self
    }
}

/// Those that are there from the start. Their names are translated.
pub fn built_in() -> Vec<Preset> {
    let base = Making::default();
    [
        ("Balanced 7z", base.clone()),
        ("ZIP for everyone", Making { kind: Kind::Zip, method: Method::Deflate, ..base.clone() }),
        ("As small as possible", Making { level: 9, dictionary: Some(64), ..base.clone() }),
        ("Fast", Making { level: 1, ..base.clone() }),
        ("Only store, do not pack", Making { kind: Kind::Zip, level: 0, ..base.clone() }),
        ("Parts of 25 MB for email", Making { kind: Kind::Zip, split: Some(25 << 20), ..base }),
    ]
    .map(|(name, making)| Preset { name: name.into(), making: making.mended() })
    .into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Sealed {
    name: String,
    /// Only this user on this computer can open it.
    secret: String,
}

struct Shelf {
    settings: Arc<Settings>,
    passwords: Vec<Sealed>,
}

pub struct Kept {
    home: PathBuf,
    shelf: Mutex<Shelf>,
    /// When it was last looked whether another window saved something, and how old the files were.
    looked: Mutex<(Instant, [Option<SystemTime>; 2])>,
}

/// Those of this program.
pub fn kept() -> &'static Kept {
    static KEPT: OnceLock<Kept> = OnceLock::new();
    KEPT.get_or_init(|| Kept::open(crate::scratch::home("archives").unwrap_or_else(places::archives)))
}

fn read<T: serde::de::DeserializeOwned + Default>(file: &Path) -> T {
    std::fs::read(file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

fn ages(home: &Path) -> [Option<SystemTime>; 2] {
    ["settings.json", "passwords.json"].map(|f| std::fs::metadata(home.join(f)).and_then(|m| m.modified()).ok())
}

impl Kept {
    fn open(home: PathBuf) -> Self {
        let settings = read::<Settings>(&home.join("settings.json")).mended();
        let passwords = read(&home.join("passwords.json"));
        let ages = ages(&home);
        Self { home, shelf: Mutex::new(Shelf { settings: Arc::new(settings), passwords }), looked: Mutex::new((Instant::now(), ages)) }
    }

    /// Reads what a small window or another one has saved meanwhile.
    fn look(&self) {
        let mut looked = lock(&self.looked);
        if looked.0.elapsed() < Duration::from_secs(1) {
            return;
        }
        looked.0 = Instant::now();
        let ages = ages(&self.home);
        if ages == looked.1 {
            return;
        }
        looked.1 = ages;
        let mut shelf = lock(&self.shelf);
        if ages[0].is_some() {
            shelf.settings = Arc::new(read::<Settings>(&self.home.join("settings.json")).mended());
        }
        if ages[1].is_some() {
            shelf.passwords = read(&self.home.join("passwords.json"));
        }
    }

    /// Where files lie for a while that are looked at.
    pub fn aside(&self) -> PathBuf {
        self.home.join("open")
    }

    pub fn settings(&self) -> Arc<Settings> {
        self.look();
        lock(&self.shelf).settings.clone()
    }

    pub fn change(&self, how: impl FnOnce(&mut Settings)) {
        // Another window may have saved something meanwhile.
        let _turn = crate::tray::turn("Archives");
        let mut shelf = lock(&self.shelf);
        let file = self.home.join("settings.json");
        let mut settings = if file.exists() { read::<Settings>(&file).mended() } else { (*shelf.settings).clone() };
        how(&mut settings);
        let settings = settings.mended();
        if let Ok(text) = serde_json::to_vec_pretty(&settings) {
            let _ = places::write_safely(&file, &text);
        }
        shelf.settings = Arc::new(settings);
    }

    /// Puts an archive at the top of the recent ones.
    pub fn opened(&self, archive: &Path) {
        let archive = std::path::absolute(archive).unwrap_or_else(|_| archive.to_owned());
        if self.settings().recent.first() != Some(&archive) {
            self.change(|s| {
                s.recent.retain(|r| *r != archive);
                s.recent.insert(0, archive);
            });
        }
    }

    // --- Passwords ---

    pub fn password_names(&self) -> Vec<String> {
        self.look();
        lock(&self.shelf).passwords.iter().map(|p| p.name.clone()).collect()
    }

    pub fn passwords(&self) -> Vec<String> {
        self.look();
        let sealed: Vec<String> = lock(&self.shelf).passwords.iter().map(|p| p.secret.clone()).collect();
        sealed.iter().filter_map(|s| String::from_utf8(win::unseal(s)?).ok()).collect()
    }

    pub fn has_password(&self, password: &str) -> bool {
        self.passwords().iter().any(|p| p == password)
    }

    /// `name` is only for the user, such as where it came from.
    pub fn save_password(&self, name: &str, password: &str) -> bool {
        if password.is_empty() || self.has_password(password) {
            return true;
        }
        let Some(secret) = win::seal(password.as_bytes()) else { return false };
        self.change_passwords(|all| all.insert(0, Sealed { name: name.trim().to_owned(), secret }))
    }

    pub fn drop_password(&self, at: usize) {
        let gone = lock(&self.shelf).passwords.get(at).cloned();
        self.change_passwords(|all| all.retain(|p| Some(p) != gone.as_ref()));
    }

    fn change_passwords(&self, how: impl FnOnce(&mut Vec<Sealed>)) -> bool {
        let _turn = crate::tray::turn("Archives");
        let mut shelf = lock(&self.shelf);
        let file = self.home.join("passwords.json");
        if file.exists() {
            shelf.passwords = read(&file);
        }
        how(&mut shelf.passwords);
        serde_json::to_vec(&shelf.passwords).is_ok_and(|text| places::write_safely(&file, &text).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn it_remembers_but_no_password_in_the_open() {
        let folder = Scratch::new("archive settings");
        let kept = Kept::open(folder.to_path_buf());
        kept.change(|s| {
            s.at_once = 99;
            s.presets.push(Preset { name: "Mine".into(), making: Making { password: Some("geheim".into()), hide_names: true, ..Making::default() } });
        });
        assert!(kept.save_password("From a friend", "geheim") && kept.save_password("Again", "geheim") && kept.save_password("", "zweites"));
        for n in 0..20 {
            kept.opened(&folder.join(format!("{n}.zip")));
        }
        let again = Kept::open(folder.to_path_buf());
        assert_eq!(again.settings(), kept.settings());
        assert_eq!((again.settings().at_once, again.settings().recent.len()), (4, 12));
        assert_eq!(again.settings().recent[0], folder.join("19.zip"));
        assert_eq!(again.settings().presets[0].making, Making::default());
        assert_eq!(again.password_names(), ["", "From a friend"]);
        assert_eq!(again.passwords(), ["zweites", "geheim"]);
        for file in ["settings.json", "passwords.json"] {
            assert!(!std::fs::read_to_string(folder.join(file)).unwrap().contains("geheim"));
        }
        // One window sees what another has saved.
        std::thread::sleep(Duration::from_millis(1100));
        kept.change(|s| s.show_after = false);
        again.save_password("New", "drittes");
        std::thread::sleep(Duration::from_millis(1100));
        assert!(!again.settings().show_after && kept.has_password("drittes"));
        again.drop_password(0);
        again.drop_password(0);
        assert_eq!(Kept::open(folder.to_path_buf()).passwords(), ["geheim"]);
    }

    #[test]
    fn built_in_presets_can_be_made() {
        for preset in built_in() {
            assert_eq!(preset.making.clone().mended(), preset.making, "{}", preset.name);
        }
    }
}
