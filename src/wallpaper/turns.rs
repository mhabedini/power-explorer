//! `--wallpaper`: sleeps in the background, and gets another picture when it is time for one.

use super::{Picture, Settings, Source, What, clock, desktop, put, sources, tell_windows};
use crate::tray;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const MARK: &str = "Wallpaper";
/// How often it looks at the clock.
const LOOK: Duration = Duration::from_secs(60);
/// So long it waits after it got none.
const AGAIN: Duration = Duration::from_secs(600);

static ENDS: AtomicBool = AtomicBool::new(false);

fn message() -> u32 {
    static MESSAGE: AtomicU32 = AtomicU32::new(0);
    if MESSAGE.load(Relaxed) == 0 {
        MESSAGE.store(unsafe { RegisterWindowMessageW(w!("WindowsToolbox.Wallpaper")) }, Relaxed);
    }
    MESSAGE.load(Relaxed)
}

pub fn runs() -> bool {
    tray::find_marked(MARK).is_some()
}

/// Lets it know that the settings are others.
pub fn hear() {
    if let Some(window) = tray::find_marked(MARK) {
        let _ = unsafe { PostMessageW(Some(window), message(), WPARAM(0), LPARAM(0)) };
    }
}

unsafe extern "system" fn answer(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        _ if m == tray::quit_message() => ENDS.store(true, Relaxed),
        WM_ENDSESSION if w.0 != 0 => ENDS.store(true, Relaxed),
        _ => return unsafe { DefWindowProcW(window, m, w, l) },
    }
    LRESULT(0)
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let one = unsafe { CreateMutexW(None, false, PCWSTR(tray::name("Wallpaper runs").as_ptr())) };
    if one.is_err() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    // It hears what the main window and Windows say. It is never seen.
    let ear = unsafe {
        let own: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: own, lpszClassName: w!("WindowsToolboxWallpaper"), ..Default::default() };
        RegisterClassW(&class);
        let ear = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!("Power Explorer Wallpaper"), WS_POPUP, 0, 0, 0, 0, None, None, Some(own), None)?;
        let _ = SetPropW(ear, PCWSTR(tray::name(MARK).as_ptr()), Some(HANDLE(1 as _)));
        for m in [message(), tray::quit_message()] {
            let _ = ChangeWindowMessageFilterEx(ear, m, MSGFLT_ALLOW, None);
        }
        ear
    };
    crate::files::lower_priority();
    let mut coming: Option<Receiver<bool>> = None;
    let mut wait = None::<Instant>;
    let mut m = MSG::default();
    while !ENDS.load(Relaxed) {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        if let Some(good) = coming.as_ref().and_then(|c| c.try_recv().ok()) {
            coming = None;
            wait = (!good).then(|| Instant::now() + AGAIN);
        }
        let settings = Settings::load();
        if settings.every == 0 {
            break;
        }
        if coming.is_none() && settings.is_due(clock()) && wait.is_none_or(|t| Instant::now() >= t) {
            if settings.now.is_some() && desktop::is_changed_by_user() {
                // Somebody chose another wallpaper in Windows. That is what stays.
                Settings::change(|s| (s.every, s.now, s.before) = (0, None, None));
                tell_windows(false);
                break;
            }
            let (tell, answer) = channel();
            std::thread::spawn(move || tell.send(next(&settings).and_then(|p| put(&p)).is_ok()));
            coming = Some(answer);
        }
        let most = if coming.is_some() { Duration::from_secs(1) } else { LOOK };
        unsafe { MsgWaitForMultipleObjectsEx(None, most.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
    let _ = unsafe { DestroyWindow(ear) };
    Ok(())
}

/// A picture of the chosen source that did not come lately.
pub fn next(settings: &Settings) -> Result<Picture, String> {
    let source = settings.from;
    let [a, b, c] = crate::together::random_bytes::<3>().map(usize::from);
    let theme = What::Theme(a % source.themes().len().max(1));
    let start = match source {
        Source::Bing => String::new(),
        Source::Commons => format!("letter {}", (b'A' + (b % 26) as u8) as char),
        Source::Nasa => (1 + b % 5).to_string(),
        Source::Museum => (100 * (b % 2)).to_string(),
    };
    let mut found = sources::find(source, &theme, &start)?.pictures;
    if found.is_empty() {
        found = sources::find(source, &theme, "")?.pictures;
    }
    let picture = choose(settings, found, c).ok_or("This source has no picture now.")?;
    Settings::change(|s| {
        s.seen.push(picture.id.clone());
        let old = s.seen.len().saturating_sub(100);
        s.seen.drain(..old);
    });
    Ok(picture)
}

fn choose(settings: &Settings, mut found: Vec<Picture>, chance: usize) -> Option<Picture> {
    let now = settings.now.as_ref().map(|p| &p.id);
    found.retain(|p| Some(&p.id) != now);
    if found.iter().any(|p| !settings.seen.contains(&p.id)) {
        found.retain(|p| !settings.seen.contains(&p.id));
    }
    // The newest of Bing is the picture of today.
    let at = if settings.from == Source::Bing { 0 } else { chance % found.len().max(1) };
    (at < found.len()).then(|| found.swap_remove(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_not_repeat_itself() {
        let p = |id: &str| Picture { id: id.into(), ..Default::default() };
        let all = || vec![p("today"), p("yesterday"), p("before")];
        let mut s = Settings::default();
        assert_eq!(choose(&s, all(), 7).unwrap().id, "today");
        (s.now, s.seen) = (Some(p("today")), vec!["today".into()]);
        assert_eq!(choose(&s, all(), 7).unwrap().id, "yesterday");
        s.seen = ["today", "yesterday", "before"].map(String::from).to_vec();
        assert_eq!(choose(&s, all(), 7).unwrap().id, "yesterday", "all were seen, but not the same again");
        s.from = Source::Nasa;
        s.seen.clear();
        assert_eq!(choose(&s, all(), 1).unwrap().id, "before");
        assert!(choose(&s, vec![p("today")], 1).is_none() && choose(&s, Vec::new(), 1).is_none());
    }
}
