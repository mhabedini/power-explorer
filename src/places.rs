//! Where the program keeps what it saves. It is installed where a user may not write, so the
//! settings and the memory of the players are in the user's own program data, and reports are in
//! Documents.

use crate::win;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_LocalAppData};

static APART: OnceLock<PathBuf> = OnceLock::new();

/// For the picture tour: everything goes to this folder, and nothing of the user is touched.
pub fn keep_apart(folder: &Path) {
    let _ = APART.set(folder.to_owned());
}

pub fn is_apart() -> bool {
    APART.get().is_some()
}

pub fn data() -> PathBuf {
    if let Some(folder) = APART.get() {
        return folder.clone();
    }
    win::known_folder(&FOLDERID_LocalAppData).unwrap_or_else(std::env::temp_dir).join("Windows Toolbox")
}

pub fn settings() -> PathBuf {
    data().join("settings.json")
}

/// What the program knows of torrents. The films themselves are in the user's downloads.
pub fn torrents() -> PathBuf {
    data().join("torrents")
}

/// The same for what was saved from the web.
pub fn links() -> PathBuf {
    data().join("links")
}

/// The list of the download manager.
pub fn downloads() -> PathBuf {
    data().join("downloads")
}

/// Settings and passwords of the archives, and files that were opened from inside one.
pub fn archives() -> PathBuf {
    data().join("archives")
}

/// The extension for browsers.
pub fn browser() -> PathBuf {
    data().join("browser")
}

/// Writes a file so that after a power cut there is either the old one or the new one.
pub fn write_safely(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut fresh = to.to_owned().into_os_string();
    fresh.push(".new");
    let mut file = std::fs::File::create(&fresh)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(fresh, to)
}

/// `name` is the player's: "music" or "video".
pub fn media(name: &str) -> PathBuf {
    data().join(format!("{name}.json"))
}

pub fn reports() -> Option<PathBuf> {
    Some(win::known_folder(&FOLDERID_Documents)?.join("Power Explorer Reports"))
}

/// The program used to be one file that kept everything beside itself. What is still there is
/// copied over once, and the old files stay.
pub fn adopt() {
    if let Some(folder) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        adopt_from(folder, &data());
    }
}

fn adopt_from(old: &Path, new: &Path) {
    let files = [
        ("Windows Toolbox settings.json", "settings.json"),
        ("LapCheck settings.json", "settings.json"),
        ("Windows Toolbox music.json", "music.json"),
        ("Windows Toolbox video.json", "video.json"),
    ];
    for (from, to) in files {
        let (from, to) = (old.join(from), new.join(to));
        if from.is_file() && !to.exists() {
            let _ = std::fs::create_dir_all(new);
            let _ = std::fs::copy(from, to);
        }
    }
}

/// Deletes the settings and what the players remember, but no report.
pub fn forget() {
    let folder = data();
    for name in ["settings.json", "music.json", "video.json", "search.json", "search-settings.json", "island.json", "island-settings.json", "widths.json"] {
        let _ = std::fs::remove_file(folder.join(name));
    }
    let _ = std::fs::remove_dir_all(torrents());
    let _ = std::fs::remove_dir_all(links());
    let _ = std::fs::remove_dir_all(downloads());
    let _ = std::fs::remove_dir_all(archives());
    let _ = std::fs::remove_dir_all(browser());
    // Only goes when it is empty.
    let _ = std::fs::remove_dir(folder);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_move_in_once() {
        let folder = crate::scratch::Scratch::new("places");
        let (old, new) = (folder.join("old"), folder.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("LapCheck settings.json"), "first").unwrap();
        std::fs::write(old.join("Windows Toolbox video.json"), "films").unwrap();
        adopt_from(&old, &new);
        std::fs::write(old.join("LapCheck settings.json"), "second").unwrap();
        adopt_from(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "first");
        assert_eq!(std::fs::read_to_string(new.join("video.json")).unwrap(), "films");
        assert!(!new.join("music.json").exists() && old.join("Windows Toolbox video.json").exists());
    }
}
