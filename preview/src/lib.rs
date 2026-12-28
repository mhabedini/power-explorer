//! A preview handler: Windows' File Explorer loads this into a process of its own with few rights, gives it a file as a stream and a
//! place in its window. The program beside this library shows the file, see [`helper`], and here it is only painted.

mod helper;
mod window;
mod words;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicPtr, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::System::Com::{CoTaskMemFree, IClassFactory, IClassFactory_Impl, IStream, STATFLAG_DEFAULT, STATSTG, STREAM_SEEK_SET};
use windows::Win32::System::Ole::{IObjectWithSite, IObjectWithSite_Impl, IOleWindow, IOleWindow_Impl};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithStream, IInitializeWithStream_Impl};
use windows::Win32::UI::Shell::{IPreviewHandler, IPreviewHandler_Impl, IPreviewHandlerFrame, IPreviewHandlerVisuals, IPreviewHandlerVisuals_Impl};
use windows::Win32::UI::WindowsAndMessaging::MSG;
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};
use window::Window;
use words::{MOST_BYTES, end};

/// The class of this handler. `explorer::in_windows` of the program has the same.
pub const CLASS: GUID = GUID::from_u128(0x6f1d3c52_7a0e_4b69_9d3b_2f0c5a8e4417);

static LIBRARY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static USED: AtomicIsize = AtomicIsize::new(0);

#[unsafe(no_mangle)]
extern "system" fn DllMain(library: HINSTANCE, why: u32, _: *const c_void) -> BOOL {
    if why == 1 {
        LIBRARY.store(library.0, Relaxed);
    }
    true.into()
}

/// Once something was shown it stays, as threads of it may still be about. The process of Windows ends soon after.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if USED.load(Relaxed) == 0 && !helper::was_used() { S_OK } else { S_FALSE }
}

/// # Safety
/// As Windows calls it.
#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(class: *const GUID, wanted: *const GUID, to: *mut *mut c_void) -> HRESULT {
    unsafe {
        if class.is_null() || wanted.is_null() || to.is_null() {
            return E_POINTER;
        }
        *to = std::ptr::null_mut();
        if *class != CLASS {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IUnknown::from(Maker).query(wanted, to)
    }
}

#[implement(IClassFactory)]
struct Maker;

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, wanted: *const GUID, to: *mut *mut c_void) -> Result<()> {
        if wanted.is_null() || to.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *to = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        USED.fetch_add(1, Relaxed);
        unsafe { IUnknown::from(Handler::default()).query(wanted, to).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        USED.fetch_add(if lock.as_bool() { 1 } else { -1 }, Relaxed);
        Ok(())
    }
}

#[implement(IPreviewHandler, IInitializeWithStream, IObjectWithSite, IOleWindow, IPreviewHandlerVisuals)]
#[derive(Default)]
struct Handler {
    stream: RefCell<Option<IStream>>,
    site: RefCell<Option<IUnknown>>,
    parent: Cell<HWND>,
    place: Cell<RECT>,
    ground: Cell<Option<COLORREF>>,
    window: RefCell<Option<Window>>,
}

impl Drop for Handler {
    fn drop(&mut self) {
        self.window.take();
        USED.fetch_sub(1, Relaxed);
    }
}

impl IInitializeWithStream_Impl for Handler_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _: u32) -> Result<()> {
        // Nothing is read before it is asked for.
        self.stream.replace(stream.cloned());
        Ok(())
    }
}

impl IPreviewHandler_Impl for Handler_Impl {
    fn SetWindow(&self, parent: HWND, place: *const RECT) -> Result<()> {
        self.parent.set(parent);
        if let Some(window) = &*self.window.borrow() {
            window.move_to(parent);
        }
        self.SetRect(place)
    }

    fn SetRect(&self, place: *const RECT) -> Result<()> {
        let place = unsafe { *place.as_ref().ok_or(E_POINTER)? };
        self.place.set(place);
        if let Some(window) = &*self.window.borrow() {
            window.lay(place);
        }
        Ok(())
    }

    fn DoPreview(&self) -> Result<()> {
        // It may be asked to do it once more.
        self.window.take();
        let stream = self.stream.borrow_mut().take().ok_or(E_UNEXPECTED)?;
        let file = Given::of(stream)?;
        let window = Window::new(self.parent.get(), self.place.get(), self.ground.get(), file)?;
        self.window.replace(Some(window));
        Ok(())
    }

    fn Unload(&self) -> Result<()> {
        // The stream goes too, or the file could not be deleted.
        self.window.take();
        self.stream.take();
        Ok(())
    }

    fn SetFocus(&self) -> Result<()> {
        let window = self.window.borrow().as_ref().map(Window::handle);
        if let Some(window) = window {
            let _ = unsafe { SetFocus(Some(window)) };
        }
        Ok(())
    }

    fn QueryFocus(&self) -> Result<HWND> {
        let now = unsafe { GetFocus() };
        if now.is_invalid() { Err(E_FAIL.into()) } else { Ok(now) }
    }

    fn TranslateAccelerator(&self, key: *const MSG) -> Result<()> {
        let not_used = || Err(S_FALSE.into());
        let Some(message) = (unsafe { key.as_ref() }) else { return Err(E_POINTER.into()) };
        if self.window.borrow().as_ref().is_some_and(|w| w.wants(message)) {
            return not_used();
        }
        // The others are for Explorer.
        let frame: Option<IPreviewHandlerFrame> = self.site.borrow().as_ref().and_then(|s| s.cast().ok());
        // Called by its table, as the usual way does not tell "used" from "not used".
        match frame.map(|f| unsafe { (Interface::vtable(&f).TranslateAccelerator)(f.as_raw(), key) }) {
            Some(S_OK) => Ok(()),
            _ => not_used(),
        }
    }
}

impl IObjectWithSite_Impl for Handler_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        self.site.replace(site.cloned());
        Ok(())
    }

    fn GetSite(&self, wanted: *const GUID, to: *mut *mut c_void) -> Result<()> {
        match self.site.borrow().as_ref() {
            Some(site) => unsafe { site.query(wanted, to).ok() },
            None => Err(E_FAIL.into()),
        }
    }
}

impl IOleWindow_Impl for Handler_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Ok(self.parent.get())
    }

    fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IPreviewHandlerVisuals_Impl for Handler_Impl {
    fn SetBackgroundColor(&self, colour: COLORREF) -> Result<()> {
        self.ground.set(Some(colour));
        if let Some(window) = &*self.window.borrow() {
            window.set_ground(colour);
        }
        Ok(())
    }

    fn SetFont(&self, _: *const LOGFONTW) -> Result<()> {
        Ok(())
    }

    fn SetTextColor(&self, _: COLORREF) -> Result<()> {
        Ok(())
    }
}

/// The file as Explorer hands it over. It is read a part at a time on the thread of the window, to which the stream belongs.
struct Given {
    stream: IStream,
    name: String,
    left: u64,
    how: i32,
}

impl Given {
    fn of(stream: IStream) -> Result<Self> {
        unsafe {
            let mut about = STATSTG::default();
            stream.Stat(&mut about, STATFLAG_DEFAULT)?;
            let mut name = String::new();
            if !about.pwcsName.is_null() {
                name = String::from_utf16_lossy(about.pwcsName.as_wide());
                CoTaskMemFree(Some(about.pwcsName.0.cast()));
            }
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let is_large = about.cbSize > MOST_BYTES;
            Ok(Self { stream, name, left: if is_large { 0 } else { about.cbSize }, how: if is_large { end::TOO_LARGE } else { end::WHOLE } })
        }
    }

    /// The next part, or how it ended.
    fn next(&mut self) -> std::result::Result<Vec<u8>, i32> {
        const PART: u64 = 1 << 20;
        if self.left == 0 {
            return Err(self.how);
        }
        let mut bytes = vec![0; self.left.min(PART) as usize];
        let mut got = 0;
        let read = unsafe { self.stream.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut got)) };
        if read.is_err() {
            self.left = 0;
            self.how = end::UNREADABLE;
            return Err(self.how);
        }
        bytes.truncate(got as usize);
        // It has become shorter meanwhile.
        self.left = if got == 0 { 0 } else { self.left - bytes.len() as u64 };
        if got == 0 { Err(self.how) } else { Ok(bytes) }
    }
}

#[cfg(test)]
mod tests;
