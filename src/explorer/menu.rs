//! The right-click menu of Windows, with the entries of all programs. It is read into lines of our own, and
//! what is chosen runs in Windows. It can also be shown as Windows draws it.

use super::place::Place;
use super::{What, hand, items, lock};
use crate::media::tags;
use crate::{tray, win};
use eframe::egui::ColorImage;
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, PCWSTR, PSTR, PWSTR, Result};

/// Whose menu it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    Things(Vec<What>),
    /// The empty room of a folder.
    Ground(Place),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// Empty for a line between two parts.
    pub text: String,
    pub id: u32,
    /// The word for it that is the same in every language, when it has one.
    pub verb: String,
    pub picture: Option<ColorImage>,
    pub off: bool,
    pub ticked: bool,
    pub below: Vec<Line>,
}

const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;

/// The menu that was read last. It lives on the thread for the shell.
struct Held {
    token: u64,
    menu: IContextMenu,
    popup: HMENU,
    folder: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.popup) };
    }
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    /// The one that Windows shows now, which draws parts of itself.
    static SHOWN: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

static NEXT: AtomicU64 = AtomicU64::new(1);

fn window() -> HWND {
    HWND(tray::handle().unwrap_or(0) as _)
}

fn made(of: &Of) -> Result<IContextMenu> {
    unsafe {
        match of {
            Of::Things(all) => items(all)?.BindToHandler(None, &BHID_SFUIObject),
            Of::Ground(place) => {
                let path = match place {
                    Place::Home => super::place::PC,
                    Place::Folder(path) | Place::Shell(path, _) => path,
                };
                let folder: IShellFolder = What::file(path).item()?.BindToHandler(None, &BHID_SFObject)?;
                folder.CreateViewObject(window())
            }
        }
    }
}

fn folder_of(of: &Of) -> String {
    match of {
        Of::Things(all) => all.first().and_then(|w| super::folder_of(&w.path)).unwrap_or_default(),
        Of::Ground(place) => place.folder().unwrap_or_default().to_owned(),
    }
}

fn filled(of: &Of, more: bool) -> Result<(IContextMenu, HMENU)> {
    let menu = made(of)?;
    unsafe {
        let popup = CreatePopupMenu()?;
        let flags = CMF_NORMAL | CMF_CANRENAME | if more { CMF_EXTENDEDVERBS } else { 0 } | if matches!(of, Of::Things(_)) { CMF_EXPLORE | CMF_ITEMMENU } else { 0 };
        let done = menu.QueryContextMenu(popup, 0, FIRST, LAST, flags).ok();
        if let Err(e) = done {
            let _ = DestroyMenu(popup);
            return Err(e);
        }
        Ok((menu, popup))
    }
}

/// Some fill a menu below theirs only when it is about to open.
fn tell(menu: &IContextMenu, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    unsafe {
        if let Ok(third) = menu.cast::<IContextMenu3>() {
            let mut answer = LRESULT(0);
            third.HandleMenuMsg2(message, w, l, Some(&mut answer)).ok()?;
            return Some(answer);
        }
        menu.cast::<IContextMenu2>().ok()?.HandleMenuMsg(message, w, l).ok()?;
        Some(LRESULT(0))
    }
}

/// "&Open\tCtrl+O" is shown as "Open".
fn plain(text: &str) -> String {
    let text = text.split('\t').next().unwrap_or_default().replace("&&", "\0").replace('&', "").replace('\0', "&");
    text.trim().to_owned()
}

fn read(menu: &IContextMenu, popup: HMENU, depth: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    unsafe {
        for at in 0..GetMenuItemCount(Some(popup)).max(0) as u32 {
            let mut text = [0u16; 512];
            let mut about = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_SUBMENU | MIIM_BITMAP | MIIM_STRING,
                dwTypeData: PWSTR(text.as_mut_ptr()),
                cch: text.len() as u32 - 1,
                ..Default::default()
            };
            if GetMenuItemInfoW(popup, at, true, &mut about).is_err() {
                continue;
            }
            if about.fType.contains(MFT_SEPARATOR) {
                if lines.last().is_some_and(|l| !l.text.is_empty()) {
                    lines.push(Line::default());
                }
                continue;
            }
            let text = plain(&win::from_wide(&text));
            // It would draw itself, and tells no words. The menu of Windows shows it.
            if text.is_empty() {
                continue;
            }
            let known = (FIRST..=LAST).contains(&about.wID) && about.hSubMenu.is_invalid();
            let verb = if known && depth < 2 { verb_of(menu, about.wID - FIRST) } else { String::new() };
            let below = if about.hSubMenu.is_invalid() || depth > 2 {
                Vec::new()
            } else {
                tell(menu, WM_INITMENUPOPUP, WPARAM(about.hSubMenu.0 as usize), LPARAM(at as isize));
                read(menu, about.hSubMenu, depth + 1)
            };
            if !about.hSubMenu.is_invalid() && below.is_empty() {
                continue;
            }
            // Numbers near nothing stand for signs of Windows, such as a cross. Real ones can be below it, too.
            let picture = (!(-1..=16).contains(&(about.hbmpItem.0 as isize))).then(|| tags::pixels(HBITMAP(about.hbmpItem.0))).flatten();
            lines.push(Line { text, id: about.wID, verb, picture, off: about.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0, ticked: about.fState.contains(MFS_CHECKED), below });
        }
    }
    while lines.last().is_some_and(|l| l.text.is_empty()) {
        lines.pop();
    }
    lines
}

fn verb_of(menu: &IContextMenu, id: u32) -> String {
    let mut text = [0u16; 128];
    let got = unsafe { menu.GetCommandString(id as usize, GCS_VERBW, None, PSTR(text.as_mut_ptr().cast()), text.len() as u32 - 1) };
    if got.is_ok() { win::from_wide(&text).to_lowercase() } else { String::new() }
}

/// A point of the window on the screen, where Windows wants it.
pub fn on_screen(at: eframe::egui::Pos2, scale: f32) -> POINT {
    let mut point = POINT { x: (at.x * scale) as i32, y: (at.y * scale) as i32 };
    let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(window(), &mut point) };
    point
}

/// Reads the menu, away from the window. The number belongs to [`run`].
pub fn ask(ctx: &eframe::egui::Context, of: Of, more: bool) -> (u64, Receiver<Vec<Line>>) {
    let token = NEXT.fetch_add(1, Relaxed);
    let (tell, lines) = channel();
    let wake = ctx.clone();
    hand::run(move || {
        // Of several clicks only the last counts.
        if NEXT.load(Relaxed) > token + 1 {
            return;
        }
        HELD.with_borrow_mut(|held| {
            *held = None;
            if let Ok((menu, popup)) = filled(&of, more) {
                let _ = tell.send(read(&menu, popup, 0));
                *held = Some(Held { token, menu, popup, folder: folder_of(&of) });
            }
        });
        wake.request_repaint();
    });
    (token, lines)
}

fn invoke(menu: &IContextMenu, id: Option<u32>, verb: &str, folder: &str, at: POINT) -> Result<()> {
    let (words, wide, folder) = (format!("{verb}\0"), win::wide(verb), win::wide(folder));
    let mut about = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        // CMIC_MASK_UNICODE is the same.
        fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE,
        hwnd: window(),
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: at,
        ..Default::default()
    };
    match id {
        Some(id) => {
            about.lpVerb = PCSTR(id as usize as *const u8);
            about.lpVerbW = PCWSTR(id as usize as *const u16);
        }
        None => {
            about.lpVerb = PCSTR(words.as_ptr());
            about.lpVerbW = PCWSTR(wide.as_ptr());
        }
    }
    if folder.len() > 1 {
        about.lpDirectoryW = PCWSTR(folder.as_ptr());
    }
    unsafe { menu.InvokeCommand((&raw const about).cast()) }
}

/// Runs a line of the menu that was read last.
pub fn run(token: u64, id: u32, at: POINT) {
    hand::run(move || {
        let held = HELD.take().filter(|h| h.token == token);
        if let Some(held) = held {
            let _ = invoke(&held.menu, Some(id - FIRST), "", &held.folder, at);
            // The dialog of a program may need it for as long as it is open.
            HELD.with_borrow_mut(|h| drop(h.replace(held)));
        }
    });
}

/// Does something by its word, such as "properties".
pub fn verb(of: Of, word: &'static str) {
    hand::run(move || {
        if let Ok((menu, popup)) = filled(&of, false) {
            let mut at = POINT::default();
            let _ = unsafe { GetCursorPos(&mut at) };
            let _ = invoke(&menu, None, word, &folder_of(&of), at);
            let _ = unsafe { DestroyMenu(popup) };
        }
    });
}

// --- As Windows shows it ---

/// Words that a tab does itself, as Windows would need its own list for them.
pub const OURS: [&str; 5] = ["rename", "cut", "copy", "paste", "delete"];
static CHOSEN: Mutex<Option<&'static str>> = Mutex::new(None);

/// What was chosen in the menu of Windows that is ours to do.
pub fn chosen() -> Option<&'static str> {
    lock(&CHOSEN).take()
}

/// Shows it, until something is chosen. Only on the thread of the window, and not while it draws.
pub fn show(of: &Of, at: POINT, more: bool) {
    let Ok((menu, popup)) = filled(of, more) else { return };
    win::dark_menus(crate::ui::c().dark);
    SHOWN.set(Some(menu.clone()));
    let id = unsafe {
        let _ = SetForegroundWindow(window());
        TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, window(), None).0 as u32
    };
    SHOWN.set(None);
    if id >= FIRST {
        let verb = verb_of(&menu, id - FIRST);
        match OURS.iter().find(|o| **o == verb) {
            Some(ours) => *lock(&CHOSEN) = Some(ours),
            None => {
                let _ = invoke(&menu, Some(id - FIRST), "", &folder_of(of), at);
            }
        }
    }
    let _ = unsafe { DestroyMenu(popup) };
    tray::wake();
}

/// What Windows tells the window while the menu is open.
pub fn answer(message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if !matches!(message, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        return None;
    }
    let menu = SHOWN.with_borrow(Clone::clone)?;
    let said = tell(&menu, message, w, l)?;
    Some(if message == WM_MENUCHAR { said } else { LRESULT(if message == WM_INITMENUPOPUP { 0 } else { 1 }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn lines(of: Of) -> Vec<Line> {
        ask(&Default::default(), of, false).1.recv_timeout(std::time::Duration::from_secs(20)).unwrap()
    }

    #[test]
    fn letters_for_keys_are_left_out() {
        assert_eq!(plain("&Open\tCtrl+O"), "Open");
        assert_eq!(plain("Cut && paste"), "Cut & paste");
    }

    /// One at a time, as only the last menu is read.
    #[test]
    fn the_menus_of_windows_are_read_and_run() {
        let folder = Scratch::new("explorer menu");
        let file = folder.join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let what = vec![What::file(file.to_string_lossy())];
        let found = lines(Of::Things(what.clone()));
        let has = |l: &[Line], verb: &str| l.iter().any(|l| l.verb == verb);
        for verb in ["cut", "copy", "delete", "rename", "properties"] {
            assert!(has(&found, verb), "{verb} in {:?}", found.iter().map(|l| (&l.text, &l.verb)).collect::<Vec<_>>());
        }
        assert!(found.iter().all(|l| l.below.is_empty() || l.below.iter().any(|b| !b.text.is_empty())));
        if std::env::var_os("TOOLBOX_SHOW").is_some() {
            show_lines(&found, 0);
        }

        let place = Place::Folder(folder.to_string_lossy().into_owned());
        let (token, ground) = ask(&Default::default(), Of::Ground(place), false);
        let ground = ground.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        if std::env::var_os("TOOLBOX_SHOW").is_some() {
            show_lines(&ground, 0);
        }
        // New things are made by Windows.
        let new = ground.iter().find(|l| l.below.iter().any(|b| b.text.contains("Text") || b.text.contains("ZIP") || b.text.contains("ip")));
        if let Some(text) = new.and_then(|n| n.below.iter().find(|b| b.text.contains("Text"))) {
            run(token, text.id, POINT::default());
            let since = std::time::Instant::now();
            while std::fs::read_dir(&*folder).unwrap().count() < 2 {
                assert!(since.elapsed().as_secs() < 10, "no new file came");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }

    fn show_lines(lines: &[Line], depth: usize) {
        for l in lines {
            println!("{}{} [{}] {}{}", "    ".repeat(depth), l.text, l.verb, if l.picture.is_some() { "P" } else { "" }, if l.off { " off" } else { "" });
            show_lines(&l.below, depth + 1);
        }
    }
}
