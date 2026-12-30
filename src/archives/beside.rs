//! Small windows for archives are programs of their own. This is how several starts by Explorer
//! become one window, and how the Island reaches each of them.

use super::stream::lock;
use crate::tray;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, ReleaseMutex, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::PCWSTR;

// --- Files that come one by one ---

/// Explorer starts the program once for every chosen file. The first start gathers the files of all,
/// and the others get `None` and end. The files come when no more have arrived for a while.
pub fn crowd(place: &Path, word: &str, files: Vec<PathBuf>) -> Option<Receiver<Vec<PathBuf>>> {
    let (first, is_first) = channel();
    let (give, given) = channel();
    let place = place.join(word.trim_matches('-'));
    let name = tray::name(&format!("Archives crowd {word}"));
    // The turn belongs to the thread that got it.
    std::thread::spawn(move || {
        let Some(mine) = lay_down(&place, &files) else {
            let _ = first.send(true);
            let _ = give.send(files);
            return;
        };
        let Ok(turn) = (unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }) else {
            let _ = std::fs::remove_file(&mine);
            let _ = first.send(true);
            let _ = give.send(files);
            return;
        };
        loop {
            let got = unsafe { WaitForSingleObject(turn, 40) };
            let has_turn = got == WAIT_OBJECT_0 || got == WAIT_ABANDONED;
            // Another one took it along.
            let taken = !mine.exists();
            if has_turn && !taken {
                let _ = first.send(true);
                let _ = give.send(gather(&place));
            }
            if has_turn {
                let _ = unsafe { ReleaseMutex(turn) };
            }
            if has_turn || taken {
                break;
            }
        }
        let _ = unsafe { CloseHandle(turn) };
    });
    is_first.recv().is_ok().then_some(given)
}

/// Writes down the files of this start for the one that gathers.
fn lay_down(place: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let time = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos();
    std::fs::create_dir_all(place).ok()?;
    let file = place.join(format!("{time:024}-{}-{count}.json", std::process::id()));
    let half = file.with_extension("half");
    std::fs::write(&half, serde_json::to_vec(files).ok()?).ok()?;
    std::fs::rename(&half, &file).ok()?;
    Some(file)
}

fn gather(place: &Path) -> Vec<PathBuf> {
    const QUIET: Duration = Duration::from_millis(400);
    const MOST: Duration = Duration::from_secs(5);
    let lying = || -> Vec<PathBuf> {
        let mut all: Vec<_> = std::fs::read_dir(place).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        all.sort();
        all
    };
    let (start, mut last, mut count) = (Instant::now(), Instant::now(), 0);
    while last.elapsed() < QUIET && start.elapsed() < MOST {
        let now = lying().len();
        if now != count {
            (count, last) = (now, Instant::now());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut files = Vec::new();
    for note in lying() {
        // One from long ago is of a start that has crashed.
        let old = note.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(20)));
        let some: Vec<PathBuf> = std::fs::read(&note).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        if std::fs::remove_file(&note).is_ok() && !old {
            files.extend(some);
        }
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| seen.insert(f.clone()));
    files
}

// --- What the Island wants ---

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Pause,
    GoOn,
    Show,
}

const CALLS: [Call; 3] = [Call::Pause, Call::GoOn, Call::Show];

fn sign(window: u32, call: Call) -> Vec<u16> {
    tray::name(&format!("Archives {window} {call:?}"))
}

/// Hears for as long as the program runs.
pub fn listen(hear: impl Fn(Call) + Send + 'static) {
    static HEARS: OnceLock<Mutex<()>> = OnceLock::new();
    let _one = lock(HEARS.get_or_init(Mutex::default));
    let (ready, is_ready) = channel();
    std::thread::spawn(move || {
        let signs: Vec<HANDLE> = CALLS.iter().filter_map(|c| unsafe { CreateEventW(None, false, false, PCWSTR(sign(std::process::id(), *c).as_ptr())) }.ok()).collect();
        let _ = ready.send(());
        while signs.len() == CALLS.len() {
            let which = unsafe { WaitForMultipleObjects(&signs, false, INFINITE) }.0 as usize;
            match CALLS.get(which) {
                Some(call) => hear(*call),
                None => break,
            }
        }
    });
    let _ = is_ready.recv();
}

/// Tells it to the small window of this process.
pub fn call(window: u32, call: Call) -> bool {
    let Ok(event) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(sign(window, call).as_ptr())) }) else { return false };
    unsafe {
        if call == Call::Show {
            let _ = AllowSetForegroundWindow(window);
        }
        let done = SetEvent(event).is_ok();
        let _ = CloseHandle(event);
        done
    }
}

/// Whether that window is still there.
pub fn is_there(window: u32) -> bool {
    match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(sign(window, Call::Show).as_ptr())) } {
        Ok(event) => {
            let _ = unsafe { CloseHandle(event) };
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn many_starts_become_one() {
        let folder = Scratch::new("archive crowd");
        let place = folder.to_path_buf();
        let word = format!("--test-{}", std::process::id());
        let notes = place.join(word.trim_matches('-'));
        // What a crashed one left behind does not come along.
        let old = lay_down(&notes, &["C:\\old.zip".into()]).unwrap();
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
        // The turn stays here until all have come, one after the other. So it does not matter how busy the computer is.
        let name = tray::name(&format!("Archives crowd {word}"));
        let turn = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }.unwrap();
        let starts: Vec<_> = (0..8)
            .map(|n| {
                let (place, word) = (place.clone(), word.clone());
                let start = std::thread::spawn(move || crowd(&place, &word, vec![format!("C:\\{n}.zip").into()]).map(|g| g.recv().unwrap()));
                let begun = Instant::now();
                while std::fs::read_dir(&notes).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|e| e == "json")).count() < n + 2 {
                    assert!(begun.elapsed() < Duration::from_secs(10), "{n} has not come");
                    std::thread::sleep(Duration::from_millis(5));
                }
                start
            })
            .collect();
        unsafe {
            ReleaseMutex(turn).unwrap();
            CloseHandle(turn).unwrap();
        }
        let got: Vec<Vec<PathBuf>> = starts.into_iter().filter_map(|s| s.join().unwrap()).collect();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0], (0..8).map(|n| PathBuf::from(format!("C:\\{n}.zip"))).collect::<Vec<_>>());
        // What comes while one gathers goes along too. A busy computer may be too late with it now and then.
        let next = [PathBuf::from("C:\\next.zip"), PathBuf::from("C:\\late.zip")];
        assert!((0..5).any(|_| {
            let gathers = crowd(&place, &word, next[..1].to_vec()).unwrap();
            let late = lay_down(&notes, &next[1..]).unwrap();
            let got = gathers.recv().unwrap();
            let _ = std::fs::remove_file(late);
            got == next
        }));
    }

    #[test]
    fn a_window_hears_the_island() {
        let (tell, told) = channel();
        assert!(!is_there(1));
        listen(move |c| tell.send(c).unwrap());
        let me = std::process::id();
        assert!(is_there(me) && call(me, Call::Pause) && !call(1, Call::Pause));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Call::Pause));
        assert!(call(me, Call::Show));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Call::Show));
    }
}
