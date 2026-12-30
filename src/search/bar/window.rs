//! The window of the bar.

use super::list::{self, Results, Row, Thing};
use super::{Keys, Settings};
use crate::fluent::{self, Words};
use crate::i18n::{self, tr};
use crate::icons;
use crate::pages::Nav;
use crate::prefs::{Language, Prefs};
use crate::search::sums;
use crate::search::things::{self, App as Installed, Do, Known, Look, Past};
use crate::search::text::{Query, marks};
use crate::win;
use crate::{downloads, frame, places, service, tour, tray, ui};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, ColorImage, FontId, Key, Margin, Modifiers, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, HDC, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, RDW_ERASE,
    RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

pub const SIZE: Vec2 = vec2(720.0, 488.0);
const FIELD: f32 = 60.0;
const FOOT: f32 = 40.0;
const ROW: f32 = 46.0;
const HEAD: f32 = 28.0;
const SIDE: f32 = 8.0;

/// The mark that others find the window by.
const MARK: &str = "Search";
const HOT: usize = 0x5442;

// What others may ask of the window.
const SHOW: usize = 1;
const RELOAD: usize = 2;
const STATE: usize = 3;
const WORKS: isize = 1;
const TAKEN: isize = 2;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static BEFORE: AtomicIsize = AtomicIsize::new(0);
static WAKE: OnceLock<egui::Context> = OnceLock::new();
/// The bar is open, and how often it was opened.
static SHOWN: AtomicBool = AtomicBool::new(false);
static OPENED: AtomicU32 = AtomicU32::new(0);
/// The window library shows the window after its first picture, which it must not.
static WAITS: AtomicBool = AtomicBool::new(true);
static KEYS_WORK: AtomicBool = AtomicBool::new(false);
static ENDS: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicI32 = AtomicI32::new(96);
static PRESSED: Mutex<Option<Instant>> = Mutex::new(None);
/// What went wrong after the bar was closed.
static FAILED: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

// --- For the other windows of the program ---

fn message() -> u32 {
    static MESSAGE: AtomicU32 = AtomicU32::new(0);
    if MESSAGE.load(Relaxed) == 0 {
        MESSAGE.store(unsafe { RegisterWindowMessageW(w!("WindowsToolbox.Search")) }, Relaxed);
    }
    MESSAGE.load(Relaxed)
}

fn tell(what: usize) -> Option<isize> {
    let window = tray::find_marked(MARK)?;
    let mut answer = 0;
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let sent = SendMessageTimeoutW(window, message(), WPARAM(what), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut answer));
        (sent.0 != 0).then_some(answer as isize)
    }
}

pub fn runs() -> bool {
    tray::find_marked(MARK).is_some()
}

pub fn open() {
    tell(SHOW);
}

pub fn reload() {
    tell(RELOAD);
}

/// Whether its keys open it. `None` when the bar does not run.
pub fn keys_work() -> Option<bool> {
    tell(STATE).map(|a| a == WORKS)
}

pub fn end() {
    if let Some(window) = tray::find_marked(MARK) {
        let _ = unsafe { PostMessageW(Some(window), tray::quit_message(), WPARAM(0), LPARAM(0)) };
    }
}

// --- The program ---

/// `--search`. With a folder, it saves pictures of itself with made-up results, and ends.
pub fn run(tour: Option<(&str, &[&str])>) -> Result<(), Box<dyn std::error::Error>> {
    if tour.is_none() {
        // One for each user. Windows lets go of it when the program ends.
        let one = unsafe { CreateMutexW(None, false, PCWSTR(tray::name("Search bar").as_ptr())) };
        if one.is_err() || unsafe { windows::Win32::Foundation::GetLastError() } == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            open();
            return Ok(());
        }
    }
    let tour = tour.map(|(folder, words)| Tour::new(folder, words));
    WAITS.store(tour.is_none(), Relaxed);
    let window = egui::ViewportBuilder::default()
        .with_title("Power Explorer Search")
        .with_inner_size(SIZE)
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_always_on_top();
    let mut options = crate::options(window);
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        // The only way in which DirectX 12 lets what is behind the window through.
        // It waits most of its life, so it should be small rather than fast.
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| eframe::wgpu::DeviceDescriptor {
            memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
            ..usual(adapter)
        });
        setup.instance_descriptor.backend_options.dx12.presentation_system = eframe::wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
    Ok(eframe::run_native(
        "Power Explorer Search",
        options,
        Box::new(move |cc| {
            use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(window)) = cc.window_handle().map(|h| h.as_raw())
                && tour.is_none()
            {
                take_over(HWND(window.hwnd.get() as _), &cc.egui_ctx);
            }
            Ok(Box::new(Bar::new(&cc.egui_ctx, tour)))
        }),
    )?)
}

fn take_over(window: HWND, ctx: &egui::Context) {
    WINDOW.store(window.0 as isize, Relaxed);
    let _ = WAKE.set(ctx.clone());
    unsafe {
        let own = answer as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
        BEFORE.store(SetWindowLongPtrW(window, GWLP_WNDPROC, own as *const () as isize), Relaxed);
        let _ = SetPropW(window, PCWSTR(tray::name(MARK).as_ptr()), Some(HANDLE(1 as _)));
        for m in [message(), tray::quit_message()] {
            let _ = ChangeWindowMessageFilterEx(window, m, MSGFLT_ALLOW, None);
        }
        set(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
        // Our own answer takes away what must not be there.
        SetWindowLongPtrW(window, GWL_STYLE, GetWindowLongPtrW(window, GWL_STYLE));
        // What is behind shows through, blurred, where nothing is painted.
        set(window, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0);
        let whole = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(window, &whole);
    }
    take_keys(window);
}

fn set(window: HWND, what: DWMWINDOWATTRIBUTE, value: i32) -> bool {
    unsafe { DwmSetWindowAttribute(window, what, (&raw const value).cast(), 4) }.is_ok()
}

fn take_keys(window: HWND) {
    let keys: HOT_KEY_MODIFIERS = match Settings::load().keys {
        Keys::AltSpace => MOD_ALT,
        Keys::CtrlSpace => MOD_CONTROL,
        Keys::CtrlShiftSpace => MOD_CONTROL | MOD_SHIFT,
    };
    unsafe {
        let _ = UnregisterHotKey(Some(window), HOT as i32);
        KEYS_WORK.store(RegisterHotKey(Some(window), HOT as i32, keys | MOD_NOREPEAT, VK_SPACE.0 as u32).is_ok(), Relaxed);
    }
}

unsafe extern "system" fn answer(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_HOTKEY if w.0 == HOT => {
            if SHOWN.load(Relaxed) { hide() } else { show() }
            return LRESULT(0);
        }
        // Another program is in front now.
        WM_ACTIVATE if w.0 & 0xFFFF == 0 && SHOWN.load(Relaxed) => hide(),
        // Alt would open a menu that is not there, with a sound.
        WM_SYSCOMMAND if w.0 & 0xFFF0 == SC_KEYMENU as usize => return LRESULT(0),
        // Black is what Windows sees through, and shows its blurred ground in.
        WM_ERASEBKGND => unsafe {
            let mut all = RECT::default();
            let _ = GetClientRect(window, &mut all);
            FillRect(HDC(w.0 as _), &all, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            return LRESULT(1);
        },
        WM_KEYDOWN => frame::note_key(w),
        WM_WINDOWPOSCHANGING if WAITS.load(Relaxed) => {
            let place = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
            place.flags &= !SWP_SHOWWINDOW;
        }
        WM_STYLECHANGING if w.0 as i32 == GWL_STYLE.0 => {
            let style = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
            // Windows would draw its three buttons into the blurred ground.
            style.styleNew &= !(WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
            if WAITS.load(Relaxed) {
                style.styleNew &= !WS_VISIBLE.0;
            }
        }
        _ if m == tray::quit_message() => {
            ENDS.store(true, Relaxed);
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            return LRESULT(0);
        }
        // Closed with Alt+F4, it only goes away.
        WM_CLOSE if !ENDS.load(Relaxed) => {
            hide();
            return LRESULT(0);
        }
        _ if m == message() => {
            match w.0 {
                SHOW if !SHOWN.load(Relaxed) => show(),
                RELOAD => take_keys(window),
                _ => {}
            }
            return LRESULT(if KEYS_WORK.load(Relaxed) { WORKS } else { TAKEN });
        }
        _ => {}
    }
    unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(BEFORE.load(Relaxed)), window, m, w, l) }
}

fn window() -> Option<HWND> {
    let window = WINDOW.load(Relaxed);
    (window != 0).then_some(HWND(window as _))
}

/// Puts the window on the screen that has the mouse, still unseen until its new picture is there,
/// but with the keyboard already, so that no letter is lost.
fn show() {
    let Some(window) = window() else { return };
    *lock(&PRESSED) = Some(Instant::now());
    WAITS.store(false, Relaxed);
    unsafe {
        let (mut at, mut across, mut down) = (POINT::default(), 96, 96);
        let _ = GetCursorPos(&mut at);
        let screen = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(screen, &mut about);
        let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &mut across, &mut down);
        SCALE.store(across as i32, Relaxed);
        let place = place_in(about.rcWork, across as f32 / 96.0);
        let (x, y, width, height) = (place.left, place.top, place.right - place.left, place.bottom - place.top);
        set(window, DWMWA_CLOAK, BOOL(1).0);
        // A window that comes to a screen of another scale is given another size on the way.
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE);
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = RedrawWindow(Some(window), None, None, RDW_ERASE | RDW_INVALIDATE);
        SHOWN.store(true, Relaxed);
        OPENED.fetch_add(1, Relaxed);
        let _ = SetForegroundWindow(window);
    }
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

/// In the middle, a little above it, where the eyes are.
fn place_in(area: RECT, scale: f32) -> RECT {
    let (width, height) = ((SIZE.x * scale).round() as i32, (SIZE.y * scale).round() as i32);
    let left = area.left + (area.right - area.left - width) / 2;
    let top = area.top + ((area.bottom - area.top - height) * 2 / 5).max(0);
    RECT { left, top, right: left + width, bottom: top + height }
}

fn hide() {
    if !SHOWN.swap(false, Relaxed) {
        return;
    }
    if let Some(window) = window() {
        set(window, DWMWA_CLOAK, BOOL(1).0);
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    }
}

// --- What is asked in the background ---

#[derive(Default)]
struct Wanted {
    /// Counts up, so that an old question is not answered.
    number: u64,
    typed: Option<String>,
    icons: Vec<Look>,
    /// The apps may have changed.
    apps: bool,
}

struct Shared {
    wanted: Mutex<Wanted>,
    bell: Condvar,
    found: Mutex<Option<(u64, Results)>>,
    icons: Mutex<Vec<(Look, Option<ColorImage>)>>,
    past: Mutex<Past>,
}

/// Answers the newest question only. What was typed meanwhile makes the older ones worthless.
fn seek(shared: &Shared, ctx: &egui::Context) {
    let mut apps: Vec<Installed> = Vec::new();
    things::prepare_thread();
    loop {
        let (number, typed, icons, look) = {
            let mut wanted = lock(&shared.wanted);
            while wanted.typed.is_none() && wanted.icons.is_empty() && !wanted.apps {
                wanted = shared.bell.wait(wanted).unwrap_or_else(|e| e.into_inner());
            }
            let typed = wanted.typed.take();
            // Icons can wait for what is typed, and one after the other.
            let icons = if typed.is_none() { wanted.icons.pop() } else { None };
            let look = typed.is_none() && icons.is_none() && std::mem::take(&mut wanted.apps);
            (wanted.number, typed, icons, look)
        };
        if let Some(typed) = typed {
            let found = if typed.trim().is_empty() { service::find("", 0) } else { service::find(&typed, list::FILES + 10) };
            if lock(&shared.wanted).typed.is_some() {
                continue;
            }
            let (files, state, more) = found.map_or((Vec::new(), None, false), |f| (f.files, Some(f.state), f.more));
            let results = list::build(&typed, &files, &apps, &lock(&shared.past), state, downloads::now());
            *lock(&shared.found) = Some((number, results));
            if more {
                let mut wanted = lock(&shared.wanted);
                wanted.typed.get_or_insert(typed);
            }
        }
        if let Some(look) = icons {
            let image = things::icon(&look);
            lock(&shared.icons).push((look, image));
        }
        if look {
            apps = things::apps();
            let mut wanted = lock(&shared.wanted);
            // What is on the screen may lack them.
            wanted.number += 1;
            drop(wanted);
        }
        ctx.request_repaint();
    }
}

// --- What is drawn ---

/// What can be done with a thing.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Open,
    AsAdmin,
    Folder,
    CopyPath,
    CopyName,
    Forget,
}

struct Bar {
    shared: Arc<Shared>,
    typed: String,
    asked: Option<(String, u64)>,
    results: Results,
    chosen: usize,
    /// The list of what can be done, open for the chosen thing, and what is chosen in it.
    menu: Option<usize>,
    /// A grave deed that waits for a second press.
    sure: Option<Do>,
    told: Option<(String, bool)>,
    icons: HashMap<Look, Option<TextureHandle>>,
    wished: HashSet<Look>,
    opened: u32,
    /// Pictures since it was opened.
    frames: u32,
    looked: Option<Instant>,
    again: Instant,
    scroll: bool,
    prefs: Option<(Prefs, bool)>,
    tour: Option<Tour>,
}

impl Bar {
    fn new(ctx: &egui::Context, tour: Option<Tour>) -> Self {
        let shared = Arc::new(Shared {
            wanted: Mutex::default(),
            bell: Condvar::new(),
            found: Mutex::default(),
            icons: Mutex::default(),
            past: Mutex::new(if tour.is_some() { Past::default() } else { Past::load() }),
        });
        let mut bar = Self {
            shared: shared.clone(),
            typed: String::new(),
            asked: None,
            results: Results::default(),
            chosen: 0,
            menu: None,
            sure: None,
            told: None,
            icons: HashMap::new(),
            wished: HashSet::new(),
            opened: 0,
            frames: 0,
            looked: None,
            again: Instant::now(),
            scroll: false,
            prefs: None,
            tour,
        };
        bar.dress(ctx);
        let ctx = ctx.clone();
        std::thread::spawn(move || seek(&shared, &ctx));
        if bar.tour.is_none() {
            bar.look_at_apps();
        }
        bar
    }

    fn look_at_apps(&mut self) {
        self.looked = Some(Instant::now());
        lock(&self.shared.wanted).apps = true;
        self.shared.bell.notify_one();
    }

    /// Language and colours as they are chosen now.
    fn dress(&mut self, ctx: &egui::Context) {
        let prefs = self.tour.as_ref().map_or_else(Prefs::load, |t| t.prefs);
        let now = (prefs, prefs.theme.is_dark());
        if self.prefs != Some(now) {
            self.prefs = Some(now);
            i18n::set(prefs.language);
            ui::install(ctx, now.1);
            if let Some(window) = window() {
                set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, now.1 as i32);
                set(window, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0);
            }
        }
    }

    /// Starts anew each time the bar is opened.
    fn begin(&mut self, ctx: &egui::Context) {
        self.dress(ctx);
        self.typed.clear();
        self.asked = None;
        (self.chosen, self.menu, self.sure) = (0, None, None);
        self.told = lock(&FAILED).take().map(|t| (t, true));
        self.frames = 0;
        self.scroll = true;
        // A picture that Windows did not have the last time is asked for again.
        self.icons.retain(|_, picture| picture.is_some());
        self.wished.retain(|look| self.icons.contains_key(look));
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
            self.look_at_apps();
        }
        std::thread::spawn(service::wake);
    }

    fn ask(&mut self) {
        let mut wanted = lock(&self.shared.wanted);
        // The same again now and then, as files come and go while the bar is open.
        let stale = self.again.elapsed() > Duration::from_millis(1200);
        if self.asked.as_ref().is_some_and(|(t, n)| *t == self.typed && *n == wanted.number) && !stale {
            return;
        }
        self.again = Instant::now();
        wanted.number += 1;
        wanted.typed = Some(self.typed.clone());
        // Those of the last results are not needed any more.
        for look in wanted.icons.drain(..) {
            self.wished.remove(&look);
        }
        self.asked = Some((self.typed.clone(), wanted.number));
        drop(wanted);
        self.shared.bell.notify_one();
    }

    fn take_answers(&mut self, ctx: &egui::Context) {
        if let Some((_, results)) = lock(&self.shared.found).take() {
            let same = results.typed == self.results.typed;
            let before = self.results.rows().nth(self.chosen).map(|r| r.thing.clone());
            self.results = results;
            // While someone reads the list, their place stays on the same thing.
            self.chosen = match before.filter(|_| same && self.chosen > 0) {
                Some(thing) => self.results.rows().position(|r| r.thing == thing).unwrap_or(0),
                None => 0,
            };
            if !same {
                (self.menu, self.scroll) = (None, true);
            }
        }
        for (look, image) in std::mem::take(&mut *lock(&self.shared.icons)) {
            let texture = image.map(|i| ctx.load_texture("search icon", i, TextureOptions::LINEAR));
            self.icons.insert(look, texture);
        }
    }

    fn row(&self) -> Option<&Row> {
        self.results.rows().nth(self.chosen)
    }

    fn acts(&self) -> Vec<(Act, char, &'static str, &'static str)> {
        let Some(row) = self.row() else { return Vec::new() };
        let mut all = vec![(Act::Open, '\u{E8E5}', "Open", "Enter")];
        let program = |name: &str| [".exe", ".msi", ".bat", ".cmd"].iter().any(|e| name.to_lowercase().ends_with(e));
        match &row.thing {
            Thing::Known(k) => {
                if matches!(k, Known::App { .. }) || matches!(k, Known::File { name, is_folder: false, .. } if program(name)) {
                    all.push((Act::AsAdmin, '\u{E7EF}', "Run as administrator", "Ctrl + Shift + Enter"));
                }
                if matches!(k, Known::File { .. }) {
                    all.push((Act::Folder, '\u{E838}', "Show in folder", "Ctrl + Enter"));
                    all.push((Act::CopyPath, '\u{E8C8}', "Copy the path", "Ctrl + C"));
                }
                all.push((Act::CopyName, '\u{E8AC}', "Copy the name", ""));
                if lock(&self.shared.past).recent(usize::MAX).contains(k) {
                    all.push((Act::Forget, '\u{E74D}', "Forget that I opened it", ""));
                }
            }
            _ => return Vec::new(),
        }
        all
    }

    fn act(&mut self, act: Act) {
        let Some(row) = self.row().cloned() else { return };
        // The picture tour only looks.
        if self.tour.is_some() {
            return;
        }
        self.menu = None;
        let path = row.thing.path();
        match (act, &row.thing) {
            (Act::CopyPath, _) if path.is_some() => self.copy(&path.unwrap_or_default()),
            (Act::CopyName, _) => self.copy(&row.name),
            (Act::Forget, Thing::Known(k)) => {
                let mut past = lock(&self.shared.past);
                past.forget(k);
                past.save();
                drop(past);
                self.asked = None;
            }
            (_, Thing::Answer(a)) => {
                let text = a.copied.clone();
                self.copy(&text);
                hide();
            }
            (_, Thing::Web(words)) => {
                let words = words.clone();
                start(move || win::shell_open(&format!("https://www.google.com/search?q={}", escaped(&words))));
            }
            (_, Thing::Do(what)) => {
                let what = *what;
                if what.is_grave() && self.sure != Some(what) {
                    self.sure = Some(what);
                    return;
                }
                start(move || what.run());
            }
            (Act::Folder, Thing::Known(Known::File { .. })) => {
                let path = path.unwrap_or_default();
                start(move || if Path::new(&path).exists() { crate::explorer::reveal(&path) } else { Err(GONE.into()) });
            }
            (_, Thing::Known(k)) => {
                let (k, admin, shared, typed) = (k.clone(), act == Act::AsAdmin, self.shared.clone(), self.typed.clone());
                start(move || {
                    let done = open_known(&k, admin);
                    let mut past = lock(&shared.past);
                    match &done {
                        Ok(()) => past.note(&typed, &k, downloads::now()),
                        Err(why) if why == GONE => past.forget(&k),
                        Err(_) => {}
                    }
                    past.save();
                    done
                });
            }
        }
    }

    fn copy(&mut self, text: &str) {
        let done = win::copy_text(text).is_some();
        self.told = Some((tr(if done { "Copied" } else { "Another program has the clipboard. Try again." }), !done));
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let many = if self.menu.is_some() { self.acts().len() } else { self.results.len() };
        let step = |at: usize, by: i32| (at as i32 + by).rem_euclid(many.max(1) as i32) as usize;
        let mut by = 0;
        for (m, k, n) in [
            (Modifiers::NONE, Key::ArrowDown, 1),
            (Modifiers::NONE, Key::ArrowUp, -1),
            (Modifiers::SHIFT, Key::Tab, -1),
            (Modifiers::NONE, Key::Tab, 1),
        ] {
            by += if pressed(m, k) { n } else { 0 };
        }
        // A page does not go round.
        let page = if pressed(Modifiers::NONE, Key::PageDown) { 6 } else if pressed(Modifiers::NONE, Key::PageUp) { -6 } else { 0 };
        if by != 0 || page != 0 {
            let at = self.menu.unwrap_or(self.chosen);
            let to = if by != 0 { step(at, by) } else { (at as i32 + page).clamp(0, many.max(1) as i32 - 1) as usize };
            if self.menu.is_some() { self.menu = Some(to) } else { self.chosen = to }
            (self.scroll, self.sure, self.told) = (true, None, None);
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if self.menu.is_some() || self.sure.is_some() {
                (self.menu, self.sure) = (None, None);
            } else {
                hide();
            }
        }
        if pressed(Modifiers::COMMAND, Key::K) {
            self.menu = if self.menu.is_none() && !self.acts().is_empty() { Some(0) } else { None };
        }
        let act = if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter) {
            Some(Act::AsAdmin)
        } else if pressed(Modifiers::COMMAND, Key::Enter) {
            Some(Act::Folder)
        } else if pressed(Modifiers::NONE, Key::Enter) {
            Some(self.menu.and_then(|at| self.acts().get(at).map(|a| a.0)).unwrap_or(Act::Open))
        } else {
            None
        };
        // What does not fit the thing opens it.
        if let Some(act) = act {
            let fits = act == Act::Open || self.acts().iter().any(|a| a.0 == act);
            self.act(if fits { act } else { Act::Open });
        }
        // Ctrl+C copies what is marked in the field, and otherwise the path.
        let marked = TextEdit::load_state(ctx, field_id()).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
        if !marked && ctx.input_mut(|i| {
            let before = i.events.len();
            i.events.retain(|e| !matches!(e, egui::Event::Copy));
            before != i.events.len()
        }) && self.row().is_some_and(|r| r.thing.path().is_some())
        {
            self.act(Act::CopyPath);
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let whole = ui.max_rect();
        // Over the blurred ground of Windows. Dense enough that every text stays easy to read.
        let ground = if self.tour.is_some() { p.ground } else { p.ground.gamma_multiply(0.82) };
        ui.painter().rect_filled(whole, 0.0, ground);
        self.field(ui, whole.with_max_y(whole.top() + FIELD));
        let line = Stroke::new(1.0, p.ink.gamma_multiply(0.10));
        ui.painter().hline(whole.x_range(), whole.top() + FIELD, line);
        let foot = whole.with_min_y(whole.bottom() - FOOT);
        let middle = Rect::from_min_max(pos2(whole.left(), whole.top() + FIELD + 1.0), pos2(whole.right(), foot.top()));
        let notice = self.notice();
        let note = if notice.is_some() { 44.0 } else { 0.0 };
        let area = middle.with_max_y(middle.bottom() - note);
        if self.menu.is_some() { self.menu(ui, area) } else { self.list(ui, area) }
        if let Some((text, button)) = notice {
            self.notice_line(ui, middle.with_min_y(middle.bottom() - note), &text, button);
        }
        ui.painter().rect_filled(foot, 0.0, p.ink.gamma_multiply(0.035));
        ui.painter().hline(whole.x_range(), foot.top(), line);
        self.foot(ui, foot);
        if self.tour.is_some() {
            ui.painter().rect_stroke(whole, 0.0, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
        }
    }

    fn field(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        ui::glyph(ui, ui::part(rect, 20.0, 20.0).center(), '\u{E721}', 18.0, p.muted);
        let room = ui::part(rect.shrink2(vec2(0.0, 15.0)), 54.0, rect.width() - 74.0);
        let size = 20.0;
        let rtl = if self.typed.is_empty() { i18n::rtl() } else { i18n::is_rtl(&self.typed) };
        if self.typed.is_empty() {
            let hint = Words::ours("Search files and apps, or type a sum");
            fluent::line(ui, room.with_min_y(room.top() + 1.0), &hint, size, false, p.muted);
        }
        // The text engine knows nothing of direction, so Farsi is drawn here, and the field only
        // takes the keys.
        let own = rtl || self.typed.chars().any(|c| i18n::is_rtl(&c.to_string()));
        let ink = if own { Color32::TRANSPARENT } else { p.ink };
        if own {
            ui.visuals_mut().text_cursor.stroke = Stroke::NONE;
            ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
            ui.visuals_mut().selection.stroke = Stroke::NONE;
        } else {
            ui.visuals_mut().text_cursor.stroke = Stroke::new(1.5, p.accent);
        }
        let edit = TextEdit::singleline(&mut self.typed)
            .id(field_id())
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .font(FontId::proportional(size))
            .text_color(ink)
            .char_limit(300)
            .lock_focus(true)
            // Next to the glass, in both directions of reading.
            .align(if i18n::rtl() { egui::Align2::RIGHT_TOP } else { egui::Align2::LEFT_TOP })
            .desired_width(room.width());
        let out = fluent::within(ui, room, egui::Layout::left_to_right(Align::Center), |ui| edit.show(ui));
        let name = tr("Search files and apps, or type a sum");
        out.response.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &name));
        out.response.response.request_focus();
        if own {
            let laid = ui::as_is_galley(ui, &self.typed, size, false, p.ink, f32::INFINITY);
            let width = |n: usize| {
                let part: String = self.typed.chars().take(n).collect();
                ui::as_is_galley(ui, &part, size, false, p.ink, f32::INFINITY).0.size().x
            };
            let end = self.typed.chars().count();
            let (from, to) = out.cursor_range.map_or((end, end), |r| (usize::from(r.secondary.index), usize::from(r.primary.index)));
            // It stands next to the glass, and is read from its own side.
            let long = laid.0.size().x;
            let left = if i18n::rtl() { room.right() - long } else { room.left() };
            let at = |n: usize| if laid.1 { left + long - width(n) } else { left + width(n) };
            if from != to {
                let (a, b) = (at(from), at(to));
                let marked = Rect::from_min_max(pos2(a.min(b), room.top()), pos2(a.max(b), room.bottom()));
                ui.painter().rect_filled(marked, 2.0, p.accent_soft);
            }
            let line = Rect::from_min_size(pos2(left, room.top()), vec2(long, 28.0));
            ui::draw_as_is(ui, line, laid.clone());
            let blink = ui.input(|i| i.time).rem_euclid(1.0) < 0.5 || self.tour.is_some();
            if blink {
                ui.painter().vline(at(to), room.top() + 2.0..=room.bottom() - 2.0, Stroke::new(1.5, p.accent));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Something about the search itself: what is wrong with it, or that it still reads a drive.
    fn notice(&self) -> Option<(String, Option<&'static str>)> {
        if let Some((text, _)) = &self.told {
            return Some((text.clone(), None));
        }
        if self.asked.is_none() || self.results.typed != self.typed && self.results.state.is_none() {
            return None;
        }
        let Some(state) = &self.results.state else {
            return Some((tr("Files cannot be searched, because the background service does not run. Run the setup again to repair it."), None));
        };
        if !state.on {
            return Some((tr("To find files, the names on your drives are read once."), Some("Find files too")));
        }
        if let Some(d) = state.drives.iter().find(|d| d.reading) {
            return Some((tr(&format!("Reading the names on {}: for the first time, {} so far", d.letter, sums::count(d.names))), None));
        }
        let bad = state.drives.iter().find(|d| d.problem.is_some() && d.names == 0)?;
        Some((tr(&format!("Drive {} could not be read (code {}).", bad.letter, bad.problem.unwrap_or(0))), None))
    }

    fn notice_line(&mut self, ui: &mut Ui, rect: Rect, text: &str, button: Option<&'static str>) {
        let p = ui::c();
        let bad = self.told.as_ref().is_some_and(|t| t.1);
        let inner = rect.shrink2(vec2(SIDE + 8.0, 4.0));
        ui.painter().rect_filled(rect.shrink2(vec2(SIDE, 3.0)), 6.0, p.ink.gamma_multiply(0.05));
        let color = if bad { p.fail } else { p.muted };
        ui::glyph(ui, ui::part(inner, 4.0, 20.0).center(), if bad { '\u{E783}' } else { '\u{E946}' }, 15.0, color);
        let room = inner.width() - 34.0 - if button.is_some() { 150.0 } else { 0.0 };
        fluent::line(ui, ui::part(inner, 34.0, room).with_min_y(inner.top() + 9.0), &Words::Name(text.to_owned()), 13.0, false, p.ink);
        if let Some(button) = button {
            fluent::within(ui, inner, ui::from_far(), |ui| {
                if ui::secondary(ui, button).clicked() && self.tour.is_none() {
                    let shared = self.shared.clone();
                    std::thread::spawn(move || {
                        service::set_search(true);
                        lock(&shared.wanted).number += 1;
                    });
                }
            });
        }
    }

    fn list(&mut self, ui: &mut Ui, area: Rect) {
        let query = Query::new(&self.results.typed);
        let (mut clicked, mut asked) = (None, None);
        let scroll = std::mem::take(&mut self.scroll);
        let groups = self.results.groups.clone();
        fluent::within(ui, area, egui::Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ScrollArea::vertical().auto_shrink(false).id_salt("results").show(ui, |ui| {
                let mut at = 0;
                for (title, rows) in &groups {
                    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
                    let place = ui::part(head, SIDE + 12.0, head.width() - 2.0 * SIDE - 24.0);
                    fluent::line(ui, place.with_min_y(head.top() + 9.0), &Words::Name(title.clone()), 12.0, true, ui::c().muted);
                    for row in rows {
                        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                        let on = at == self.chosen;
                        if on && scroll {
                            // With its heading, when it is the first.
                            let show = if at == 0 { rect.with_min_y(rect.top() - HEAD) } else { rect };
                            ui.scroll_to_rect(show.expand2(vec2(0.0, 4.0)), None);
                        }
                        if ui.is_rect_visible(rect) {
                            self.draw_row(ui, rect.shrink2(vec2(SIDE, 0.0)), row, on, response.hovered(), &query);
                        }
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{}, {}", row.name, row.note)));
                        if response.clicked() {
                            clicked = Some(at);
                        } else if response.secondary_clicked() {
                            asked = Some(at);
                        }
                        at += 1;
                    }
                }
                ui.allocate_space(vec2(1.0, 8.0));
            });
        });
        if let Some(at) = clicked {
            self.chosen = at;
            self.act(Act::Open);
        }
        if let Some(at) = asked {
            self.chosen = at;
            self.menu = (!self.acts().is_empty()).then_some(0);
        }
    }

    fn draw_row(&mut self, ui: &Ui, rect: Rect, row: &Row, on: bool, hovered: bool, query: &Query) {
        let p = ui::c();
        ground(ui, rect, on, hovered);
        let icon = Rect::from_center_size(ui::part(rect, 12.0, 28.0).center(), Vec2::splat(28.0));
        let texture = row.look.as_ref().and_then(|l| self.icons.get(l)).and_then(|t| t.as_ref());
        match (&row.thing, texture) {
            // Our own apps, with the icons that their tabs have.
            (Thing::Do(Do::Ours(word)), _) => icons::paint(ui, Nav::of(word).app_icon(), Rect::from_center_size(icon.center(), Vec2::splat(26.0))),
            (_, Some(t)) => {
                let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                // A small icon is not blown up.
                let size = t.resolution_vec2().max_elem().min(26.0);
                ui.painter().image(t.id(), Rect::from_center_size(icon.center(), Vec2::splat(size)), whole, Color32::WHITE);
            }
            (_, None) => ui::glyph(ui, icon.center(), row.glyph, 18.0, p.muted),
        }
        if let Some(look) = row.look.as_ref().filter(|l| !self.icons.contains_key(l)).cloned()
            && self.wished.insert(look.clone())
        {
            lock(&self.shared.wanted).icons.push(look);
            self.shared.bell.notify_one();
        }
        let sure = matches!(&row.thing, Thing::Do(d) if on && self.sure == Some(*d));
        let answer = matches!(row.thing, Thing::Answer(_));
        let text = ui::part(rect, 52.0, rect.width() - 64.0);
        let (size, top) = if answer { (18.0, 3.0) } else { (14.5, 5.0) };
        let place = text.with_min_y(text.top() + top);
        if matches!(row.thing, Thing::Known(_)) {
            marked(ui, place, &row.name, query, size);
        } else {
            fluent::line(ui, place, &Words::Name(one_way(&row.name)), size, answer, p.ink);
        }
        let (note, color) = if sure { (tr("Press Enter again to do it"), p.fail) } else { (one_way(&row.note), p.muted) };
        // A long path loses its middle, as its start and its end tell the most.
        let note = if row.thing.path().is_some() { i18n::whole(&short(ui, &row.note, text.width())) } else { note };
        fluent::line(ui, text.with_min_y(text.top() + 25.0), &Words::Name(note), 12.0, sure, color);
    }

    fn menu(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui::c();
        let (acts, Some(row)) = (self.acts(), self.row().cloned()) else { return };
        let chosen = self.menu.unwrap_or(0);
        let head = ui::part(area, SIDE + 12.0, area.width() - 2.0 * SIDE - 24.0);
        fluent::line(ui, head.with_min_y(area.top() + 12.0), &Words::Name(row.name), 14.5, true, p.ink);
        fluent::line(ui, head.with_min_y(area.top() + 34.0), &Words::Name(row.note), 12.0, false, p.muted);
        let mut done = None;
        for (i, (act, glyph, name, keys)) in acts.into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(area.left() + SIDE, area.top() + 62.0 + i as f32 * 42.0), vec2(area.width() - 2.0 * SIDE, 40.0));
            let response = ui.interact(rect, ui.scope_id().with(("act", i)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == chosen, tr(name)));
            ground(ui, rect, i == chosen, response.hovered());
            ui::glyph(ui, ui::part(rect, 12.0, 28.0).center(), glyph, 16.0, p.ink);
            fluent::line(ui, ui::part(rect, 52.0, 320.0).with_min_y(rect.top() + 10.0), &Words::ours(name), 14.0, false, p.ink);
            fluent::line_far(ui, ui::part(rect, 0.0, rect.width() - 12.0).with_min_y(rect.top() + 11.0), &Words::Name(keys.to_owned()), 12.0, false, p.muted);
            if response.clicked() {
                done = Some(act);
            }
        }
        if let Some(act) = done {
            self.act(act);
        }
    }

    /// The keys that work now, with what they do.
    fn foot(&mut self, ui: &mut Ui, rect: Rect) {
        let enter = match self.row().map(|r| &r.thing) {
            None => None,
            Some(Thing::Answer(_)) => Some("Copy the answer"),
            Some(Thing::Do(Do::Ours(_)) | Thing::Known(_)) => Some("Open"),
            Some(Thing::Do(_)) => Some("Do it"),
            Some(Thing::Web(_)) => Some("Search"),
        };
        let enter = self.menu.and_then(|at| self.acts().get(at).map(|a| a.2)).or(enter);
        let is_file = self.row().is_some_and(|r| r.thing.path().is_some());
        let mut near: Vec<(&str, &str)> = enter.map(|e| ("Enter", e)).into_iter().collect();
        if self.menu.is_none() {
            if is_file {
                near.push(("Ctrl + Enter", "Show in folder"));
            }
            if !self.acts().is_empty() {
                near.push(("Ctrl + K", "More"));
            }
        }
        let p = ui::c();
        let inner = rect.shrink2(vec2(SIDE + 12.0, 0.0));
        let mut start = 0.0;
        for (key, what) in near {
            start += keycap(ui, inner, start, key) + 7.0;
            let at = ui::part(inner, start, 200.0);
            start += fluent::line(ui, at.with_min_y(rect.center().y - 8.0), &Words::ours(what), 12.0, false, p.muted).width() + 18.0;
        }
        let (word, _) = fluent::fitted(ui, &Words::ours(if self.menu.is_some() { "Go back" } else { "Close" }), 12.0, false, p.muted, 100.0);
        let cap = 38.0;
        let from = inner.width() - word.size().x - 7.0 - cap;
        let used = keycap(ui, inner, from, "Esc");
        let what = if self.menu.is_some() { "Go back" } else { "Close" };
        fluent::line(ui, ui::part(inner, from + used + 7.0, 100.0).with_min_y(rect.center().y - 8.0), &Words::ours(what), 12.0, false, p.muted);
    }
}

/// What was typed or worked out in Latin keeps its order in the Farsi program.
fn one_way(text: &str) -> String {
    if text.chars().any(|c| i18n::is_rtl(&c.to_string())) { text.to_owned() } else { i18n::whole(text) }
}

const GONE: &str = "It is not there any more.";

fn field_id() -> egui::Id {
    egui::Id::unique("search field")
}

/// Behind a row that is chosen, or under the mouse: a fill, and for the chosen one also a bar at
/// its side, so that it does not hang on a colour alone.
fn ground(ui: &Ui, rect: Rect, on: bool, hovered: bool) {
    let p = ui::c();
    let rect = rect.shrink2(vec2(0.0, 1.0));
    if on || hovered {
        ui.painter().rect_filled(rect, 6.0, p.ink.gamma_multiply(if on { 0.10 } else { 0.05 }));
    }
    if on {
        let bar = ui::part(rect, 0.0, 3.0).shrink2(vec2(0.0, rect.height() / 2.0 - 9.0));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    }
}

/// Draws a key as it is on the keyboard. Returns its width.
fn keycap(ui: &Ui, row: Rect, start: f32, key: &str) -> f32 {
    let p = ui::c();
    let laid = ui::as_is_galley(ui, key, 11.0, false, p.ink, f32::INFINITY);
    let size = laid.0.size();
    let cap = Rect::from_center_size(ui::part(row, start, size.x + 12.0).center(), vec2(size.x + 12.0, 20.0));
    ui.painter().rect(cap, 4.0, p.control.gamma_multiply(0.6), Stroke::new(1.0, p.ink.gamma_multiply(0.22)), StrokeKind::Inside);
    ui::draw_as_is(ui, Rect::from_center_size(cap.center(), size), laid);
    cap.width()
}

/// A name with the letters that were typed stronger and in the accent colour.
fn marked(ui: &Ui, rect: Rect, name: &str, query: &Query, size: f32) {
    let p = ui::c();
    let parts = marks(name, query);
    let one_way = !name.chars().any(|c| i18n::is_rtl(&c.to_string()));
    if !one_way || parts.is_empty() {
        let drawn = fluent::line(ui, rect, &Words::Name(name.to_owned()), size, false, p.ink);
        // Letters that join cannot be drawn in pieces, so a line below them marks them.
        let measure = |t: &str| ui::as_is_galley(ui, t, size, false, p.ink, f32::INFINITY).0.size().x;
        if measure(name) <= rect.width() && (i18n::is_rtl(name) || !name.chars().any(|c| i18n::is_rtl(&c.to_string()))) {
            for (from, to) in parts {
                let (before, width) = (measure(&name[..from]), measure(&name[from..to]));
                let left = if i18n::is_rtl(name) { drawn.right() - before - width } else { drawn.left() + before };
                let y = (drawn.bottom() - 1.0).min(rect.top() + 18.5);
                ui.painter().rect_filled(Rect::from_min_size(pos2(left, y), vec2(width, 1.5)), 0.5, p.accent);
            }
        }
        return;
    }
    let mut job = LayoutJob { wrap: TextWrapping { max_width: rect.width(), max_rows: 1, break_anywhere: true, overflow_character: Some('…') }, ..Default::default() };
    let mut add = |text: &str, on: bool| {
        let font = FontId::new(size, if on { ui::semibold() } else { egui::FontFamily::Proportional });
        job.append(text, 0.0, TextFormat { font_id: font, color: if on { p.accent } else { p.ink }, ..Default::default() });
    };
    let mut at = 0;
    for (from, to) in parts {
        add(&name[at..from], false);
        add(&name[from..to], true);
        at = to;
    }
    add(&name[at..], false);
    let galley = ui.painter().layout_job(job);
    let left = if i18n::rtl() { rect.right() - galley.size().x } else { rect.left() };
    ui.painter().galley(pos2(left, rect.top()), galley, p.ink);
}

/// A path that is cut in its middle where it does not fit.
fn short(ui: &Ui, path: &str, width: f32) -> String {
    let fits = |t: &str| ui::as_is_galley(ui, t, 12.0, false, Color32::BLACK, f32::INFINITY).0.size().x <= width;
    if fits(path) {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('\\').collect();
    for skip in 1..parts.len().saturating_sub(2) {
        let text = format!("{}\\…\\{}", parts[0], parts[1 + skip..].join("\\"));
        if fits(&text) {
            return text;
        }
    }
    path.to_owned()
}

fn escaped(words: &str) -> String {
    words.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Closes the bar and does something that may take a while. When it fails, the bar comes back and
/// says why.
fn start(what: impl FnOnce() -> Result<(), String> + Send + 'static) {
    // What opens now may come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    hide();
    std::thread::spawn(move || {
        things::prepare_thread();
        if let Err(why) = what() {
            *lock(&FAILED) = Some(tr(&why));
            if let Some(window) = window() {
                let _ = unsafe { PostMessageW(Some(window), message(), WPARAM(SHOW), LPARAM(0)) };
            }
        }
    });
}

fn open_known(what: &Known, admin: bool) -> Result<(), String> {
    match what {
        Known::App { id, .. } if admin => win::shell_run_as(&format!("shell:AppsFolder\\{id}")),
        Known::App { id, .. } => things::start_app(id),
        Known::File { is_folder, name, .. } => {
            let path = Thing::Known(what.clone()).path().unwrap_or_default();
            if !Path::new(&path).exists() {
                return Err(GONE.into());
            }
            let ours = !is_folder && (crate::media::library::is_media(name) || crate::media::links::is_torrent_file(name));
            match () {
                _ if admin => win::shell_run_as(&path),
                _ if ours && crate::media::links::is_torrent_file(name) => things::own(&["--download", &path]),
                _ if ours => things::own(&[&path]),
                _ => win::shell_open(&path),
            }
        }
    }
}

impl eframe::App for Bar {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if frame::wants_paste(true)
            && let Some(text) = win::copied_text()
        {
            input.events.push(egui::Event::Paste(text.lines().next().unwrap_or("").to_owned()));
        }
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        output.platform_output.commands.retain(|c| match c {
            egui::OutputCommand::CopyText(text) => {
                win::copy_text(text);
                false
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let opened = OPENED.load(Relaxed);
        if opened != self.opened {
            self.opened = opened;
            self.begin(&ctx);
        }
        // The first picture after it was opened is on its way to the screen: now it may be seen.
        self.frames += 1;
        if self.frames == 2 && SHOWN.load(Relaxed) {
            if let Some(window) = window() {
                set(window, DWMWA_CLOAK, BOOL(0).0);
            }
            if let Some(since) = lock(&PRESSED).take()
                && places::is_apart()
            {
                println!("open after {:.1} ms", since.elapsed().as_secs_f64() * 1000.0);
            }
        } else if self.frames < 2 {
            ctx.request_repaint();
        }
        self.take_answers(&ctx);
        if let Some(mut tour) = self.tour.take() {
            tour.step(self, &ctx);
            self.tour = Some(tour);
        } else if SHOWN.load(Relaxed) {
            self.keys(&ctx);
        }
        let before = self.typed.clone();
        self.draw(ui);
        if self.typed != before {
            (self.sure, self.told, self.menu) = (None, None, None);
        }
        if self.tour.is_none() && SHOWN.load(Relaxed) {
            self.ask();
            ctx.request_repaint_after(Duration::from_millis(1300));
        }
    }
}

// --- Pictures ---

/// Looks at the bar in several states, with made-up results.
struct Tour {
    prefs: Prefs,
    folder: PathBuf,
    at: usize,
    since: Option<Instant>,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

const STOPS: [(&str, &str); 11] = [
    ("empty", ""),
    ("typed", "holiday"),
    ("menu", "holiday"),
    ("sum", "1250 * 12%"),
    ("sure", "shut"),
    ("none", "zzqx"),
    ("farsi", "گزارش"),
    ("reading", "report"),
    ("off", "report"),
    // Our own apps: all of them, as before anything was opened, and among what else is found.
    ("ours", ""),
    ("found", "explorer"),
];

impl Tour {
    fn new(folder: &str, words: &[&str]) -> Self {
        use crate::prefs::Theme;
        Self {
            prefs: Prefs {
                language: Language::of_words(words),
                theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light },
            },
            folder: folder.into(),
            at: 0,
            since: None,
            asked: false,
            saved: Arc::default(),
        }
    }

    fn step(&mut self, bar: &mut Bar, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(30));
        let Some((name, typed)) = STOPS.get(self.at).copied() else {
            let _ = std::fs::write(self.folder.join("untranslated.txt"), i18n::missing().join("\n"));
            let _ = std::fs::write(self.folder.join("cut.txt"), i18n::cut().join("\n"));
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        };
        if self.since.is_none() {
            bar.typed = typed.to_owned();
            bar.asked = Some((typed.to_owned(), 0));
            bar.results = made_up(name, typed);
            // Reading the programs takes a moment, which is not to be taken from the pictures.
            self.since = Some(Instant::now());
            bar.chosen = if name == "typed" { 1 } else { 0 };
            bar.menu = (name == "menu").then_some(1);
            bar.sure = (name == "sure").then_some(Do::ShutDown);
            bar.scroll = true;
        }
        if !self.asked && self.since.is_some_and(|t| t.elapsed() > Duration::from_millis(700)) {
            self.asked = true;
            let (saved, path) = (self.saved.clone(), self.folder.join(format!("{}-{name}.png", self.at + 1)));
            ctx.request_screenshot(move |image| {
                let _ = tour::write_png(&path, &image);
                saved.fetch_add(1, Relaxed);
            });
        }
        if self.asked && self.saved.load(Relaxed) > self.at {
            self.at += 1;
            (self.since, self.asked) = (None, false);
        }
    }
}

fn made_up(name: &str, typed: &str) -> Results {
    use crate::search::{DriveState, File, State};
    let file = |name: &str, folder: &str, is_folder| File { name: name.into(), folder: folder.into(), is_folder, score: 0 };
    let all = [
        file("Holiday film 2160p.mkv", r"D:\Films", false),
        file("Holiday photos", r"D:\Pictures", true),
        file("Holiday budget.xlsx", r"C:\Users\Sara\Documents", false),
        file("Our holiday song, recorded on the last evening by the sea with everyone singing along.mp3", r"D:\Music\A very long folder name that goes on\Another long folder name\And one more to be sure\Recordings\2026", false),
        file("Report final.docx", r"C:\Users\Sara\Documents", false),
        file("Monthly report.pdf", r"C:\Users\Sara\Downloads", false),
        file("گزارش كلي ۱۴۰۵.pdf", r"C:\Users\Sara\Documents\کارها", false),
        file("گزارش سفر.docx", r"D:\سفر", false),
        file("notes on holiday plans.txt", r"C:\Users\Sara\Desktop", false),
        file("Setup.exe", r"C:\Users\Sara\Downloads", false),
    ];
    let query = Query::new(typed);
    let mut found: Vec<File> = all
        .iter()
        .filter_map(|f| query.score(&crate::search::text::folded(&f.name)).map(|score| File { score, ..f.clone() }))
        .collect();
    found.sort_by_key(|f| f.score);
    let mut past = Past::default();
    if name == "empty" {
        for (i, f) in all.iter().enumerate().rev().filter(|(i, _)| i % 2 == 0) {
            past.note("", &Known::File { folder: f.folder.clone(), name: f.name.clone(), is_folder: f.is_folder }, 100 - i as u64);
        }
    }
    let drive = |reading| DriveState { letter: 'D', names: 412_345, reading, problem: None };
    let state = State { on: name != "off", drives: vec![drive(name == "reading")] };
    let apps: Vec<Installed> = if name == "found" { things::apps().into_iter().filter(|a| a.name == "Power Explorer").collect() } else { Vec::new() };
    list::build(typed, &found, &apps, &past, Some(state), 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_put_on_the_screen_of_the_mouse() {
        let screen = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        let at = place_in(screen, 1.5);
        assert_eq!((at.right - at.left, at.bottom - at.top), (1080, 732));
        assert_eq!(at.left + 1920, 0 - at.right);
        assert!(at.top > 0 && at.top < screen.bottom - at.bottom);
        // On a small screen its field stays in view.
        assert_eq!(place_in(RECT { left: 0, top: 0, right: 800, bottom: 400 }, 1.0).top, 0);
    }

    #[test]
    fn words_for_the_web_are_escaped() {
        assert_eq!(escaped("a b&c=#"), "a%20b%26c%3D%23");
        assert_eq!(escaped("سلام"), "%D8%B3%D9%84%D8%A7%D9%85");
    }
}
