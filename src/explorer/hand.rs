//! A thread that deals with the shell of Windows. Menus and their dialogs belong to the thread that
//! made them, and some take long, so the window does not wait for them.

use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

type Job = Box<dyn FnOnce() + Send>;
const WORK: u32 = WM_APP + 1;

static WINDOW: OnceLock<isize> = OnceLock::new();

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WORK {
        let job = unsafe { Box::from_raw(w.0 as *mut Job) };
        job();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn start() -> isize {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = OleInitialize(None);
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module.into(), lpszClassName: w!("WindowsToolbox.Hand"), ..Default::default() };
        RegisterClassW(&class);
        let window = CreateWindowExW(Default::default(), class.lpszClassName, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None);
        let _ = tell.send(window.map_or(0, |w| w.0 as isize));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    });
    told.recv().unwrap_or(0)
}

/// Does it there, after what was asked before.
pub fn run(job: impl FnOnce() + Send + 'static) {
    let window = HWND(*WINDOW.get_or_init(start) as _);
    let job: *mut Job = Box::into_raw(Box::new(Box::new(job)));
    if unsafe { PostMessageW(Some(window), WORK, WPARAM(job as usize), LPARAM(0)) }.is_err() {
        drop(unsafe { Box::from_raw(job) });
    }
}

/// A thread of its own for one long piece of work of the shell.
pub fn apart(job: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let ready = unsafe { OleInitialize(None) }.is_ok();
        job();
        if ready {
            unsafe { windows::Win32::System::Ole::OleUninitialize() };
        }
    });
}
