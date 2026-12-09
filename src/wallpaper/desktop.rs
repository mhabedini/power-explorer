//! The wallpaper of Windows: what it is, another one, and back to the user's own.

use super::{Before, Picture, Settings, sources};
use crate::{places, win};
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{DESKTOP_WALLPAPER_POSITION, DWPOS_FILL, DesktopWallpaper, FOLDERID_RoamingAppData, IDesktopWallpaper};
use windows::core::{PCWSTR, PWSTR};

/// Windows reads the picture again when somebody signs in, so the file stays.
fn folder() -> PathBuf {
    places::data().join("wallpapers")
}

fn is_ours(file: &str) -> bool {
    Path::new(&file.to_lowercase()).starts_with(folder().to_string_lossy().to_lowercase())
}

fn windows() -> Result<IDesktopWallpaper, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).map_err(|e| e.message())
    }
}

fn read(text: windows::core::Result<PWSTR>) -> Option<String> {
    let text = text.ok()?;
    unsafe {
        let read = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as _));
        read
    }
}

fn wide(text: &str) -> Vec<u16> {
    win::wide(text)
}

fn screens(windows: &IDesktopWallpaper) -> Vec<(String, String)> {
    let count = unsafe { windows.GetMonitorDevicePathCount() }.unwrap_or(0);
    let one = |i| {
        let name = read(unsafe { windows.GetMonitorDevicePathAt(i) }).filter(|n| !n.is_empty())?;
        let picture = read(unsafe { windows.GetWallpaper(PCWSTR(wide(&name).as_ptr())) })?;
        Some((name, picture))
    };
    (0..count).filter_map(one).collect()
}

/// The file of the user's own wallpaper. When it is gone, or is the one that Windows writes over, a copy of what
/// Windows shows is made.
fn safe(picture: String) -> String {
    let shown = win::known_folder(&FOLDERID_RoamingAppData).unwrap_or_default().join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    if picture.is_empty() || Path::new(&picture).is_file() && !picture.eq_ignore_ascii_case(&shown.to_string_lossy()) {
        return picture;
    }
    let copy = places::data().join("own wallpaper.jpg");
    if std::fs::copy(shown, &copy).is_ok() { copy.to_string_lossy().into_owned() } else { picture }
}

/// Whether the user has chosen another wallpaper since the last one of ours.
pub fn is_changed_by_user() -> bool {
    let Ok(windows) = windows() else { return false };
    let screens = screens(&windows);
    !screens.is_empty() && !screens.iter().any(|s| is_ours(&s.1))
}

pub fn put(picture: &Picture) -> Result<(), String> {
    let bytes = sources::file(picture)?;
    // Another name each time, or else Windows believes that it is the same picture.
    let name = format!("{:016x}.jpg", xxhash_rust::xxh3::xxh3_64(&bytes));
    let file = folder().join(&name);
    places::write_safely(&file, &bytes).map_err(|e| e.to_string())?;
    if places::is_apart() {
        return Ok(());
    }
    let windows = windows()?;
    let screens = screens(&windows);
    if !screens.iter().any(|s| is_ours(&s.1)) {
        let position = unsafe { windows.GetPosition() }.unwrap_or(DWPOS_FILL).0;
        let screens = screens.into_iter().map(|(name, picture)| (name, safe(picture))).collect();
        Settings::change(|s| s.before = Some(Before { position, screens }));
    }
    unsafe {
        windows.SetPosition(DWPOS_FILL).map_err(|e| e.message())?;
        windows.SetWallpaper(PCWSTR::null(), PCWSTR(wide(&file.to_string_lossy()).as_ptr())).map_err(|e| e.message())?;
    }
    // Only what this program put there itself.
    for old in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let theirs = old.file_name().to_string_lossy().into_owned();
        if theirs != name && theirs.len() == name.len() && theirs.ends_with(".jpg") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    Ok(())
}

/// The wallpaper that the user had before the first one of ours.
pub fn own_back() -> Result<(), String> {
    let Some(before) = Settings::load().before else { return Ok(()) };
    super::turn(0, Settings::load().from);
    if !places::is_apart() {
        let windows = windows()?;
        unsafe {
            let _ = windows.SetPosition(DESKTOP_WALLPAPER_POSITION(before.position));
            for (name, picture) in &before.screens {
                if picture.is_empty() {
                    // It was only a colour.
                    let _ = windows.Enable(false);
                } else {
                    // A screen that is not there any more is no trouble.
                    let _ = windows.SetWallpaper(PCWSTR(wide(name).as_ptr()), PCWSTR(wide(picture).as_ptr()));
                }
            }
        }
    }
    Settings::change(|s| (s.before, s.now) = (None, None));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Puts one on the desktop for two seconds, and the own one back.
    /// `cargo test --profile quick the_own_one_comes_back -- --ignored --nocapture`.
    #[test]
    #[ignore = "changes the desktop"]
    fn the_own_one_comes_back() {
        let look = || unsafe {
            let w = windows().unwrap();
            (screens(&w), w.GetPosition().unwrap())
        };
        let before = look();
        assert!(!before.0.is_empty());
        // Nothing is touched when the own one could not be put back.
        let shown = win::known_folder(&FOLDERID_RoamingAppData).unwrap().join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        assert!(before.0.iter().all(|s| Path::new(&s.1).is_file() && !s.1.eq_ignore_ascii_case(&shown.to_string_lossy())), "the own one is only a copy of Windows");
        assert!(unsafe { windows().unwrap().GetStatus() }.unwrap().0 & 2 == 0, "a slide show runs");
        let folder = crate::scratch::Scratch::new("wall");
        let file = folder.join("wall.jpg");
        let picture = &sources::find(super::super::Source::Bing, &super::super::What::Theme(0), "").unwrap().pictures[0];
        std::fs::write(&file, sources::file(picture).unwrap()).unwrap();
        let w = windows().unwrap();
        unsafe {
            w.SetPosition(DWPOS_FILL).unwrap();
            w.SetWallpaper(PCWSTR::null(), PCWSTR(wide(&file.to_string_lossy()).as_ptr())).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        let ours = look();
        unsafe {
            w.SetPosition(before.1).unwrap();
            for (name, picture) in &before.0 {
                w.SetWallpaper(PCWSTR(wide(name).as_ptr()), PCWSTR(wide(picture).as_ptr())).unwrap();
            }
        }
        assert!(ours.0.iter().all(|s| s.1.eq_ignore_ascii_case(&file.to_string_lossy())), "it was there");
        assert!(look() == before, "the own one is back");
        println!("{} screens, position {}", before.0.len(), before.1.0);
    }
}
