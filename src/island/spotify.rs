//! Spotify, when it does not tell Windows what it plays, as with its media keys switched off. The title of its window
//! names the song while it plays, and it hears the same message that a keyboard with media keys causes.

use super::media::Press;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindow, PostMessageW, WM_APPCOMMAND};
use windows::core::BOOL;

#[derive(Default)]
pub struct Spotify {
    window: Option<HWND>,
    searched: Option<Instant>,
    /// Artist and title. While it is silent, the last ones.
    pub song: Option<(String, String)>,
    pub playing: bool,
}

/// "Artist - Song" while it plays, and its own name otherwise.
fn song_in(title: &str) -> Option<(String, String)> {
    let (artist, song) = title.split_once(" - ")?;
    (!artist.trim().is_empty() && !song.trim().is_empty()).then(|| (artist.trim().to_owned(), song.trim().to_owned()))
}

fn text_of(window: HWND) -> String {
    let mut text = [0; 512];
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

fn is_spotify(window: HWND) -> bool {
    let mut name = [0; 64];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    if !String::from_utf16_lossy(&name[..length]).starts_with("Chrome_WidgetWin") || text_of(window).is_empty() {
        return false;
    }
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    crate::win::program_of(id).is_some_and(|p| Path::new(&p).file_name().is_some_and(|n| n.eq_ignore_ascii_case("Spotify.exe")))
}

fn search() -> Option<HWND> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        if is_spotify(window) {
            unsafe { *(found.0 as *mut Option<HWND>) = Some(window) };
            return false.into();
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    // It says that it failed when it was ended early.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found
}

impl Spotify {
    /// Looks at the title. Returns whether something is new.
    pub fn look(&mut self) -> bool {
        if self.window.is_some_and(|w| !unsafe { IsWindow(Some(w)) }.as_bool()) {
            self.window = None;
        }
        if self.window.is_none() && self.searched.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            (self.window, self.searched) = (search(), Some(Instant::now()));
        }
        self.hear(self.window.map(text_of).as_deref())
    }

    fn hear(&mut self, title: Option<&str>) -> bool {
        let song = title.and_then(song_in);
        let playing = song.is_some();
        let song = song.or_else(|| self.song.clone().filter(|_| title.is_some()));
        let news = playing != self.playing || song != self.song;
        (self.playing, self.song) = (playing, song);
        news
    }

    pub fn press(&self, what: Press) {
        // The numbers of `APPCOMMAND_MEDIA_…`.
        let command = match what {
            Press::Next => 11,
            Press::Back => 12,
            Press::Play => 14,
            Press::To(_) | Press::Other => return,
        };
        if let Some(window) = self.window {
            let _ = unsafe { PostMessageW(Some(window), WM_APPCOMMAND, WPARAM(window.0 as usize), LPARAM(command << 16)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_title_names_the_song() {
        let mut s = Spotify::default();
        assert!(!s.hear(None) && !s.hear(Some("Spotify Premium")) && s.song.is_none());
        assert!(s.hear(Some("Sara - Rain - Live")) && s.playing);
        assert_eq!(s.song, Some(("Sara".into(), "Rain - Live".into())));
        assert!(!s.hear(Some("Sara - Rain - Live")));
        assert!(s.hear(Some("Spotify Premium")) && !s.playing && s.song.is_some(), "paused, and still there to go on");
        assert!(!s.hear(Some("Spotify")));
        assert!(s.hear(None) && s.song.is_none(), "it was closed");
    }
}
