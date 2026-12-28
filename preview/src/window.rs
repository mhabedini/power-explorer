//! The window in the pane of Explorer. It hands the mouse and the keys to our program and paints what comes back.

use crate::helper::{COPIED, Helper, lock};
use crate::words::{held, to};
use crate::{Given, LIBRARY};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const CLASS_NAME: PCWSTR = w!("WindowsToolboxPreview");
/// Reads the next part of the file.
const READ: usize = 1;

/// What the window procedure needs, for as long as the window is there.
struct Inside {
    helper: RefCell<Option<Helper>>,
    file: RefCell<Option<Given>>,
    ground: Cell<Option<COLORREF>>,
    /// The first half of a letter that takes two.
    half: Cell<u16>,
    is_over: Cell<bool>,
}

pub struct Window {
    handle: HWND,
    inside: Rc<Inside>,
}

impl Drop for Window {
    fn drop(&mut self) {
        // The file first, as Windows may want to move or delete it now.
        self.inside.file.take();
        if let Some(helper) = self.inside.helper.take() {
            helper.end();
        }
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}

impl Window {
    pub fn new(parent: HWND, at: RECT, ground: Option<COLORREF>, file: Given) -> Result<Self> {
        let helper = Helper::get().map_err(|_| E_FAIL)?;
        let name = file.name.clone();
        let inside = Rc::new(Inside { helper: Some(helper).into(), file: Some(file).into(), ground: ground.into(), half: 0.into(), is_over: false.into() });
        let library = HINSTANCE(LIBRARY.load(Relaxed));
        let handle = unsafe {
            let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(answer), hInstance: library, lpszClassName: CLASS_NAME, ..Default::default() };
            // Known already the second time.
            RegisterClassW(&class);
            let (wide, high) = ((at.right - at.left).max(0), (at.bottom - at.top).max(0));
            let given = Rc::into_raw(inside.clone());
            CreateWindowExW(Default::default(), CLASS_NAME, w!(""), WS_CHILD | WS_VISIBLE, at.left, at.top, wide, high, Some(parent), None, Some(library), Some(given.cast())).inspect_err(|_| drop(Rc::from_raw(given)))?
        };
        if let Some(helper) = &*inside.helper.borrow() {
            helper.begin(handle, &name);
        }
        inside.tell_ground();
        inside.tell_size(handle);
        // Not from here, where nobody could close it yet.
        let _ = unsafe { PostMessageW(Some(handle), WM_TIMER, WPARAM(READ), LPARAM(0)) };
        Ok(Self { handle, inside })
    }

    pub fn handle(&self) -> HWND {
        self.handle
    }

    pub fn move_to(&self, parent: HWND) {
        let _ = unsafe { SetParent(self.handle, Some(parent)) };
    }

    pub fn lay(&self, at: RECT) {
        let _ = unsafe { MoveWindow(self.handle, at.left, at.top, (at.right - at.left).max(0), (at.bottom - at.top).max(0), true) };
    }

    pub fn set_ground(&self, colour: COLORREF) {
        self.inside.ground.set(Some(colour));
        self.inside.tell_ground();
        let _ = unsafe { InvalidateRect(Some(self.handle), None, false) };
    }

    /// Whether a key is for the file and not for Explorer.
    pub fn wants(&self, message: &MSG) -> bool {
        if message.hwnd != self.handle || !(WM_KEYFIRST..=WM_KEYLAST).contains(&message.message) {
            return false;
        }
        let is_typing = self.inside.helper.borrow().as_ref().is_some_and(|h| h.shown.is_typing.load(Relaxed));
        // Letters come from keys that were wanted.
        matches!(message.message, WM_CHAR | WM_KEYUP) || message.message == WM_KEYDOWN && is_ours(VIRTUAL_KEY(message.wParam.0 as u16), keys(), is_typing)
    }
}

fn is_ours(key: VIRTUAL_KEY, held: i32, is_typing: bool) -> bool {
    if held & held::ALT != 0 || matches!(key, VK_TAB) {
        return false;
    }
    let is_function = (VK_F1.0..=VK_F24.0).contains(&key.0) && key != VK_F3;
    if is_typing {
        return !is_function;
    }
    if held & held::CTRL != 0 {
        return matches!(key, VK_A | VK_C | VK_F | VK_0 | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_ADD | VK_SUBTRACT | VK_OEM_PLUS | VK_OEM_MINUS);
    }
    // What Explorer does with a file, or with itself.
    !is_function && !matches!(key, VK_DELETE | VK_BACK | VK_RETURN | VK_APPS)
}

fn keys() -> i32 {
    let is_down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
    [(VK_SHIFT, held::SHIFT), (VK_CONTROL, held::CTRL), (VK_MENU, held::ALT)].into_iter().filter(|k| is_down(k.0)).map(|k| k.1).sum()
}

impl Inside {
    fn say(&self, kind: u8, numbers: &[i32]) {
        if let Some(helper) = &*self.helper.borrow() {
            helper.say(kind, numbers, &[]);
        }
    }

    fn tell_size(&self, window: HWND) {
        let mut room = RECT::default();
        let _ = unsafe { GetClientRect(window, &mut room) };
        self.say(to::SIZE, &[room.right, room.bottom, unsafe { GetDpiForWindow(window) } as i32]);
    }

    fn tell_ground(&self) {
        if let Some(c) = self.ground.get() {
            self.say(to::GROUND, &[c.0 & 0xFF, c.0 >> 8 & 0xFF, c.0 >> 16 & 0xFF].map(|n| n as i32));
        }
    }

    /// A few parts of the file, and then again as soon as nothing else is to be done.
    fn read_on(&self, window: HWND) {
        const MOST_WAITING: usize = 24 << 20;
        const LONG: Duration = Duration::from_millis(12);
        let since = Instant::now();
        while since.elapsed() < LONG && self.helper.borrow().as_ref().is_some_and(|h| h.waiting() < MOST_WAITING) {
            // Taken out, as reading asks another process, and meanwhile Explorer may close all this.
            let Some(mut given) = self.file.take() else { return };
            let part = given.next();
            let helper = self.helper.borrow();
            let Some(helper) = &*helper else { return };
            match part {
                Ok(bytes) => helper.say(to::BYTES, &[], &bytes),
                Err(how) => {
                    helper.say(to::END, &[how], &[]);
                    let _ = unsafe { KillTimer(Some(window), READ) };
                    return;
                }
            }
            self.file.replace(Some(given));
        }
        unsafe { SetTimer(Some(window), READ, USER_TIMER_MINIMUM, None) };
    }

    /// The pointer, in points of the window.
    fn point(&self, window: HWND, l: LPARAM) -> [i32; 3] {
        if !self.is_over.replace(true) {
            let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut leave) };
        }
        [i32::from(l.0 as i16), i32::from((l.0 >> 16) as i16), keys()]
    }

    fn button(&self, window: HWND, l: LPARAM, button: i32, is_down: bool) {
        let [x, y, keys] = self.point(window, l);
        unsafe {
            if is_down {
                let _ = SetFocus(Some(window));
                SetCapture(window);
            } else {
                let _ = ReleaseCapture();
            }
        }
        self.say(to::BUTTON, &[x, y, keys, button, is_down.into()]);
    }

    fn letter(&self, unit: u16) {
        let first = self.half.replace(0);
        let letter = match unit {
            0xD800..0xDC00 => return self.half.set(unit),
            0xDC00..0xE000 => char::decode_utf16([first, unit]).next().and_then(std::result::Result::ok),
            _ => char::from_u32(unit.into()),
        };
        if let Some(letter) = letter.filter(|l| !l.is_control()) {
            self.say(to::LETTER, &[letter as i32]);
        }
    }

    fn paint(&self, window: HWND) {
        unsafe {
            let mut about = PAINTSTRUCT::default();
            let to_window = BeginPaint(window, &mut about);
            let mut room = RECT::default();
            let _ = GetClientRect(window, &mut room);
            let mut drawn = [0, 0];
            let mut is_fresh = false;
            if let Some(helper) = &*self.helper.borrow() {
                is_fresh = helper.shown.fresh.swap(false, Relaxed);
                let seen = lock(&helper.shown.seen);
                if !seen.points.is_empty() {
                    let [w, h] = seen.size;
                    let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
                    let head = BITMAPINFO { bmiHeader: head, ..Default::default() };
                    SetDIBitsToDevice(to_window, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, seen.points.as_ptr().cast(), &head, DIB_RGB_COLORS);
                    drawn = seen.size;
                }
            }
            // Beside it, while the window grows and the next picture is not there yet.
            let ground = CreateSolidBrush(self.ground.get().unwrap_or(COLORREF(GetSysColor(COLOR_WINDOW))));
            FillRect(to_window, &RECT { left: drawn[0], ..room }, ground);
            FillRect(to_window, &RECT { top: drawn[1], right: drawn[0], ..room }, ground);
            let _ = DeleteObject(ground.into());
            let _ = EndPaint(window, &about);
            if is_fresh {
                self.say(to::PAINTED, &[]);
            }
        }
    }

    fn put_in_clipboard(&self, window: HWND) {
        let text = self.helper.borrow().as_ref().and_then(|h| lock(&h.shown.copied).take());
        let Some(text) = text else { return };
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        const TEXT: u32 = 13;
        unsafe {
            if OpenClipboard(Some(window)).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            if let Ok(room) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
                let into = GlobalLock(room);
                if !into.is_null() {
                    std::ptr::copy_nonoverlapping(units.as_ptr(), into.cast(), units.len());
                    let _ = GlobalUnlock(room);
                    let _ = SetClipboardData(TEXT, Some(HANDLE(room.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let usual = || DefWindowProcW(window, message, w, l);
        if message == WM_NCCREATE {
            let made = &*(l.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(window, GWLP_USERDATA, made.lpCreateParams as isize);
            return usual();
        }
        let kept = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inside;
        if kept.is_null() {
            return usual();
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            drop(Rc::from_raw(kept));
            return usual();
        }
        // It may be closed while this is still at work.
        Rc::increment_strong_count(kept);
        let inside = Rc::from_raw(kept);
        match message {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => inside.paint(window),
            WM_SIZE | WM_DPICHANGED_AFTERPARENT => inside.tell_size(window),
            WM_TIMER if w.0 == READ => inside.read_on(window),
            COPIED => inside.put_in_clipboard(window),
            WM_MOUSEMOVE => inside.say(to::MOVE, &inside.point(window, l)),
            WM_MOUSELEAVE => {
                inside.is_over.set(false);
                inside.say(to::LEAVE, &[]);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => inside.button(window, l, 0, true),
            WM_LBUTTONUP => inside.button(window, l, 0, false),
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => inside.button(window, l, 1, true),
            WM_RBUTTONUP => inside.button(window, l, 1, false),
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => inside.button(window, l, 2, true),
            WM_MBUTTONUP => inside.button(window, l, 2, false),
            WM_MOUSEWHEEL => inside.say(to::WHEEL, &[0, i32::from((w.0 >> 16) as i16), keys()]),
            WM_MOUSEHWHEEL => inside.say(to::WHEEL, &[-i32::from((w.0 >> 16) as i16), 0, keys()]),
            WM_KEYDOWN | WM_KEYUP => inside.say(to::KEY, &[w.0 as i32, (message == WM_KEYDOWN).into(), (l.0 >> 30 & 1) as i32, keys()]),
            WM_CHAR => inside.letter(w.0 as u16),
            WM_SETFOCUS => inside.say(to::FOCUS, &[1]),
            WM_KILLFOCUS => inside.say(to::FOCUS, &[0]),
            WM_GETDLGCODE => return LRESULT((DLGC_WANTARROWS | DLGC_WANTCHARS) as isize),
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
                let number = inside.helper.borrow().as_ref().map_or(0, |h| h.shown.pointer.load(Relaxed));
                let number = u16::try_from(number).ok().filter(|n| *n != 0);
                if let Ok(pointer) = LoadCursorW(None, number.map_or(IDC_ARROW, |n| PCWSTR(n as usize as *const u16))) {
                    SetCursor(Some(pointer));
                }
                return LRESULT(1);
            }
            _ => return usual(),
        }
        LRESULT(0)
    }
}
