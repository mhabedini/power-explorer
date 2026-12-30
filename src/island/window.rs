//! The window of the Island, and the program around it. Windows is given a finished picture, so
//! nothing happens here while nothing changes.

use super::drop::{Gate, Thing, give};
use super::face::{self, Do, Face, Pace, STAGE};
use super::media::{self, Press, Watch};
use super::place::{self, Edge, Screen, Spot, Stand};
use super::state::{all_packs, Charge, Dragged, Facts, Form, News, Song, Target, Timer};
use super::state::Around;
use super::{Loads, Settings, Told};
use crate::archives::beside::{self, Call};
use crate::i18n;
use crate::media::engine::SILENT;
use crate::prefs::{Language, Prefs};
use crate::search::{bar, things};
use crate::tray::{self, Ask, Handed};
use crate::{device, win};
use eframe::egui::{self, PointerButton, Pos2, Vec2, pos2, vec2};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_FLAGS, SND_LOOP, SND_NODEFAULT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// The mark that others find the window by.
const MARK: &str = "Island";
/// Marks what the main window tells.
const TOLD: usize = 0x5442_5833;
const TAKEN: usize = 0x5442_5834;
const MOST: usize = 1 << 20;
/// Something waits in [`SONG`].
const WAKE: u32 = WM_APP + 1;

/// What the window hears, until the program comes to it.
pub enum Event {
    Moved(Pos2),
    Left,
    Pressed(Pos2, bool),
    /// By a finger, which leaves at once.
    Touched,
    Wheel(f32),
    Told(Told),
    Dragged(Option<(Vec<Target>, Option<Target>)>),
    Dropped(Thing, Target),
    /// The charger, the screens, the windows or the settings changed.
    Power,
    Screens,
    Windows,
    Settings,
}

thread_local! {
    static HEARD: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The upper left corner of the stage on the screen, and the pixels in a point.
    static STAGE_AT: Cell<(i32, i32, f32)> = const { Cell::new((0, 0, 1.0)) };
    static STAND: Cell<Option<Stand>> = const { Cell::new(None) };
    static HAND: Cell<bool> = const { Cell::new(false) };
    /// Where the mouse was last, on all screens together.
    static MOUSE: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) };
    /// It is being pulled to another place.
    static MOVES: Cell<bool> = const { Cell::new(false) };
    static GIVES: Cell<bool> = const { Cell::new(false) };
    /// Whether what is told now would be seen.
    static SEEN: Cell<bool> = const { Cell::new(true) };
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ENDS: AtomicBool = AtomicBool::new(false);
static SONG: Mutex<Option<Option<Song>>> = Mutex::new(None);

pub fn hear(what: Event) {
    HEARD.with_borrow_mut(|all| all.push(what));
}

/// Files are being dragged off the Island.
pub fn gives() -> bool {
    GIVES.get()
}

/// A place on the screen as one on the stage.
pub fn on_stage(x: i32, y: i32) -> Pos2 {
    let (left, top, scale) = STAGE_AT.get();
    pos2((x - left) as f32 / scale, (y - top) as f32 / scale)
}

/// Where on the stage the Island is.
pub fn stand() -> Stand {
    STAND.get().unwrap_or_default()
}

// --- For the other windows of the program ---

fn message() -> u32 {
    static MESSAGE: AtomicU32 = AtomicU32::new(0);
    if MESSAGE.load(Relaxed) == 0 {
        MESSAGE.store(unsafe { RegisterWindowMessageW(w!("WindowsToolbox.Island")) }, Relaxed);
    }
    MESSAGE.load(Relaxed)
}

pub fn runs() -> bool {
    tray::find_marked(MARK).is_some()
}

/// Its settings or the language changed.
pub fn reload() {
    if let Some(window) = tray::find_marked(MARK) {
        let _ = unsafe { PostMessageW(Some(window), message(), WPARAM(0), LPARAM(0)) };
    }
}

pub fn end() {
    if let Some(window) = tray::find_marked(MARK) {
        let _ = unsafe { PostMessageW(Some(window), tray::quit_message(), WPARAM(0), LPARAM(0)) };
    }
}

/// Whether it took it, and will show it.
pub fn tell(what: &Told) -> bool {
    let (Some(window), Ok(text)) = (tray::find_marked(MARK), serde_json::to_vec(what)) else { return false };
    let data = COPYDATASTRUCT { dwData: TOLD, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
    let mut answer = 0;
    let sent = unsafe { SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut answer)) };
    sent.0 != 0 && answer == TAKEN
}

// --- What the window is told ---

fn place_of(window: HWND, l: LPARAM) -> Pos2 {
    let mut at = POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: (l.0 >> 16 & 0xFFFF) as i16 as i32 };
    let _ = unsafe { ClientToScreen(window, &mut at) };
    MOUSE.set(at);
    on_stage(at.x, at.y)
}

unsafe extern "system" fn answer(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            hear(Event::Moved(place_of(window, l)));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            hear(Event::Left);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let down = m == WM_LBUTTONDOWN;
            unsafe {
                if down {
                    SetCapture(window);
                } else {
                    let _ = ReleaseCapture();
                }
                // Windows marks a click that a finger or pen made.
                if GetMessageExtraInfo().0 & 0xFFFF_FF00 == 0xFF51_5700 {
                    hear(Event::Touched);
                }
            }
            hear(Event::Pressed(place_of(window, l), down));
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            hear(Event::Wheel((w.0 >> 16 & 0xFFFF) as i16 as f32 / 120.0));
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            unsafe { SetCursor(LoadCursorW(None, if MOVES.get() { IDC_SIZEALL } else if HAND.get() { IDC_HAND } else { IDC_ARROW }).ok()) };
            return LRESULT(1);
        }
        // It never takes the keyboard from the window in use.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_COPYDATA => {
            let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
            if data.dwData != TOLD || data.cbData as usize > MOST || data.lpData.is_null() {
                return LRESULT(0);
            }
            let text = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
            let Ok(told) = serde_json::from_slice::<Told>(text) else { return LRESULT(0) };
            // Behind a film nobody would see it. Windows keeps it for later.
            if matches!(told, Told::Finished(..) | Told::Packed(..)) && !SEEN.get() {
                return LRESULT(0);
            }
            hear(Event::Told(told));
            return LRESULT(TAKEN as isize);
        }
        WM_POWERBROADCAST => {
            hear(Event::Power);
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => hear(Event::Screens),
        WM_SETTINGCHANGE => hear(Event::Screens),
        WM_CLOSE | WM_DESTROY => {
            ENDS.store(true, Relaxed);
            return LRESULT(0);
        }
        _ if m == tray::quit_message() => {
            ENDS.store(true, Relaxed);
            return LRESULT(0);
        }
        _ if m == message() => {
            hear(Event::Settings);
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, m, w, l) }
}

unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    hear(Event::Windows);
}

// --- The program ---

/// `--island`.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    // One for each user. Windows lets go of it when the program ends.
    let one = unsafe { CreateMutexW(None, false, PCWSTR(tray::name("Island runs").as_ptr())) };
    if one.is_err() || unsafe { windows::Win32::Foundation::GetLastError() } == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let window = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let own = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: own, lpszClassName: w!("WindowsToolboxIsland"), ..Default::default() };
        RegisterClassW(&class);
        let ways = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        CreateWindowExW(ways, class.lpszClassName, w!("Power Explorer Island"), WS_POPUP, 0, 0, 1, 1, None, None, Some(own), None)?
    };
    WINDOW.store(window.0 as isize, Relaxed);
    unsafe {
        let _ = SetPropW(window, PCWSTR(tray::name(MARK).as_ptr()), Some(HANDLE(1 as _)));
        for m in [WM_COPYDATA, message(), tray::quit_message()] {
            let _ = ChangeWindowMessageFilterEx(window, m, MSGFLT_ALLOW, None);
        }
        // What may bring another window under the pill, or take it away.
        for event in [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MINIMIZEEND] {
            SetWinEventHook(event, event, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
    }
    Gate::open(window);
    i18n::set(Prefs::load().language);
    let mut program = Program::new(window);
    let mut m = MSG::default();
    while !ENDS.load(Relaxed) {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        match program.turn() {
            // As often as the screen shows a new picture.
            Pace::Moves => {
                let _ = unsafe { DwmFlush() };
            }
            Pace::After(time) => {
                let wait = time.as_millis().clamp(1, 1000) as u32;
                unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            }
        }
    }
    program.facts.save();
    alarm(false);
    let _ = unsafe { DestroyWindow(window) };
    Ok(())
}

struct Program {
    window: HWND,
    facts: Facts,
    face: Face,
    settings: Settings,
    watch: Watch,
    sheet: Sheet,
    screens: Vec<Screen>,
    spot: Spot,
    looked: Instant,
    /// When it last looked for the program that tells of the downloads, and when it last found it.
    asked: Instant,
    met: Instant,
    /// The work on archives of each window. The main one is 0.
    packs: Vec<(u32, super::Packs)>,
    /// What the figures were when they were last drawn.
    figures: String,
    draws: Option<Instant>,
    /// The mouse is on the Island since then, or off it.
    on: Option<Instant>,
    off: Option<Instant>,
    /// It was closed by a click, and opens again only once the mouse has left.
    spent: bool,
    held: bool,
    /// Where the mouse went down, and how far from it the middle of the pill was, in points. While it is
    /// pulled the pill comes to lie below the mouse.
    grip: Option<(POINT, Vec2)>,
    /// When it last came nearer to the mouse.
    drawn: Instant,
    /// Left open for a finger until then.
    touched: Option<Instant>,
    rings: Option<Instant>,
    showing: bool,
    film: crate::media::tile::Watched,
    /// Where it stands when no film is in the way.
    home: Spot,
    over_film: bool,
}

/// The mouse has to rest for so long before the Island opens, so that one that only passes does not
/// open it. The line lies where other windows have their title.
const DWELL: Duration = Duration::from_millis(170);
const DWELL_LINE: Duration = Duration::from_millis(330);
/// It closes when the mouse has been away for so long.
const AWAY: Duration = Duration::from_millis(420);

impl Program {
    fn new(window: HWND) -> Self {
        let now = Instant::now();
        let watch = media::watch(|song| {
            *SONG.lock().unwrap_or_else(|e| e.into_inner()) = Some(song);
            let window = HWND(WINDOW.load(Relaxed) as _);
            let _ = unsafe { PostMessageW(Some(window), WAKE, WPARAM(0), LPARAM(0)) };
        });
        let settings = Settings::load();
        let screens = Screen::all();
        let home = place::spot(&settings, &screens);
        let mut program = Self {
            window,
            facts: Facts { above: settings.above, ..Facts::load() },
            face: Face::new(),
            settings,
            watch,
            sheet: Sheet::default(),
            spot: home,
            screens,
            looked: now,
            asked: now,
            met: now,
            packs: Vec::new(),
            figures: String::new(),
            draws: Some(now),
            on: None,
            off: None,
            spent: false,
            held: false,
            grip: None,
            drawn: now,
            touched: None,
            rings: None,
            showing: false,
            film: Default::default(),
            home,
            over_film: false,
        };
        program.place();
        program.facts.set_charge(charge());
        program.look_under();
        program
    }

    /// Goes to where the settings have it, on the screens as they are.
    fn place(&mut self) {
        self.home = place::spot(&self.settings, &self.screens);
        self.spot = if self.over_film { place::over_film(&self.settings, &self.screens) } else { self.home };
        let Spot { stage, stand, screen, .. } = self.spot;
        STAGE_AT.set((stage.0, stage.1, screen.scale));
        STAND.set(Some(stand));
        self.face.set_scale(screen.scale);
        self.face.stand(stand);
    }

    fn look_under(&mut self) {
        self.facts.around = around(self.window, self.home.under, &self.home.screen);
        // Away from the edges it hides no title and no tabs, and it was put there on purpose.
        self.facts.around.covered &= self.home.stand.edge.is_some();
        if self.over_film != self.facts.over_film() && !MOVES.get() {
            self.over_film = !self.over_film;
            self.place();
        }
    }

    /// Takes in what happened and draws when something is to be seen of it. Returns when to come again.
    fn turn(&mut self) -> Pace {
        let now = Instant::now();
        let mut events = Vec::new();
        let mut dirty = false;
        if let Some(song) = SONG.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.facts.set_song(song);
            dirty = true;
        }
        for event in HEARD.take() {
            dirty |= self.take(event, &mut events);
        }
        if now.duration_since(self.looked) >= Duration::from_secs(1) {
            self.look_around();
        }
        dirty |= MOVES.get() && self.pull();
        dirty |= self.mind_program(now);
        let before = self.facts.form();
        self.open_or_close(now);
        if self.on.is_some()
            && let Some((_, since)) = &mut self.facts.news
        {
            // It is being read.
            *since = now;
        }
        let ends = self.facts.pass();
        self.mind_alarm(now);
        let form = self.facts.form();
        SEEN.set(form != Form::Gone && !(form == Form::Line && self.facts.over_film()));
        let figures = self.figures(form);
        if figures != self.figures {
            self.figures = figures;
            dirty = true;
        }
        dirty |= form != before || ends == Some(Duration::ZERO);

        // A film of our own player moves in the place of its cover.
        let film = self.facts.song.as_ref().filter(|s| s.own == Some("video") && self.face.shows_cover());
        let watches = film.is_some_and(|s| s.playing);
        if let Some(song) = film
            && let Some(picture) = self.film.look(&song.title, song.length)
        {
            self.face.take_film(&song.title, picture);
            dirty = true;
        }

        let mut pace = Pace::After(Duration::from_secs(1));
        if dirty || self.draws.is_some_and(|at| at <= now) {
            let (done, next) = self.face.frame(&self.facts, events);
            HAND.set(self.face.hand);
            self.show();
            self.draws = match next {
                Pace::Moves => Some(now),
                Pace::After(t) if t < Duration::from_secs(1) => Some(now + t),
                // Nothing to draw until something changes.
                Pace::After(_) => None,
            };
            if !done.is_empty() {
                done.into_iter().for_each(|d| self.perform(d));
                self.draws = Some(now);
            }
        }
        if let Some(at) = self.draws {
            pace = if at <= now { Pace::Moves } else { Pace::After(at - now) };
        }
        if MOVES.get() && self.grip.is_some_and(|(_, from)| from != Vec2::ZERO) {
            pace = Pace::Moves;
        }
        if let Pace::After(time) = pace {
            let mut time = ends.map_or(time, |e| e.min(time));
            // Or when the mouse has waited for long enough.
            if self.on.is_some() || self.off.is_some() {
                time = time.min(Duration::from_millis(40));
            }
            if watches {
                time = time.min(crate::media::tile::EVERY / 2);
            }
            pace = Pace::After(time);
        }
        pace
    }

    /// Whether it is to be drawn again. What the mouse does goes on to the picture.
    fn take(&mut self, event: Event, events: &mut Vec<egui::Event>) -> bool {
        let now = Instant::now();
        match event {
            Event::Moved(_) if self.pull() => true,
            Event::Moved(at) => {
                if self.face.holds(at) || self.held {
                    self.on.get_or_insert(now);
                    self.off = None;
                } else {
                    self.leave(now);
                }
                events.push(egui::Event::PointerMoved(at));
                // A pill looks the same under the mouse.
                self.facts.open || self.facts.news.is_some()
            }
            Event::Left => {
                if !self.held {
                    self.leave(now);
                }
                events.push(egui::Event::PointerGone);
                self.facts.open || self.facts.news.is_some()
            }
            Event::Touched => {
                self.touched = Some(now + Duration::from_secs(6));
                false
            }
            Event::Pressed(at, down) => {
                self.held = down;
                if !down && self.let_go() {
                    return true;
                }
                self.grip = (down && self.face.holds(at)).then(|| (MOUSE.get(), place::away(&self.spot, MOUSE.get())));
                let form = self.facts.form();
                let song = matches!(self.facts.news, Some((News::Song | News::Kept(_), _)));
                if !down && self.face.holds(at) && (matches!(form, Form::Rest | Form::Line) || form == Form::Peek && song) {
                    self.open();
                    return true;
                }
                events.push(egui::Event::PointerMoved(at));
                events.push(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: down, modifiers: Default::default() });
                if !down && !self.face.holds(at) {
                    self.leave(now);
                }
                true
            }
            Event::Wheel(by) => {
                // A program for tests leaves the sound of the computer alone.
                let level = if SILENT.load(Relaxed) { Some((0.6, false)) } else { device::audio::nudge(by * 0.02) };
                let Some((level, muted)) = level else { return false };
                if self.facts.open {
                    self.face.show_level(level, muted);
                } else {
                    if matches!(self.facts.news, Some((News::Volume(..), _))) {
                        self.facts.news = None;
                    }
                    self.facts.tell(News::Volume(level, muted));
                }
                true
            }
            Event::Told(told) => {
                match told {
                    Told::Loads(loads) => self.facts.loads = loads,
                    Told::Packs(window, packs) => {
                        match self.packs.iter_mut().find(|(w, _)| *w == window) {
                            Some(known) => known.1 = packs,
                            None => self.packs.push((window, packs)),
                        }
                        self.packs.retain(|(_, p)| p.count > 0);
                        self.facts.packs = all_packs(&self.packs);
                    }
                    Told::Packed(what, name, file) => self.facts.tell(News::Packed(what, name, file)),
                    Told::Finished(name, file, files) => self.facts.tell(News::Finished(name, file, files)),
                    Told::Failed(name, files) => self.facts.tell(News::Failed(name, files)),
                }
                true
            }
            Event::Dragged(what) => {
                let new = what.map(|(what, over)| Dragged { what, over });
                let new = new.filter(|d| !d.what.is_empty());
                let other = new != self.facts.dragged;
                self.facts.dragged = new;
                other
            }
            Event::Dropped(thing, target) => {
                self.dropped(thing, target);
                true
            }
            Event::Power => {
                self.facts.set_charge(charge());
                true
            }
            Event::Screens => {
                self.screens = Screen::all();
                self.place();
                self.look_around();
                true
            }
            Event::Windows => {
                self.look_around();
                false
            }
            Event::Settings => {
                self.settings = Settings::load();
                self.facts.above = self.settings.above;
                self.place();
                i18n::set(Prefs::load().language);
                self.face.dress();
                true
            }
        }
    }

    /// Goes with the mouse, over all screens. False while it is not pulled.
    fn pull(&mut self) -> bool {
        let now = Instant::now();
        let Some((from, away)) = self.grip.filter(|_| self.held) else { return false };
        let mouse = MOUSE.get();
        if !MOVES.get() {
            // A click may tremble a little, and what lies in the open Island is pulled for itself.
            let by = vec2((mouse.x - from.x) as f32, (mouse.y - from.y) as f32).length();
            if by < 8.0 * self.spot.screen.scale || self.face.is_pulled_in() || gives() {
                return false;
            }
            MOVES.set(true);
            // It goes with the mouse, also over a film.
            self.over_film = false;
            HEARD.with_borrow_mut(|all| all.insert(0, Event::Left));
            // The open one would be in the way of where it is to go.
            self.facts.open = false;
            self.drawn = now;
        }
        // Held at its lower end, the pill could not follow the mouse to every place.
        let left = away * (-now.duration_since(self.drawn).as_secs_f32() / 0.05).exp();
        let left = if left.length() < 0.5 { Vec2::ZERO } else { left };
        self.drawn = now;
        self.grip = Some((from, left));
        self.settings = place::pulled(&self.settings, &self.screens, mouse, left);
        self.place();
        true
    }

    /// The end of it: the place is remembered. False when it was only a click.
    fn let_go(&mut self) -> bool {
        self.grip = None;
        if !MOVES.replace(false) {
            return false;
        }
        let Settings { aside, down, screen, .. } = self.settings;
        Settings { aside, down, screen, ..Settings::load() }.keep();
        self.look_around();
        // It does not open under the mouse that has just put it there.
        self.spent = true;
        true
    }

    fn leave(&mut self, now: Instant) {
        self.on = None;
        self.spent = false;
        if self.facts.open {
            self.off.get_or_insert(now);
        } else {
            self.off = None;
        }
    }

    fn open(&mut self) {
        self.facts.open = true;
        // What was shown is there in full now.
        if matches!(self.facts.news, Some((News::Song | News::Kept(_) | News::Volume(..), _))) {
            self.facts.next_news();
        }
    }

    fn close(&mut self) {
        self.facts.open = false;
        self.spent = self.on.is_some();
        self.off = None;
    }

    fn open_or_close(&mut self, now: Instant) {
        if self.facts.open {
            // A finger opens it without staying on it.
            if self.on.is_none() {
                self.off.get_or_insert(now);
            }
            let waits = self.held || self.touched.is_some_and(|t| t > now);
            if !waits && self.off.is_some_and(|t| now.duration_since(t) >= AWAY) {
                self.close();
            }
            return;
        }
        // Over a film the mouse is pushed aside to the edge of the screen, and not to open anything.
        if self.settings.by_click || self.spent || self.held || self.facts.over_film() {
            return;
        }
        let dwell = match self.facts.form() {
            Form::Rest => DWELL,
            Form::Line => DWELL_LINE,
            _ => return,
        };
        if self.on.is_some_and(|t| now.duration_since(t) >= dwell) {
            self.open();
        }
    }

    fn call_packs(&self, call: Call) {
        for (window, _) in &self.packs {
            match call {
                _ if *window != 0 => drop(beside::call(*window, call)),
                Call::Pause => ask(Ask::PauseArchives),
                _ => ask(Ask::GoOnArchives),
            }
        }
    }

    /// Lets go of the downloads when the program that told of them has ended, as nobody would say when
    /// they are gone. Whether it did.
    fn mind_program(&mut self, now: Instant) -> bool {
        // An Island for pictures and tests has no program.
        if self.facts.loads.is_empty() && self.packs.is_empty() || SILENT.load(Relaxed) {
            self.met = now;
            return false;
        }
        let before = self.packs.len();
        if now.duration_since(self.asked) >= Duration::from_secs(1) {
            self.asked = now;
            if tray::find_marked("Window").is_some() {
                self.met = now;
            }
            self.packs.retain(|(window, _)| *window == 0 || beside::is_there(*window));
        }
        if self.facts.loads.is_empty() && self.packs.iter().all(|(window, _)| *window != 0) {
            self.met = now;
        }
        // It may just be starting anew.
        let gone = now.duration_since(self.met) > Duration::from_secs(4);
        if gone {
            self.facts.loads = Loads::default();
            self.packs.retain(|(window, _)| *window != 0);
        }
        let changed = gone || self.packs.len() != before;
        if changed {
            self.facts.packs = all_packs(&self.packs);
        }
        changed
    }

    fn look_around(&mut self) {
        self.looked = Instant::now();
        self.look_under();
        if self.facts.around.buried && self.showing {
            rise(self.window);
        }
        if self.facts.form() == Form::Gone {
            self.facts.open = false;
        }
        let charge = charge();
        if charge != self.facts.charge {
            self.facts.set_charge(charge);
        }
    }

    /// All that is drawn and changes by itself, as a text to compare.
    fn figures(&self, form: Form) -> String {
        if form == Form::Gone {
            return String::new();
        }
        let f = &self.facts;
        let time = f.timer.as_ref().filter(|t| t.runs()).map_or(-1.0, |t| if form == Form::Line { (t.share() * 90.0).ceil() as f64 } else { t.left().ceil() });
        // Points of its bar, which is all that moves when nothing dances.
        let song = f.song.as_ref().filter(|_| matches!(form, Form::Line | Form::Open)).and_then(Song::share).map_or(-1, |s| (s * 300.0) as i32);
        format!("{form:?} {:?} {:?} {time} {song} {}", f.acts(), f.charge, face::time_now())
    }

    fn mind_alarm(&mut self, now: Instant) {
        let up = matches!(self.facts.news, Some((News::TimeUp, _)));
        match self.rings {
            None if up => {
                self.rings = Some(now);
                alarm(true);
            }
            // It does not go on for ever in an empty room.
            Some(since) if up && now.duration_since(since) > Duration::from_secs(60) => alarm(false),
            Some(_) if !up => {
                self.rings = None;
                alarm(false);
            }
            _ => {}
        }
    }

    fn dropped(&mut self, thing: Thing, target: Target) {
        self.on = None;
        match (thing, target) {
            (Thing::Files(files), Target::Keep) => {
                let before = self.facts.kept.len();
                for file in files {
                    if !self.facts.kept.contains(&file) {
                        self.facts.kept.push(file);
                    }
                }
                self.facts.save();
                self.facts.tell(News::Kept(self.facts.kept.len() - before));
            }
            (Thing::Files(files), Target::Play) => ask(Ask::Play(files.iter().map(|f| f.to_string_lossy().into_owned()).collect())),
            (Thing::Link(link), Target::Play) => ask(Ask::Play(vec![link])),
            (Thing::Files(files), Target::Download) => {
                files.iter().for_each(|f| ask(Ask::Download(Handed { link: f.to_string_lossy().into_owned(), ..Handed::default() })));
            }
            (Thing::Link(link), _) => ask(Ask::Download(Handed { link, ..Handed::default() })),
        }
    }

    fn perform(&mut self, what: Do) {
        match what {
            Do::Song(press) => {
                // Shown at once. The program that plays says soon how it is.
                if let Some(song) = &mut self.facts.song {
                    match press {
                        Press::Play => {
                            (song.at, song.read) = (song.now(), Instant::now());
                            song.playing = !song.playing;
                            self.facts.rested = Some(Instant::now());
                        }
                        Press::To(second) => (song.at, song.read) = (second, Instant::now()),
                        _ => {}
                    }
                }
                self.watch.press(press);
            }
            // Only small windows work on something.
            Do::Page("archives") if self.packs.first().is_some_and(|(window, _)| *window != 0) => {
                self.close();
                beside::call(self.packs[0].0, Call::Show);
            }
            Do::Page(word) => {
                self.close();
                ask(Ask::Open(word.into()));
            }
            Do::PauseLoads => ask(Ask::PauseAll),
            Do::GoOnLoads => ask(Ask::GoOnAll),
            Do::PausePacks => self.call_packs(Call::Pause),
            Do::GoOnPacks => self.call_packs(Call::GoOn),
            Do::Time(seconds) => self.set_timer(Some(Timer::new(seconds))),
            Do::StopTime => self.set_timer(None),
            Do::ToggleTime => {
                let timer = self.facts.timer.clone().map(|mut t| {
                    t.toggle();
                    t
                });
                self.set_timer(timer);
            }
            Do::MoreTime(seconds) => {
                let timer = self.facts.timer.clone().map(|mut t| {
                    t.more(seconds);
                    t
                });
                self.set_timer(timer);
            }
            Do::Take(files) => self.give(files),
            Do::ClearKept => {
                self.facts.kept.clear();
                self.facts.save();
            }
            Do::Search => {
                self.close();
                std::thread::spawn(|| {
                    if bar::Settings::load().on {
                        bar::start();
                        bar::open();
                    } else {
                        hand(&Ask::Open("search".into()));
                    }
                });
            }
            Do::Show(path) => {
                self.close();
                std::thread::spawn(move || {
                    let text = path.to_string_lossy();
                    crate::explorer::reveal(&text)
                });
            }
            Do::Dismiss => self.facts.next_news(),
        }
    }

    fn set_timer(&mut self, timer: Option<Timer>) {
        self.facts.timer = timer;
        self.facts.save();
    }

    /// Files that some program took are no longer kept here.
    fn give(&mut self, files: Vec<PathBuf>) {
        let there: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
        GIVES.set(true);
        let _ = unsafe { ReleaseCapture() };
        let taken = give(self.window, &there);
        GIVES.set(false);
        self.held = false;
        self.on = None;
        // Those that are gone from the drive cannot be given.
        self.facts.kept.retain(|k| !files.contains(k) || !taken && there.contains(k));
        self.facts.save();
        // The button was let go elsewhere.
        hear(Event::Pressed(pos2(-1.0, -1.0), false));
        hear(Event::Left);
    }

    /// Gives Windows the new picture.
    fn show(&mut self) {
        let canvas = &self.face.canvas;
        let seen = (self.face.shown * 255.0).round() as u8;
        if seen == 0 {
            if std::mem::take(&mut self.showing) {
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            return;
        }
        let Some(from) = self.sheet.fill(canvas) else { return };
        let (left, top, _) = STAGE_AT.get();
        let place = POINT { x: left + canvas.origin[0], y: top + canvas.origin[1] };
        let size = SIZE { cx: canvas.width as i32, cy: canvas.height as i32 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: seen, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            let _ = UpdateLayeredWindow(self.window, None, Some(&place), Some(&size), Some(from), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            if !std::mem::replace(&mut self.showing, true) {
                let _ = SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
    }
}

/// Puts it before all others again. Now and then Windows leaves a window behind ordinary ones though it is marked to be
/// always on top. Asked for the same once more, it may see nothing to do, so the mark is taken away first.
fn rise(window: HWND) {
    for place in [HWND_NOTOPMOST, HWND_TOPMOST] {
        let _ = unsafe { SetWindowPos(window, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

/// Hands it to the main window, or starts it, without waiting for it here.
fn ask(what: Ask) {
    std::thread::spawn(move || hand(&what));
}

fn hand(what: &Ask) {
    if tray::hand_over(what) {
        return;
    }
    let words: Vec<&str> = match what {
        Ask::Open(word) => vec!["--open", word],
        Ask::Play(what) => what.iter().map(String::as_str).collect(),
        Ask::Download(what) => vec!["--download", &what.link],
        _ => return,
    };
    let _ = things::own(&words);
}

fn alarm(on: bool) {
    if SILENT.load(Relaxed) {
        return;
    }
    unsafe {
        if !on {
            let _ = PlaySoundW(None, None, SND_FLAGS(0));
            return;
        }
        let file = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Media\Alarm01.wav";
        let own = std::path::Path::new(&file).is_file();
        let name = win::wide(if own { &file } else { "SystemExclamation" });
        let _ = PlaySoundW(PCWSTR(name.as_ptr()), None, if own { SND_FILENAME } else { SND_ALIAS } | SND_ASYNC | SND_LOOP | SND_NODEFAULT);
    }
}

fn charge() -> Charge {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return Charge::default();
    }
    // 128: there is no battery. 255: nobody knows.
    let there = status.BatteryFlag & 128 == 0 && status.BatteryLifePercent <= 100;
    Charge { percent: there.then_some(status.BatteryLifePercent), plugged: status.ACLineStatus == 1 }
}

/// Whether a window has the whole screen, taskbar and all. One that is only as large as it goes may reach as far, where
/// no taskbar is, but it still has its frame. A film that was started from such a window has none, though Windows still
/// calls it that.
fn fills(at: RECT, screen: RECT, zoomed: bool, style: u32) -> bool {
    let whole = at.left <= screen.left && at.top <= screen.top && at.right >= screen.right && at.bottom >= screen.bottom;
    whole && (!zoomed || style & (WS_CAPTION | WS_THICKFRAME).0 == 0)
}

/// What lies under the pill: the first window from the front that reaches there.
fn around(own: HWND, under: RECT, on: &Screen) -> Around {
    let screen = on.whole;
    struct Look {
        own: HWND,
        under: RECT,
        screen: RECT,
        found: Around,
        /// Its own window was met already, so all that follow lie behind it.
        passed: bool,
    }
    unsafe extern "system" fn one(window: HWND, look: LPARAM) -> BOOL {
        let look = unsafe { &mut *(look.0 as *mut Look) };
        unsafe {
            if window == look.own {
                look.passed = true;
                return true.into();
            }
            if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
                return true.into();
            }
            // Pictures that other programs lay over everything, and helpers.
            let ways = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            if ways & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 != 0 {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let mut at = RECT::default();
            let got = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut at).cast(), size_of::<RECT>() as u32);
            if cloaked != 0 || got.is_err() {
                return true.into();
            }
            let (u, s) = (look.under, look.screen);
            if at.left >= u.right || at.right <= u.left || at.top >= u.bottom || at.bottom <= u.top {
                return true.into();
            }
            let mut class = [0u16; 32];
            let len = GetClassNameW(window, &mut class) as usize;
            // The desktop itself, and the taskbar.
            if ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&String::from_utf16_lossy(&class[..len]).as_str()) {
                return true.into();
            }
            let full = fills(at, s, IsZoomed(window).as_bool(), GetWindowLongPtrW(window, GWL_STYLE) as u32);
            let buried = !look.passed && ways & WS_EX_TOPMOST.0 == 0;
            look.found = Around { covered: true, full, taken: false, buried };
        }
        false.into()
    }
    let mut look = Look { own, under, screen, found: Around::default(), passed: false };
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&raw mut look as isize));
        // A game may take the main screen without a window that says so. Another screen stays free.
        if on.key == 0 && let Ok(state) = SHQueryUserNotificationState() {
            look.found.taken = state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE;
        }
    }
    look.found
}

/// A picture in the form that Windows takes.
#[derive(Default)]
struct Sheet {
    dc: HDC,
    bitmap: HBITMAP,
    bits: usize,
    width: usize,
    height: usize,
}

impl Sheet {
    fn fill(&mut self, canvas: &super::paint::Canvas) -> Option<HDC> {
        if canvas.width > self.width || canvas.height > self.height {
            self.free();
            let (width, height) = (canvas.width.max(self.width).next_multiple_of(64), canvas.height.max(self.height).next_multiple_of(64));
            let about = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    // From the top.
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            unsafe {
                let mut bits = std::ptr::null_mut();
                self.dc = CreateCompatibleDC(None);
                self.bitmap = CreateDIBSection(Some(self.dc), &about, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
                SelectObject(self.dc, self.bitmap.into());
                (self.bits, self.width, self.height) = (bits as usize, width, height);
            }
        }
        let bits = unsafe { std::slice::from_raw_parts_mut(self.bits as *mut u32, self.width * self.height) };
        for (to, from) in bits.chunks_exact_mut(self.width).zip(canvas.pixels.chunks_exact(canvas.width)) {
            to[..canvas.width].copy_from_slice(from);
        }
        Some(self.dc)
    }

    fn free(&mut self) {
        if !self.dc.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.free();
    }
}

// --- Pictures of itself ---

/// Every shape with made-up things in it.
pub(super) fn made_up() -> Vec<(&'static str, Facts)> {
    use eframe::egui::{Color32, ColorImage};
    let cover = |a: Color32, b: Color32| {
        let one = |i: usize| {
            let (x, y) = ((i % 200) as f32 / 200.0, (i / 200) as f32 / 200.0);
            let sun = ((x - 0.68).powi(2) + (y - 0.36).powi(2)).sqrt() < 0.17;
            let hill = y > 0.72 + 0.10 * (x * 7.0).sin();
            if hill { crate::ui::mix(a, Color32::BLACK, 0.55) } else if sun { Color32::from_rgb(255, 236, 200) } else { crate::ui::mix(a, b, y) }
        };
        std::sync::Arc::new(ColorImage::new([200, 200], (0..200 * 200).map(one).collect()))
    };
    let song = |title: &str, artist: &str, playing, colours: (Color32, Color32)| {
        let cover = cover(colours.0, colours.1);
        Song {
            others: 0,
            own: Some("music"),
            title: title.into(),
            artist: artist.into(),
            playing,
            at: 83.0,
            length: 247.0,
            read: Instant::now(),
            tint: super::state::tint_of(&cover),
            cover: Some(cover),
            next: true,
            back: true,
            seek: true,
        }
    };
    let warm = (Color32::from_rgb(214, 74, 98), Color32::from_rgb(250, 150, 90));
    let cold = (Color32::from_rgb(40, 90, 190), Color32::from_rgb(120, 190, 235));
    let english = || song("Evening by the Sea", "The Lighthouse Trio", true, warm);
    let farsi = || song("شب‌های روشن", "گروه مهتاب", true, cold);
    let arabic = || song("أمسية على البحر", "ثلاثي المنارة", true, cold);
    // The page shows them, too, in the language of the user.
    let ours = || match i18n::chosen() {
        Language::Farsi => farsi(),
        Language::Arabic => arabic(),
        _ => english(),
    };
    let other = || if i18n::rtl() { ours() } else { song("Paper Boats", "North Harbour", true, cold) };
    let loads = super::Loads { running: 1, paused: 0, down: 8_600_000, share: Some(0.62), left: Some(145), name: "Holiday film 2160p.mkv".into(), ..Default::default() };
    let each = [("Holiday film 2160p.mkv", 8_600_000, 0.62), ("Garden video.mp4", 3_100_000, 0.18), ("Music collection.zip", 1_900_000, 0.87), ("Photos of the lake.zip", 640_000, 0.41), ("Travel plans.pdf", 90_000, 0.05), ("Old letters.zip", 210_000, 0.7), ("Lecture 4.mp4", 1_200_000, 0.33)];
    let many = |n: usize| {
        let each: Vec<_> = each.iter().take(n).map(|(name, down, share)| super::Load { name: (*name).into(), down: *down, share: Some(*share), ..Default::default() }).collect();
        super::Loads { running: n, down: each.iter().map(|l| l.down).sum(), share: Some(0.47), left: Some(512), each, ..loads.clone() }
    };
    let packs = super::Packs { count: 2, paused: false, what: "Unpacking".into(), name: "Holiday photos.rar".into(), share: 0.38, speed: Some(94_000_000), left: Some(21) };
    let charge = Charge { percent: Some(76), plugged: false };
    let kept: Vec<PathBuf> = ["Monthly report.pdf", "Holiday photos", "notes on holiday plans.txt"].iter().map(PathBuf::from).collect();
    let drop = |what: &[Target], over| Some(Dragged { what: what.to_vec(), over });
    let base = || Facts { charge, ..Facts::default() };
    let told = |news: News| Facts { news: Some((news, Instant::now())), ..base() };
    vec![
        ("line", Facts { song: Some(ours()), around: Around { covered: true, ..Default::default() }, ..base() }),
        ("clock", base()),
        ("song", Facts { song: Some(ours()), ..base() }),
        ("song-loads", Facts { song: Some(other()), loads: loads.clone(), ..base() }),
        ("song-several", Facts { song: Some(ours()), loads: many(3), ..base() }),
        ("song-many", Facts { song: Some(ours()), loads: many(7), ..base() }),
        ("several", Facts { loads: many(3), ..base() }),
        ("many", Facts { loads: many(7), ..base() }),
        ("open-loads", Facts { loads: many(3), open: true, ..base() }),
        ("open-crowded", Facts { song: Some(ours()), loads: many(7), timer: Some(Timer::new(754.0)), kept: kept.clone(), open: true, ..base() }),
        ("loads-timer", Facts { loads: loads.clone(), timer: Some(Timer::new(754.0)), ..base() }),
        ("packs", Facts { packs: packs.clone(), ..base() }),
        ("song-packs", Facts { song: Some(ours()), packs: packs.clone(), ..base() }),
        ("peek-packed", told(News::Packed("Unpacked".into(), "Holiday photos.rar".into(), PathBuf::new()))),
        ("open-packs", Facts { packs: packs.clone(), open: true, ..base() }),
        ("timer", Facts { timer: Some(Timer::new(754.0)), ..base() }),
        ("kept", Facts { kept: kept.clone(), ..base() }),
        ("peek-song", Facts { song: Some(ours()), ..told(News::Song) }),
        ("peek-finished", told(News::Finished("Holiday film 2160p.mkv".into(), PathBuf::new(), 1))),
        ("peek-failed", told(News::Failed("Holiday film 2160p.mkv".into(), 1))),
        ("peek-group", told(News::Finished("a.friend".into(), PathBuf::new(), 214))),
        ("loads-looking", Facts { loads: super::Loads { down: 0, left: None, looking: true, ..loads.clone() }, ..base() }),
        ("open-looking", Facts { open: true, loads: super::Loads { down: 0, left: None, looking: true, ..loads.clone() }, ..base() }),
        ("loads-group", Facts { loads: super::Loads { running: 1, down: 3_100_000, share: Some(0.174), name: "a.friend".into(), each: vec![super::Load { name: "a.friend".into(), down: 3_100_000, share: Some(0.174), files: Some((37, 214)), ..Default::default() }], ..Default::default() }, ..base() }),
        ("open-group", Facts { open: true, loads: super::Loads { running: 1, down: 3_100_000, share: Some(0.174), name: "a.friend".into(), each: vec![super::Load { name: "a.friend".into(), down: 3_100_000, share: Some(0.174), files: Some((37, 214)), ..Default::default() }], ..Default::default() }, ..base() }),
        ("peek-charging", told(News::Plugged(76))),
        ("peek-low", told(News::Low(14))),
        ("peek-volume", told(News::Volume(0.62, false))),
        ("peek-time", told(News::TimeUp)),
        ("peek-kept", told(News::Kept(3))),
        ("open-song", Facts { song: Some(ours()), open: true, ..base() }),
        ("open-paused", Facts { song: Some(Song { playing: false, ..farsi() }), open: true, ..base() }),
        ("open-several", Facts { song: Some(Song { title: "『グランド・セフト・オートVI』トレーラー".into(), artist: "Rockstar Games 公式".into(), others: 1, ..farsi() }), open: true, ..base() }),
        ("open-all", Facts { song: Some(ours()), loads: loads.clone(), timer: Some(Timer::new(754.0)), kept, open: true, ..base() }),
        ("open-empty", Facts { open: true, ..base() }),
        ("open-times", Facts { open: true, ..base() }),
        ("drop-film", Facts { dragged: drop(&[Target::Play, Target::Keep], Some(Target::Play)), ..base() }),
        ("drop-torrent", Facts { dragged: drop(&[Target::Play, Target::Download, Target::Keep], Some(Target::Keep)), ..base() }),
    ]
}

/// One of them, for the page of the Island.
pub fn picture(name: &str, scale: f32) -> eframe::egui::ColorImage {
    crate::ui::keeping(|| {
        let facts = made_up().into_iter().find(|(n, _)| *n == name).map(|(_, f)| f).unwrap_or_default();
        still(&facts, scale, false).canvas.image()
    })
}

fn still(facts: &Facts, scale: f32, choosing: bool) -> Face {
    let mut face = Face::new();
    face.set_scale(scale);
    for _ in 0..3 {
        face.frame(facts, Vec::new());
        if choosing {
            face.choose_time();
        }
        face.settle();
    }
    face
}

/// `--island-tour folder [fa] [low|loose]`: saves a picture of every shape with made-up things in it, on a ground like
/// a wallpaper, without a window, at the lower edge or away from the edges if asked. Says how long each takes to paint.
pub fn tour(folder: &str, words: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    use eframe::egui::{Color32, ColorImage};
    i18n::set(Language::of_words(words));
    for (i, (name, facts)) in made_up().iter().enumerate() {
        let mut face = still(facts, 1.5, *name == "open-times");
        if let Some(edge) = words.iter().find_map(|w| [("low", Some(Edge::Bottom)), ("loose", None)].into_iter().find(|(name, _)| name == w)) {
            let top = if edge.1.is_some() { STAGE.y - face::TOP - face::REST } else { 60.0 };
            face.stand(Stand { top, floor: STAGE.y - face::TOP, edge: edge.1, ..Stand::default() });
            face.settle();
            face.frame(facts, Vec::new());
            face.settle();
        }
        let since = Instant::now();
        for _ in 0..20 {
            face.frame(facts, Vec::new());
        }
        println!("{name}: {:.2} ms, {} x {}", since.elapsed().as_secs_f32() * 50.0, face.canvas.width, face.canvas.height);
        let image = face.canvas.image();
        let [w, h] = image.resolution();
        let (wide, high) = (w + 80, h + 50);
        let ground = |x: usize, y: usize| {
            let t = (x as f32 / wide as f32 + y as f32 / high as f32) / 2.0;
            crate::ui::mix(Color32::from_rgb(72, 122, 178), Color32::from_rgb(226, 186, 190), t)
        };
        let pixels = (0..wide * high).map(|i| {
            let (x, y) = (i % wide, i / wide);
            let below = ground(x, y);
            if (40..40 + w).contains(&x) && y < h { below.blend(image.pixels()[y * w + x - 40]) } else { below }
        });
        crate::tour::write_png(&PathBuf::from(folder).join(format!("{i:02}-{name}.png")), &ColorImage::new([wide, high], pixels.collect()))?;
    }
    std::fs::write(PathBuf::from(folder).join("untranslated.txt"), i18n::missing().join("\n"))?;
    std::fs::write(PathBuf::from(folder).join("cut.txt"), i18n::cut().join("\n"))?;
    Ok(())
}
