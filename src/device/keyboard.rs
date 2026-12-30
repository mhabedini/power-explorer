//! Sees every key by its position on the board, including the ones Windows normally keeps
//! for itself (Win, Alt+Tab, PrtSc), and holds them back while the test is on screen.

use eframe::egui;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_NUMLOCK, VK_PAUSE};
use windows::Win32::UI::Input::{RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RIDEV_REMOVE, RegisterRawInputDevices};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

#[derive(Clone, Copy, Debug)]
pub struct KeyEvent {
    /// Scan code, plus 0x100 for keys with the "extended" prefix.
    pub key: u16,
    pub vk: u16,
    pub down: bool,
    pub at: Instant,
}

#[derive(Default)]
struct Shared {
    events: Vec<KeyEvent>,
    /// Keys whose press we held back, so that we hold back the matching release too.
    /// Releasing a key Windows saw go down must get through, or it stays stuck.
    held_back: HashSet<u16>,
    ctx: Option<egui::Context>,
}

static CAPTURING: AtomicBool = AtomicBool::new(false);
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn shared() -> MutexGuard<'static, Option<Shared>> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct KeyHook {
    thread: u32,
}

impl KeyHook {
    pub fn install(ctx: egui::Context) -> Option<Self> {
        // The window library asks for raw keys, which nothing here reads. While a program has them and its window is in front,
        // Windows does not call its hook at all.
        if let Err(e) = raw_keys(RIDEV_REMOVE, HWND::default()) {
            eprintln!("raw keys: {e}");
        }
        *shared() = Some(Shared { ctx: Some(ctx), ..Default::default() });
        let (tx, rx) = channel();
        std::thread::spawn(move || unsafe {
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
            let Ok(hook) = hook else {
                let _ = tx.send(None);
                return;
            };
            let _ = tx.send(Some(GetCurrentThreadId()));
            // Windows delivers hook calls through this thread's message loop.
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(hook);
        });
        rx.recv().ok().flatten().map(|thread| Self { thread })
    }

    /// Capture only while our window has focus, so other programs keep their keyboard.
    pub fn capture(&self, on: bool) {
        CAPTURING.store(on, Relaxed);
    }

    pub fn take(&self) -> Vec<KeyEvent> {
        shared().as_mut().map(|s| std::mem::take(&mut s.events)).unwrap_or_default()
    }
}

/// Asks Windows for the raw input of the keyboard, or with `RIDEV_REMOVE` for no more of it. It counts for the whole program.
pub fn raw_keys(flags: RAWINPUTDEVICE_FLAGS, window: HWND) -> windows::core::Result<()> {
    let keyboard = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: flags, hwndTarget: window };
    unsafe { RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32) }
}

impl Drop for KeyHook {
    fn drop(&mut self) {
        CAPTURING.store(false, Relaxed);
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let key = position(info.scanCode, info.flags.contains(LLKHF_EXTENDED), info.vkCode as u16);
        if let Some(s) = shared().as_mut() {
            let capturing = CAPTURING.load(Relaxed);
            let hold = if down {
                capturing && {
                    s.held_back.insert(key);
                    true
                }
            } else {
                s.held_back.remove(&key)
            };
            if capturing || hold {
                s.events.push(KeyEvent { key, vk: info.vkCode as u16, down, at: Instant::now() });
                if let Some(ctx) = &s.ctx {
                    ctx.request_repaint();
                }
            }
            if hold {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Irons out the places where Windows reports an odd code for an ordinary key.
fn position(scan: u32, extended: bool, vk: u16) -> u16 {
    let scan = (scan & 0xFF) as u16;
    match (scan, vk) {
        (0x36, _) => 0x36,                          // Right Shift is flagged extended.
        (0x45, v) if v == VK_NUMLOCK.0 => 0x145,
        (0x45, v) if v == VK_PAUSE.0 => 0x45,
        _ => scan | if extended { 0x100 } else { 0 },
    }
}

/// Names for function-row extras that have no fixed place on the board.
pub fn extra_name(event: &KeyEvent) -> String {
    match event.vk {
        0xAD => "Mute".into(),
        0xAE => "Volume down".into(),
        0xAF => "Volume up".into(),
        0xB0 => "Next track".into(),
        0xB1 => "Previous track".into(),
        0xB2 => "Stop".into(),
        0xB3 => "Play or pause".into(),
        0xB4 => "Mail".into(),
        0xB7 => "Calculator".into(),
        0xAC => "Browser".into(),
        0x13 => "Pause".into(),
        0x91 => "Scroll Lock".into(),
        0x7C..=0x87 => format!("F{}", event.vk - 0x7C + 13),
        _ => format!("Key {:X}", event.key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_keys_land_where_the_board_has_them() {
        assert_eq!(position(0x36, true, 0xA1), 0x36);
        assert_eq!(position(0x45, true, VK_NUMLOCK.0), 0x145);
        assert_eq!(position(0x1D, true, 0xA3), 0x11D);
        assert_eq!(position(0x1E, false, 0x41), 0x1E);
    }
}
