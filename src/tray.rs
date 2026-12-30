//! The program beside its window. The first one that runs has the downloads, the links and the
//! torrents, and an icon near the clock stands for it while its window is closed. The others are
//! guests: they do everything else by themselves, and hand those over.

use crate::i18n::tr;
use crate::win::wide;
use crate::{i18n, places};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, COPYDATASTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// What someone outside the pages asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    Nothing,
    Show,
    /// Files and links to play.
    Play(Vec<String>),
    /// An archive to look into.
    Archive(PathBuf),
    /// Pictures to look at.
    View(Vec<PathBuf>),
    /// A link or torrent file for the downloads.
    Download(Handed),
    /// The link of a room to watch together.
    Join(String),
    /// Downloads that the user chose in the small window of the browser, and their folder.
    Fetch(Vec<Handed>, PathBuf),
    ShowDownloads,
    ShowFile(PathBuf),
    /// A folder in a tab, or the folder of a file with that file chosen. Empty for a new tab.
    Folder(String, bool),
    /// A download is complete: its name, and where it is.
    Done(crate::downloads::ended::Said),
    NewWindow,
    /// What is new in the next version.
    Update,
    /// One of the apps, by the word that opens it.
    Open(String),
    PauseAll,
    GoOnAll,
    PauseArchives,
    GoOnArchives,
    Quit,
    /// Something was copied, in any program.
    Copied,
    /// A media key was pressed.
    Media(crate::media::keys::Press),
}

/// A download as a browser or a click hands it over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub referer: String,
    #[serde(default)]
    pub cookies: String,
    #[serde(default)]
    pub agent: String,
    /// What the browser sees of a post on Instagram, where the user is signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<serde_json::Value>,
    /// Its group in the list, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}

/// The message of the icon near the clock.
const ICON: u32 = WM_APP + 71;
/// Marks a hand-over from a second start.
const HANDED: usize = 0x5442_5831;
/// The answer of a first window that is at work: whoever asks opens a window of its own.
const BUSY: usize = 0x5442_5832;
const MOST: usize = crate::browser::MOST as usize;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WAKE: OnceLock<egui::Context> = OnceLock::new();
static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());
static QUITTING: AtomicBool = AtomicBool::new(false);
/// This is not the first window.
static GUEST: AtomicBool = AtomicBool::new(false);
/// What makes this the first one, for as long as it runs.
static ONE: AtomicIsize = AtomicIsize::new(0);
/// A film, and music, are open here.
static OPEN: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
/// The window is to stay closed at the start.
static BEHIND: AtomicBool = AtomicBool::new(false);
static SHOWN: Mutex<Shown> = Mutex::new(Shown { there: false, tip: String::new(), click: None, paused: false });

/// The icon near the clock.
struct Shown {
    there: bool,
    tip: String,
    /// What a click on the last notice asks for.
    click: Option<Ask>,
    paused: bool,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The window, for those who tell Windows about it.
pub fn handle() -> Option<isize> {
    window().map(|w| w.0 as isize)
}

fn window() -> Option<HWND> {
    let window = WINDOW.load(Relaxed);
    (window != 0).then_some(HWND(window as _))
}

/// Asks for something, from any thread.
pub fn ask(what: Ask) {
    lock(&ASKED).push(what);
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

pub fn asked() -> Vec<Ask> {
    std::mem::take(&mut lock(&ASKED))
}

/// For a window that has no place near the clock.
pub fn wakes(ctx: &egui::Context) {
    let _ = WAKE.set(ctx.clone());
}

pub fn wake() {
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

// --- One program ---

/// Another program of the same user with the same files has another name.
pub fn name(what: &str) -> Vec<u16> {
    let place = places::data().to_string_lossy().to_lowercase();
    wide(&format!("WindowsToolbox.{what}.{:016x}", xxhash_rust::xxh3::xxh3_64(place.as_bytes())))
}

/// Held while something is done that only one program may do at a time.
pub struct Turn(HANDLE);

impl Drop for Turn {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Waits for a turn, but not for long. Better out of turn than never.
pub fn turn(what: &str) -> Option<Turn> {
    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name(what).as_ptr())) }.ok()?;
    let got = unsafe { WaitForSingleObject(mutex, 2000) };
    if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED {
        return Some(Turn(mutex));
    }
    let _ = unsafe { CloseHandle(mutex) };
    None
}

/// Whether another window has the downloads.
pub fn is_guest() -> bool {
    GUEST.load(Relaxed)
}

/// Whether this became the first window, or is it already.
fn become_first(patience: u32) -> bool {
    if ONE.load(Relaxed) != 0 {
        return true;
    }
    let Ok(mutex) = (unsafe { CreateMutexW(None, false, PCWSTR(name("One").as_ptr())) }) else { return false };
    let got = unsafe { WaitForSingleObject(mutex, patience) };
    if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED {
        // Windows lets go of it when the program ends.
        ONE.store(mutex.0 as isize, Relaxed);
        return true;
    }
    let _ = unsafe { CloseHandle(mutex) };
    false
}

/// How this start goes on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    /// There is no other: with the downloads.
    First,
    /// Beside the other.
    Guest,
    /// The other took what this one was given.
    HandedOver,
}

/// Decides that. After a restart as administrator the old one is `leaving`, and is waited for. With
/// `beside`, a new window is wanted in any case.
pub fn begin(what: &Ask, leaving: bool, beside: bool) -> Start {
    let since = Instant::now();
    let guest = || {
        GUEST.store(true, Relaxed);
        Start::Guest
    };
    // The other may still be opening its window, or be about to end.
    while since.elapsed() < Duration::from_secs(12) {
        if become_first(100) {
            return Start::First;
        }
        if beside {
            return guest();
        }
        if !leaving {
            match tell(what) {
                Some(true) => return Start::HandedOver,
                Some(false) => return guest(),
                None => {}
            }
        }
    }
    // It hangs. This one works, without its downloads.
    guest()
}

/// Whether this window may do what only the first one does. When that one has ended, this takes its
/// place. Otherwise the first gets `what`. Only the thread of the window asks.
pub fn may(what: &Ask) -> bool {
    if !is_guest() {
        return true;
    }
    if become_first(0) {
        GUEST.store(false, Relaxed);
        stand_out();
        return true;
    }
    hand_over(what);
    false
}

/// What is open in the players, which decides where the next file opens.
pub fn set_open(film: bool, music: bool) {
    OPEN[0].store(film, Relaxed);
    OPEN[1].store(music, Relaxed);
}

/// What a second start, the browser or the Island may ask for.
fn comes_from_outside(what: &Ask) -> bool {
    match what {
        // Only links, and a folder that is written out in full.
        Ask::Fetch(all, folder) => folder.is_absolute() && all.iter().all(|h| crate::media::links::is_link(&h.link)),
        Ask::Archive(file) => file.is_absolute(),
        Ask::View(files) => files.iter().all(|f| f.is_absolute()),
        Ask::Folder(path, _) => path.is_empty() || std::path::Path::new(path).is_absolute(),
        Ask::Nothing | Ask::Show | Ask::Play(_) | Ask::Download(_) | Ask::Join(_) | Ask::ShowDownloads | Ask::Open(_) | Ask::PauseAll | Ask::GoOnAll | Ask::PauseArchives | Ask::GoOnArchives => true,
        _ => false,
    }
}

/// Whether the first window takes this, or leaves it to a new one.
fn takes(what: &Ask, hidden: bool, film: bool, music: bool) -> bool {
    use crate::media::{library, links};
    match what {
        Ask::Show => hidden,
        // A film goes on, and a window of its own shows the archive.
        Ask::Archive(_) | Ask::View(_) | Ask::Folder(..) => hidden || !film,
        Ask::Play(paths) if !paths.iter().any(|p| links::is_link(p) || links::is_torrent_file(p)) => {
            // The next song goes where the music is.
            hidden || !film && (!music || paths.iter().all(|p| library::is_audio(p)))
        }
        _ => true,
    }
}

/// Gives something to the first window. False when there is none, or it does not take it.
pub fn hand_over(what: &Ask) -> bool {
    tell(what) == Some(true)
}

/// `None` when there is no window that answers.
fn tell(what: &Ask) -> Option<bool> {
    let other = find()?;
    let text = serde_json::to_vec(what).ok()?;
    let data = COPYDATASTRUCT { dwData: HANDED, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
    let mut answer = 0;
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        // Only who was started by the user may bring a window forward.
        let _ = AllowSetForegroundWindow(process);
        let sent = SendMessageTimeoutW(other, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut answer));
        (sent.0 != 0 && (answer == HANDED || answer == BUSY)).then_some(answer == HANDED)
    }
}

/// Opens one more window.
pub fn new_window(folder: Option<&str>) -> Result<(), String> {
    let mut command = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    if places::is_apart() {
        command.arg("--apart").arg(places::data());
    }
    command.arg("--new").args(folder.map(|f| ["--folder", f]).into_iter().flatten()).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The window of the program that runs, also when it is closed.
fn find() -> Option<HWND> {
    find_marked("Window")
}

/// The window that carries this mark, of a program of the same user with the same files.
pub fn find_marked(mark: &str) -> Option<HWND> {
    struct Search(Vec<u16>, Option<HWND>);
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        if !unsafe { GetPropW(window, PCWSTR(search.0.as_ptr())) }.is_invalid() {
            search.1 = Some(window);
        }
        search.1.is_none().into()
    }
    let mut search = Search(name(mark), None);
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.1
}

/// Tells every window that the program is to end, also one that is closed. For an update.
pub fn quit_message() -> u32 {
    static MESSAGE: AtomicU32 = AtomicU32::new(0);
    if MESSAGE.load(Relaxed) == 0 {
        MESSAGE.store(unsafe { RegisterWindowMessageW(w!("WindowsToolbox.Quit")) }, Relaxed);
    }
    MESSAGE.load(Relaxed)
}

/// Explorer started anew, and has forgotten the icon.
fn taskbar_message() -> u32 {
    static MESSAGE: AtomicU32 = AtomicU32::new(0);
    if MESSAGE.load(Relaxed) == 0 {
        MESSAGE.store(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }, Relaxed);
    }
    MESSAGE.load(Relaxed)
}

/// Makes this window the one that others find, and that hears what is copied.
fn stand_out() {
    let Some(window) = window() else { return };
    unsafe {
        let _ = SetPropW(window, PCWSTR(name("Window").as_ptr()), Some(HANDLE(1 as _)));
        let _ = AddClipboardFormatListener(window);
    }
}

/// Takes over what Windows tells the window.
pub fn take_over(hwnd: isize, ctx: &egui::Context, behind: bool) {
    BEHIND.store(behind, Relaxed);
    WINDOW.store(hwnd, Relaxed);
    let _ = WAKE.set(ctx.clone());
    let window = HWND(hwnd as _);
    unsafe {
        // A program run as administrator would not hear one that is not.
        for message in [WM_COPYDATA, quit_message(), taskbar_message()] {
            let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
        }
    }
    if !is_guest() {
        stand_out();
    }
}

// --- The window ---

/// Whether the program is to end when its window closes.
pub fn is_quitting() -> bool {
    QUITTING.load(Relaxed)
}

pub fn quit() {
    QUITTING.store(true, Relaxed);
}

/// Whether the window is closed while the program goes on.
pub fn is_hidden() -> bool {
    window().is_some_and(|w| !unsafe { IsWindowVisible(w) }.as_bool())
}

pub fn is_in_front() -> bool {
    window().is_some_and(|w| w == unsafe { GetForegroundWindow() } && !is_hidden())
}

pub fn hide() {
    if let Some(window) = window() {
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    }
}

pub fn show() {
    BEHIND.store(false, Relaxed);
    let Some(window) = window() else { return };
    unsafe {
        let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(window);
    }
    // Windows may refuse when another program is in front, as after a click in a browser. The
    // window library knows a way.
    if !is_in_front()
        && let Some(ctx) = WAKE.get()
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
    wake();
}

/// What the window is told first. `None` leaves it to the others.
pub fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        ICON => {
            match l.0 as u32 & 0xFFFF {
                WM_LBUTTONUP | NIN_SELECT => ask(Ask::Show),
                WM_CONTEXTMENU => menu(window),
                NIN_BALLOONUSERCLICK => ask(lock(&SHOWN).click.clone().unwrap_or(Ask::Show)),
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_COPYDATA => {
            let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
            if data.dwData != HANDED || data.cbData as usize > MOST || data.lpData.is_null() {
                return None;
            }
            let text = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
            let what = serde_json::from_slice(text).ok()?;
            // Any program could send this, so it is only taken for what a second start asks.
            if !comes_from_outside(&what) {
                return None;
            }
            let hidden = is_hidden() || BEHIND.load(Relaxed);
            if !takes(&what, hidden, OPEN[0].load(Relaxed), OPEN[1].load(Relaxed)) {
                return Some(LRESULT(BUSY as isize));
            }
            ask(what);
            Some(LRESULT(HANDED as isize))
        }
        WM_CLIPBOARDUPDATE => {
            ask(Ask::Copied);
            None
        }
        // The window library shows the window after its first picture. It stays closed when the
        // program was started with Windows.
        WM_WINDOWPOSCHANGING if BEHIND.load(Relaxed) => {
            let place = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
            place.flags &= !SWP_SHOWWINDOW;
            None
        }
        WM_STYLECHANGING if BEHIND.load(Relaxed) && w.0 as i32 == GWL_STYLE.0 => {
            let style = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
            style.styleNew &= !WS_VISIBLE.0;
            None
        }
        WM_ENDSESSION if w.0 != 0 => {
            crate::downloads::manager().note_all();
            None
        }
        _ if message == quit_message() => {
            quit();
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            Some(LRESULT(0))
        }
        _ if message == taskbar_message() => {
            let mut shown = lock(&SHOWN);
            if std::mem::take(&mut shown.there) {
                let tip = std::mem::take(&mut shown.tip);
                let paused = shown.paused;
                drop(shown);
                set_icon(true, &tip, paused);
            }
            None
        }
        _ => None,
    }
}

// --- The icon ---

fn data() -> Option<NOTIFYICONDATAW> {
    let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window()?, uID: 1, ..Default::default() };
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    Some(data)
}

/// Copies a text into a field of fixed length.
fn fill(to: &mut [u16], text: &str) {
    let most = to.len() - 1;
    for (to, from) in to[..most].iter_mut().zip(text.encode_utf16().chain(std::iter::repeat(0))) {
        *to = from;
    }
}

/// The program's own icon, at the size of those near the clock.
fn icon() -> HICON {
    static ICON: AtomicIsize = AtomicIsize::new(0);
    if ICON.load(Relaxed) == 0 {
        let loaded = unsafe {
            let own = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).ok();
            let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            LoadImageW(own, PCWSTR(1 as _), IMAGE_ICON, w, h, LR_DEFAULTCOLOR)
        };
        if let Ok(icon) = loaded {
            ICON.store(icon.0 as isize, Relaxed);
        }
    }
    HICON(ICON.load(Relaxed) as _)
}

/// Shows or takes away the icon near the clock. Only the thread of the window calls this.
pub fn set_icon(on: bool, tip: &str, paused: bool) {
    let mut shown = lock(&SHOWN);
    shown.paused = paused;
    if shown.there == on && (!on || shown.tip == tip) {
        return;
    }
    let Some(mut data) = data() else { return };
    unsafe {
        if !on {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            (shown.there, shown.tip) = (false, String::new());
            return;
        }
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = ICON;
        data.hIcon = icon();
        fill(&mut data.szTip, tip);
        if shown.there {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        } else {
            shown.there = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }
    shown.tip = tip.to_owned();
}

/// A notice of Windows, from the icon near the clock. `click` is asked for when it is clicked.
pub fn notify(title: &str, text: &str, click: Ask) {
    let mut shown = lock(&SHOWN);
    let Some(mut data) = data().filter(|_| shown.there) else { return };
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME;
    fill(&mut data.szInfoTitle, title);
    fill(&mut data.szInfo, text);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    shown.click = Some(click);
}

fn menu(window: HWND) {
    let paused = lock(&SHOWN).paused;
    let items = [
        (1, "Open Power Explorer", Ask::Show),
        (5, "New window", Ask::NewWindow),
        (2, "Show downloads", Ask::ShowDownloads),
        (3, if paused { "Resume all" } else { "Pause all" }, if paused { Ask::GoOnAll } else { Ask::PauseAll }),
        (4, "Quit", Ask::Quit),
    ];
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, text, _) in &items {
            let text = wide(&tr(text));
            if *id == 4 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(menu, MF_STRING, *id, PCWSTR(text.as_ptr()));
        }
        let _ = SetMenuDefaultItem(menu, 1, 0);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Otherwise it would not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let way = if i18n::rtl() { TPM_LAYOUTRTL | TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let chosen = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | way).0, at.x, at.y, window, None);
        let _ = DestroyMenu(menu);
        if let Some((_, _, what)) = items.into_iter().find(|i| i.0 == chosen.0 as usize) {
            ask(what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::from_wide;

    #[test]
    fn others_may_ask_only_for_some_things() {
        let link = |l: &str| Handed { link: l.into(), ..Default::default() };
        assert!(comes_from_outside(&Ask::Join("watchtogether://join/1/x".into())));
        assert!(comes_from_outside(&Ask::Fetch(vec![link("https://a.example/f.mp4")], r"C:\Films".into())));
        assert!(!comes_from_outside(&Ask::Fetch(vec![link(r"C:\x.torrent")], r"C:\Films".into())));
        assert!(!comes_from_outside(&Ask::Fetch(vec![link("https://a.example/f.mp4")], "Films".into())));
        assert!(!comes_from_outside(&Ask::Quit) && !comes_from_outside(&Ask::ShowFile("x".into())));
    }

    #[test]
    fn a_hand_over_survives_the_way() {
        let what = Ask::Download(Handed { link: "magnet:?xt=urn:btih:00".into(), cookies: "a=b".into(), ..Default::default() });
        assert_eq!(serde_json::from_slice::<Ask>(&serde_json::to_vec(&what).unwrap()).unwrap(), what);
        // What an older version sends has fewer fields.
        assert_eq!(serde_json::from_str::<Ask>(r#"{"Download":{"link":"x"}}"#).unwrap(), Ask::Download(Handed { link: "x".into(), ..Default::default() }));
        assert!(serde_json::from_str::<Ask>("{\"Other\":1}").is_err());
    }

    #[test]
    fn long_texts_are_cut() {
        let mut field = [7u16; 8];
        fill(&mut field[..], "0123456789");
        assert_eq!(from_wide(&field[..7]), "0123456");
        fill(&mut field[..], "ab");
        assert_eq!(from_wide(&field), "ab");
    }

    /// What a second start is given: the first window takes it, or it opens in a window of its own.
    #[test]
    fn more_windows_open_where_they_are_wanted() {
        let play = |p: &str| Ask::Play(vec![p.to_owned()]);
        let (film, song) = (play("D:\\a.mkv"), play("D:\\a.mp3"));
        // Hidden, film, music.
        assert!(!takes(&Ask::Show, false, false, false) && takes(&Ask::Show, true, false, false));
        assert!(takes(&film, false, false, false) && takes(&film, true, true, true));
        assert!(!takes(&film, false, true, false) && !takes(&film, false, false, true));
        assert!(takes(&song, false, false, true) && !takes(&song, false, true, false));
        // Links and downloads belong to the first in any case.
        assert!(takes(&play("magnet:?xt=urn:btih:abababababababababababababababababababab"), false, true, true));
        assert!(takes(&play("https://a.example/film.mp4"), false, true, true));
        assert!(takes(&Ask::ShowDownloads, false, true, true) && takes(&Ask::Nothing, false, false, false));
        assert!(takes(&Ask::Download(Handed::default()), false, true, true));
    }
}
