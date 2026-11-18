//! The top bar, drawn by the program itself like in the Settings app of Windows 11: a way back, the
//! name, and the three window buttons on the same ground as the page. Windows still does the
//! moving, resizing and snapping, because it is told which part of the window is which.

use crate::i18n::tr;
use crate::{tray, ui};
use eframe::egui::{
    self, Color32, CornerRadius, Layout, Rect, Response, Sense, Ui, UiBuilder, Vec2, ViewportCommand, pos2, vec2,
};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CallWindowProcW, GWLP_WNDPROC, HC_ACTION, MSG, PM_REMOVE, SetWindowsHookExW, WH_GETMESSAGE, GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT,
    HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, SW_MAXIMIZE, SW_RESTORE, SetWindowLongPtrW,
    PostMessageW, ShowWindow, WM_APP, WM_KEYDOWN, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE,
    WM_NCMOUSEMOVE, WNDPROC,
};

pub const HEIGHT: f32 = 44.0;
const BUTTON: Vec2 = vec2(46.0, 36.0);
/// How far inside the window its edge can be grabbed.
const EDGE: f32 = 5.0;

/// Which part of the window is which, in pixels from its top left corner.
#[derive(Clone, Copy, Default)]
struct Areas {
    on: bool,
    /// Moves the window.
    drag: [i32; 4],
    /// The maximise button. Windows 11 shows its window layouts over it.
    zoom: [i32; 4],
    edge: i32,
}

thread_local! {
    static AREAS: Cell<Areas> = const { Cell::new(Areas { on: false, drag: [0; 4], zoom: [0; 4], edge: 0 }) };
    static BEFORE: Cell<WNDPROC> = const { Cell::new(None) };
    static OVER_ZOOM: Cell<bool> = const { Cell::new(false) };
    static WHOLE_SCREEN: Cell<bool> = const { Cell::new(false) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    /// The window that the keys to paste were pressed in.
    static PASTE: Cell<Option<isize>> = const { Cell::new(None) };
    static WAKE: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

const WORK: u32 = WM_APP + 72;

/// Does something on the thread of the window that takes its messages for a while, such as a menu of
/// Windows. While the window draws it could not, so it waits for its turn.
pub fn later(job: impl FnOnce() + 'static) {
    LATER.with_borrow_mut(|l| l.push(Box::new(job)));
    let _ = unsafe { PostMessageW(Some(HWND(WINDOW.get() as _)), WORK, WPARAM(0), LPARAM(0)) };
}

/// Takes over the questions that Windows asks about the window's frame.
pub fn take_over(window: isize, ctx: &egui::Context) {
    WAKE.set(Some(ctx.clone()));
    WINDOW.set(window);
    let own = answer as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    unsafe {
        let before = SetWindowLongPtrW(HWND(window as _), GWLP_WNDPROC, own as *const () as isize);
        BEFORE.set(std::mem::transmute::<isize, WNDPROC>(before));
        // The windows for new downloads are made by the library, and their keys are seen here.
        let _ = SetWindowsHookExW(WH_GETMESSAGE, Some(note_message), None, GetCurrentThreadId());
    }
}

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(done) = tray::answer(window, message, w, l).or_else(|| crate::explorer::menu::answer(message, w, l)) {
        return done;
    }
    if message == WORK {
        for job in LATER.take() {
            job();
        }
        return LRESULT(0);
    }
    let areas = AREAS.get();
    let on_zoom = w.0 == HTMAXBUTTON as usize;
    unsafe {
        match message {
            // A window that was maximised before would leave the place of the taskbar empty.
            WM_NCCALCSIZE if w.0 != 0 && WHOLE_SCREEN.get() => return LRESULT(0),
            WM_NCHITTEST if areas.on => {
                let mut at = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                let mut inside = RECT::default();
                let _ = ScreenToClient(window, &mut at);
                let _ = GetClientRect(window, &mut inside);
                let edge = if IsZoomed(window).as_bool() { 0 } else { areas.edge };
                if let Some(part) = part_at(&Areas { edge, ..areas }, (at.x, at.y), (inside.right, inside.bottom)) {
                    return LRESULT(part as isize);
                }
            }
            WM_NCMOUSEMOVE => {
                hover(on_zoom);
                if on_zoom {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: window,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            WM_KEYDOWN => note_key(w),
            WM_NCMOUSELEAVE | WM_MOUSEMOVE | WM_MOUSELEAVE => hover(false),
            // Windows would draw a button of its own here.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_zoom => return LRESULT(0),
            WM_NCLBUTTONUP if on_zoom => {
                let _ = ShowWindow(window, if IsZoomed(window).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                return LRESULT(0);
            }
            _ => {}
        }
        CallWindowProcW(BEFORE.get(), window, message, w, l)
    }
}

/// Hears of every key that is pressed in a window of this thread.
pub fn note_key(key: WPARAM) {
    note_key_in(WINDOW.get(), key);
}

unsafe extern "system" fn note_message(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && w.0 == PM_REMOVE.0 as usize {
            let message = &*(l.0 as *const MSG);
            if message.message == WM_KEYDOWN && message.hwnd.0 as isize != WINDOW.get() {
                note_key_in(message.hwnd.0 as isize, message.wParam);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

fn note_key_in(window: isize, key: WPARAM) {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
    if is_paste(key.0 as u16, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU)) {
        PASTE.set(Some(window));
    }
}

/// Ctrl+V, or Shift+Insert as in older programs. The key is the same in every keyboard language.
fn is_paste(key: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
    !alt && (key == b'V' as u16 && ctrl && !shift || key == VK_INSERT.0 && shift && !ctrl)
}

/// Whether the user pressed the keys to paste since the last question. The window library only knows
/// what was copied in this program. `first` for the main window, or else for one of the others.
pub fn wants_paste(first: bool) -> bool {
    let wanted = PASTE.get().is_some_and(|w| (w == WINDOW.get()) == first);
    if wanted {
        PASTE.set(None);
    }
    wanted
}

/// For the picture tour: Ctrl+V as it reaches the window, without touching the user's keyboard.
pub fn press_paste(down: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    unsafe {
        let mut keys = [0u8; 256];
        let _ = GetKeyboardState(&mut keys);
        keys[VK_CONTROL.0 as usize] = if down { 0x80 } else { 0 };
        let _ = SetKeyboardState(&keys);
        if down {
            let _ = PostMessageW(Some(HWND(WINDOW.get() as _)), WM_KEYDOWN, WPARAM(b'V' as usize), LPARAM(0x2F0001));
        }
    }
}

fn hover(on: bool) {
    if OVER_ZOOM.replace(on) != on {
        WAKE.with_borrow(|ctx| {
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }
}

fn part_at(areas: &Areas, (x, y): (i32, i32), (width, height): (i32, i32)) -> Option<u32> {
    let e = areas.edge;
    let (left, right, top, bottom) = (x < e, x >= width - e, y < e, y >= height - e);
    let within = |r: [i32; 4]| x >= r[0] && y >= r[1] && x < r[2] && y < r[3];
    Some(match () {
        _ if top && left => HTTOPLEFT,
        _ if top && right => HTTOPRIGHT,
        _ if bottom && left => HTBOTTOMLEFT,
        _ if bottom && right => HTBOTTOMRIGHT,
        _ if left => HTLEFT,
        _ if right => HTRIGHT,
        _ if top => HTTOP,
        _ if bottom => HTBOTTOM,
        _ if within(areas.zoom) => HTMAXBUTTON,
        _ if within(areas.drag) => HTCAPTION,
        _ => return None,
    })
}

/// While a page covers the whole screen, every point belongs to it.
pub fn hide() {
    WHOLE_SCREEN.set(true);
    AREAS.set(Areas::default());
}

/// What was pressed in the bar.
#[derive(Default)]
pub struct Pressed {
    pub back: bool,
    pub forward: bool,
}

/// What the program draws in the bar.
pub enum Part {
    /// Before the window buttons, from right to left.
    Extras,
    /// From the left of this room. The answer is where they end.
    Tabs(Rect),
}

/// A part of the bar measured from its left edge. The bar is laid out the same in every language,
/// like the title bars of Windows: the window buttons stay on the right in Farsi too.
fn from_left(rect: Rect, start: f32, width: f32) -> Rect {
    Rect::from_min_size(pos2(rect.left() + start, rect.top()), vec2(width, rect.height()))
}

/// Draws the bar: the ways back and forward, the tabs, and the extras before the window buttons.
pub fn show(ui: &mut Ui, [can_back, can_forward]: [bool; 2], mut add: impl FnMut(&mut Ui, Part) -> f32) -> Pressed {
    let p = ui::c();
    let ctx = ui.ctx().clone();
    // Everything stands on one line. The rest of the height is room above the page.
    let whole = ui.max_rect();
    let bar = whole.with_max_y(whole.top() + BUTTON.y);
    let (focused, maximized) = ctx.input(|i| (i.focused, i.viewport().maximized.unwrap_or(false)));
    let ink = if focused { p.ink } else { p.muted };

    let small_button = |ui: &mut Ui, at: f32, name: &str, symbol: char, enabled: bool| {
        let place = Rect::from_center_size(from_left(bar, at, 40.0).center(), vec2(40.0, 30.0));
        let response = button(ui, place, name, enabled);
        if enabled && response.hovered() {
            ui.painter().rect_filled(place, 4.0, p.subtle);
        }
        ui::glyph(ui, place.center(), symbol, 13.0, if enabled { ink } else { ui::mix(p.ground, p.ink, 0.36) });
        let response = if enabled { ui::tip(response, name) } else { response };
        response.clicked() && enabled
    };
    let back = small_button(ui, 6.0, "Back", '\u{E72B}', can_back);
    let forward = small_button(ui, 46.0, "Forward", '\u{E72A}', can_forward);
    let start = 92.0;

    let mut zoom = Rect::NOTHING;
    for (i, name) in ["Close", "Maximize", "Minimize"].into_iter().enumerate() {
        let column = from_left(bar, bar.width() - BUTTON.x * (i + 1) as f32, BUTTON.x);
        let place = Rect::from_min_size(column.min, BUTTON);
        let response = button(ui, place, name, true);
        let over = response.hovered() || (i == 1 && OVER_ZOOM.get());
        let (fill, line) = match i {
            0 if over => (Color32::from_rgb(0xC4, 0x2B, 0x1C), Color32::WHITE),
            _ if over => (p.subtle, ink),
            _ => (p.ground, ink),
        };
        ui.painter().rect_filled(place, CornerRadius::ZERO, fill);
        let symbol = match i {
            0 => '\u{E8BB}',
            1 if maximized => '\u{E923}',
            1 => '\u{E922}',
            _ => '\u{E921}',
        };
        ui::glyph(ui, place.center(), symbol, 10.0, line);
        match i {
            0 if response.clicked() => ctx.send_viewport_cmd(ViewportCommand::Close),
            // Reached by a screen reader. The mouse is answered above.
            1 if response.clicked() => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
            2 if response.clicked() => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            _ => {}
        }
        if i == 1 {
            zoom = place;
        }
    }

    let taken = BUTTON.x * 3.0 + 8.0;
    let room = from_left(bar, start, (bar.width() - start - taken).max(0.0));
    let used = ui
        .scope_builder(UiBuilder::new().max_rect(room).layout(Layout::right_to_left(egui::Align::Center)), |ui| {
            add(ui, Part::Extras);
        })
        .response
        .rect;
    // There is always a place to hold the window at.
    const HOLD: f32 = 46.0;
    let tabs = Rect::from_min_max(room.min, pos2((used.left() - HOLD).max(room.left()), whole.bottom()));
    let end = add(ui, Part::Tabs(tabs));

    // Everything between the tabs and the extras moves the window.
    let drag = Rect::from_min_max(pos2(end, bar.top()), pos2(used.left(), whole.bottom()));
    let scale = ctx.pixels_per_point();
    let pixels = |r: Rect| [r.left(), r.top(), r.right(), r.bottom()].map(|v| (v * scale).round() as i32);
    AREAS.set(Areas { on: true, drag: pixels(drag), zoom: pixels(zoom), edge: (EDGE * scale).round() as i32 });
    WHOLE_SCREEN.set(false);
    Pressed { back, forward }
}

fn button(ui: &mut Ui, place: Rect, name: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(place, ui.unique_id().with(name), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tr(name)));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_keys_to_paste() {
        let v = b'V' as u16;
        assert!(is_paste(v, true, false, false) && is_paste(VK_INSERT.0, false, true, false));
        assert!(!is_paste(v, false, false, false) && !is_paste(v, true, true, false) && !is_paste(v, true, false, true));
        assert!(!is_paste(VK_INSERT.0, false, false, false));
    }

    #[test]
    fn every_part_of_the_frame_answers() {
        let areas = Areas { on: true, drag: [50, 0, 800, 44], zoom: [900, 0, 946, 32], edge: 5 };
        let at = |x, y| part_at(&areas, (x, y), (1000, 700));
        assert_eq!(at(0, 0), Some(HTTOPLEFT));
        assert_eq!(at(999, 300), Some(HTRIGHT));
        assert_eq!(at(500, 2), Some(HTTOP));
        assert_eq!(at(500, 20), Some(HTCAPTION));
        assert_eq!(at(920, 20), Some(HTMAXBUTTON));
        // The way back, the other two buttons and the page belong to the program.
        for (x, y) in [(20, 20), (870, 20), (970, 20), (500, 300)] {
            assert_eq!(at(x, y), None);
        }
        // A maximised window has no edges to pull.
        let full = Areas { edge: 0, ..areas };
        assert_eq!(part_at(&full, (999, 0), (1000, 700)), None);
    }
}
