//! Does what Windows does with it, but without the registry: in this process, after it gave up its rights as the one of Windows has none.

use super::*;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, STGM_READ};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{BHID_Stream, IShellItem, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

const WIDE: i32 = 620;
const HIGH: i32 = 460;

fn pump(until: impl Fn() -> bool, most: Duration) -> bool {
    let begun = Instant::now();
    while begun.elapsed() < most {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        if until() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}

/// The points of a window as they are on it.
fn points(window: HWND) -> Vec<u8> {
    unsafe {
        let from = GetDC(Some(window));
        let to = CreateCompatibleDC(Some(from));
        let bitmap = CreateCompatibleBitmap(from, WIDE, HIGH);
        let before = SelectObject(to, bitmap.into());
        // What it would paint, also when something lies over it.
        SendMessageW(window, WM_PAINT, None, None);
        let _ = BitBlt(to, 0, 0, WIDE, HIGH, Some(from), 0, 0, SRCCOPY);
        SelectObject(to, before);
        let mut head = head();
        let mut out = vec![0; (WIDE * HIGH * 4) as usize];
        GetDIBits(to, bitmap, 0, HIGH as u32, Some(out.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(to);
        ReleaseDC(Some(window), from);
        out
    }
}

fn head() -> BITMAPINFO {
    BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: WIDE, biHeight: -HIGH, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() }
}

/// As a BMP, to be looked at.
fn save(points: &[u8]) -> Vec<u8> {
    let head = head().bmiHeader;
    let mut out = b"BM".to_vec();
    out.extend((54 + points.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), 40) });
    out.extend(points);
    out
}

fn drawn(points: &[u8]) -> usize {
    points.chunks_exact(4).filter(|p| p[..3].iter().zip(&points[..3]).any(|(a, b)| a.abs_diff(*b) > 24)).count()
}

/// `TOOLBOX_LIBRARY` is the finished library, beside a copy of the program. Every file of `TOOLBOX_FILES` is shown, and what
/// is seen is written as pictures to `TOOLBOX_SEEN`.
#[test]
#[ignore = "opens a window, and needs the finished program"]
fn all_files_are_shown_with_few_rights() {
    let said = |name| std::env::var(name).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(said("TOOLBOX_FILES")).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    let mut seen = Vec::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
        // Written before the rights are gone.
        let folder = said("TOOLBOX_SEEN");
        let outs: Vec<_> = files.iter().map(|f| std::fs::File::create(format!("{folder}/{}.bmp", f.file_name().unwrap().to_string_lossy())).unwrap()).collect();
        let loaded = LoadLibraryW(&HSTRING::from(said("TOOLBOX_LIBRARY"))).unwrap();
        let find = GetProcAddress(loaded, windows::core::s!("DllGetClassObject")).unwrap();
        let find: unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(find);
        let window = CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), w!("Preview"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 60, 660, 520, None, None, None, None).unwrap();

        let (mut token, mut low) = (HANDLE::default(), PSID::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT | TOKEN_QUERY, &mut token).unwrap();
        ConvertStringSidToSidW(w!("S-1-16-4096"), &mut low).unwrap();
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: low, Attributes: SE_GROUP_INTEGRITY as u32 } };
        SetTokenInformation(token, TokenIntegrityLevel, (&raw const label).cast(), size_of_val(&label) as u32 + GetLengthSid(low)).unwrap();
        assert!(std::fs::write(std::env::temp_dir().join("toolbox-preview-may-not"), "x").is_err(), "it still has its rights");

        for (file, mut out) in files.iter().zip(outs) {
            let mut maker = std::ptr::null_mut();
            find(&CLASS, &IClassFactory::IID, &mut maker).unwrap();
            let handler: IPreviewHandler = IClassFactory::from_raw(maker).CreateInstance(None).unwrap();
            // The stream that Explorer gives.
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_path()), None).unwrap();
            let stream: IStream = item.BindToHandler(None, &BHID_Stream).unwrap();
            handler.cast::<IInitializeWithStream>().unwrap().Initialize(&stream, STGM_READ.0).unwrap();
            handler.cast::<IPreviewHandlerVisuals>().unwrap().SetBackgroundColor(COLORREF(0xFF_FFFF)).unwrap();
            handler.SetWindow(window, &RECT { left: 0, top: 0, right: WIDE, bottom: HIGH }).unwrap();
            let begun = Instant::now();
            handler.DoPreview().unwrap();
            drop((stream, item));
            let own = GetWindow(window, GW_CHILD).unwrap();
            // Until something is there and stays the same for a moment.
            let (last, since, first) = (RefCell::new(Vec::new()), Cell::new(Instant::now()), Cell::new(None));
            let is_there = pump(
                || {
                    let now = points(own);
                    if *last.borrow() != now {
                        if drawn(&now) > 150 && first.get().is_none() {
                            first.set(Some(begun.elapsed()));
                        }
                        last.replace(now);
                        since.set(Instant::now());
                    }
                    first.get().is_some() && since.get().elapsed() > Duration::from_millis(700)
                },
                Duration::from_secs(12),
            );
            let now = last.take();
            println!("{}: {:?} {}", file.file_name().unwrap().to_string_lossy(), first.get(), drawn(&now));
            std::io::Write::write_all(&mut out, &save(&now)).unwrap();
            if is_there {
                seen.push(file);
            }
            // The keys of the file go to it, and those of Explorer do not.
            let key = |number: VIRTUAL_KEY| (Interface::vtable(&handler).TranslateAccelerator)(handler.as_raw(), &MSG { hwnd: own, message: WM_KEYDOWN, wParam: WPARAM(number.0.into()), ..Default::default() });
            assert_eq!((key(VK_NEXT), key(VK_TAB)), (S_FALSE, S_FALSE));
            handler.SetRect(&RECT { left: 0, top: 0, right: 300, bottom: 200 }).unwrap();
            handler.Unload().unwrap();
            assert!(GetWindow(window, GW_CHILD).is_err(), "it leaves nothing behind");
            // Nobody holds the file any more, which shows as it may be opened for oneself alone.
            use std::os::windows::fs::OpenOptionsExt;
            assert!(std::fs::File::options().read(true).share_mode(0).open(file).is_ok(), "the file is held");
        }
        let _ = DestroyWindow(window);
    }
    let missing: Vec<_> = files.iter().filter(|f| !seen.contains(f)).collect();
    assert!(missing.is_empty(), "nothing was seen of {missing:?}");
}

use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_NEXT, VK_TAB};

#[test]
fn messages_come_out_as_they_went_in() {
    let one = words::message(words::from::PICTURE, &[7, -2, 3], b"rest");
    let two = words::message(words::to::CLOSE, &[], &[]);
    let both = [one, two].concat();
    let mut from = both.as_slice();
    let (kind, body) = words::next(&mut from, 100).unwrap();
    assert_eq!((kind, words::numbers::<3>(&body)), (words::from::PICTURE, Some(([7, -2, 3], &b"rest"[..]))));
    assert_eq!(words::next(&mut from, 100).unwrap(), (words::to::CLOSE, Vec::new()));
    assert!(words::next(&mut from, 100).is_err());
    assert!(words::next(&mut both.as_slice(), 10).is_err(), "one that is too long is refused");
    assert_eq!(words::numbers::<2>(&[1, 2, 3]), None);
}
