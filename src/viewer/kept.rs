//! Where the reader stopped in a PDF. It is kept as the place in a film is, and not when the player for films is told to
//! remember nothing.

use crate::media::memory::{Memory, fingerprint, now};
use crate::places;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The page, and how far down on it.
pub type Place = (u32, f32);

#[derive(Serialize, Deserialize)]
struct Kept {
    /// Its size and a hash of its ends, so that it is known under another name too.
    key: String,
    place: Place,
    last: u64,
}

const MOST: usize = 500;

fn list() -> PathBuf {
    // Tests do not touch what the user has.
    #[cfg(test)]
    if let Some(folder) = crate::scratch::home("viewer list") {
        let _ = std::fs::create_dir_all(&folder);
        return folder.join("viewer.json");
    }
    places::data().join("viewer.json")
}

/// The user wants it so.
fn wanted() -> bool {
    cfg!(test) || Memory::load_from(&[places::media("video")]).remember
}

fn read(list: &Path) -> Vec<Kept> {
    std::fs::read(list).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Reads from the drive, so not for the thread of the window.
pub fn find(file: &Path) -> Option<Place> {
    if !wanted() {
        return None;
    }
    let key = fingerprint(&file.to_string_lossy())?;
    read(&list()).into_iter().find(|k| k.key == key).map(|k| k.place).filter(|p| p.1.is_finite())
}

/// The start of a file is not worth keeping, and takes away what was kept before.
pub fn keep(file: &Path, place: Place) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let list = list();
    if !wanted() {
        let _ = std::fs::remove_file(&list);
        return;
    }
    let Some(key) = fingerprint(&file.to_string_lossy()) else { return };
    let mut all = read(&list);
    let count = all.len();
    all.retain(|k| k.key != key);
    if place.0 > 0 || place.1 > 0.2 {
        all.insert(0, Kept { key, place, last: now() });
    } else if all.len() == count {
        return;
    }
    all.truncate(MOST);
    if let Ok(text) = serde_json::to_vec(&all) {
        let _ = places::write_safely(&list, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_place_is_kept_by_what_is_in_the_file() {
        let folder = Scratch::new("viewer kept");
        let [a, b] = ["a.pdf", "b.pdf"].map(|n| folder.join(n));
        std::fs::write(&a, "one that is read").unwrap();
        assert_eq!(find(&a), None);
        keep(&a, (7, 0.5));
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(find(&b), Some((7, 0.5)));
        keep(&b, (0, 0.0));
        assert_eq!(find(&b), None, "back at the start");
    }
}
