//! 7-Zip's own library: which formats it knows, and the objects that open and make them. It lies in
//! a folder of the program and is loaded when first needed.
//!
//! Its code for RAR comes from unRAR and may not be used to develop a RAR (WinRAR) compatible
//! archiver. Here it only opens RAR.

pub mod com;

use crate::win::wide;
use com::{IInArchive, IOutArchive, Value, class};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, PCWSTR};
use windows_core::{GUID, HRESULT, Interface};

/// The folder beside the program that holds it.
pub const FOLDER: &str = "7zip";
pub const DLL: &str = "7z.dll";
/// The start of an archive that unpacks itself.
pub const SFX: &str = "7z.sfx";

type Create = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type IsArchive = unsafe extern "system" fn(*const u8, usize) -> u32;

/// How the library describes a format.
pub struct Format {
    pub name: String,
    number: u8,
    pub endings: Vec<String>,
    /// What stands at `mark_at` in each such file.
    marks: Vec<Vec<u8>>,
    mark_at: usize,
    flags: u32,
    pub writes: bool,
    is: Option<IsArchive>,
}

/// Only the ending of the name tells it.
const BY_ENDING: u32 = 1 << 12;

impl Format {
    /// A mark in the file tells it. Without one only a guess is possible.
    pub fn marked(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Whether a file that begins with `head` is one. `None` when the content does not tell.
    pub fn fits(&self, head: &[u8]) -> Option<bool> {
        if self.flags & BY_ENDING != 0 {
            return None;
        }
        if !self.marks.is_empty() {
            let at = head.get(self.mark_at..).unwrap_or_default();
            if !self.marks.iter().any(|m| at.starts_with(m)) {
                return Some(false);
            }
        }
        match self.is {
            // 0: no, 1: yes, 2: more would be needed.
            Some(is) => match unsafe { is(head.as_ptr(), head.len()) } {
                0 => Some(false),
                1 => Some(true),
                _ => (!self.marks.is_empty()).then_some(true),
            },
            None => (!self.marks.is_empty()).then_some(true),
        }
    }
}

pub struct Lib {
    create: Create,
    pub formats: Vec<Format>,
    pub folder: PathBuf,
}

impl Lib {
    fn load(folder: &Path) -> Option<Self> {
        let path = wide(&folder.join(DLL).to_string_lossy());
        unsafe {
            // The whole path is given, so nothing planted elsewhere is loaded.
            let module = LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            macro_rules! find {
                ($name:literal, $kind:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $kind>(GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr()))?)
                };
            }
            let create = find!("CreateObject", Create);
            let count = find!("GetNumberOfFormats", unsafe extern "system" fn(*mut u32) -> HRESULT);
            let ask = find!("GetHandlerProperty2", unsafe extern "system" fn(u32, u32, *mut Value) -> HRESULT);
            let is = find!("GetIsArc", unsafe extern "system" fn(u32, *mut Option<IsArchive>) -> HRESULT);
            let mut n = 0;
            count(&mut n).ok().ok()?;
            let formats = (0..n)
                .filter_map(|i| {
                    let get = |id| {
                        let mut value = Value::default();
                        let _ = ask(i, id, &mut value);
                        value
                    };
                    let mut test = None;
                    let _ = is(i, &mut test);
                    let marks = match get(6).as_bytes() {
                        Some(one) => vec![one.to_vec()],
                        None => get(7).as_bytes().map(split).unwrap_or_default(),
                    };
                    Some(Format {
                        name: get(0).as_text()?,
                        number: *get(1).as_bytes()?.get(13)?,
                        endings: get(2).as_text().unwrap_or_default().split(' ').filter(|e| !e.is_empty()).map(str::to_owned).collect(),
                        marks,
                        mark_at: get(8).as_number().unwrap_or(0) as usize,
                        flags: get(11).as_number().unwrap_or(0) as u32,
                        writes: get(4).as_bool().unwrap_or(false),
                        is: test,
                    })
                })
                .collect();
            Some(Self { create, formats, folder: folder.to_owned() })
        }
    }

    pub fn format(&self, name: &str) -> Option<&Format> {
        self.formats.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    unsafe fn make<T: Interface>(&self, format: &Format) -> Option<T> {
        let mut made = std::ptr::null_mut();
        unsafe {
            (self.create)(&class(format.number), &T::IID, &mut made).ok().ok()?;
            (!made.is_null()).then(|| T::from_raw(made))
        }
    }

    pub fn reader(&self, format: &Format) -> Option<IInArchive> {
        unsafe { self.make(format) }
    }

    pub fn writer(&self, format: &Format) -> Option<IOutArchive> {
        unsafe { self.make(format) }
    }
}

/// Several marks one after another, each with its length before it.
fn split(mut all: &[u8]) -> Vec<Vec<u8>> {
    let mut marks = Vec::new();
    while let Some((length, rest)) = all.split_first() {
        let length = *length as usize;
        if length > rest.len() {
            break;
        }
        marks.push(rest[..length].to_vec());
        all = &rest[length..];
    }
    marks
}

fn folders() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(FOLDER)));
    let mut all: Vec<PathBuf> = beside.into_iter().filter(|f| f.join(DLL).is_file()).collect();
    if all.is_empty() {
        all.extend(crate::payload::unpacked());
    }
    if cfg!(test) {
        all.push(Path::new(env!("CARGO_MANIFEST_DIR")).join(FOLDER).join("bin"));
    }
    all
}

/// The library, loaded once for the life of the program. `None` when it is missing.
pub fn find() -> Option<&'static Lib> {
    static ONCE: OnceLock<Option<Lib>> = OnceLock::new();
    ONCE.get_or_init(|| folders().iter().find_map(|f| Lib::load(f))).as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_the_usual_formats() {
        let lib = find().expect("7z.dll");
        for name in ["7z", "zip", "Rar", "Rar5", "tar", "gzip", "bzip2", "xz", "zstd", "lzma", "Cab", "Iso", "Udf", "wim", "Arj", "Lzh", "Cpio", "Ar", "Rpm", "Dmg", "VHD"] {
            assert!(lib.format(name).is_some_and(|f| lib.reader(f).is_some()), "{name}");
        }
        for name in ["7z", "zip", "tar", "gzip", "bzip2", "xz", "wim"] {
            assert!(lib.format(name).is_some_and(|f| f.writes && lib.writer(f).is_some()), "{name}");
        }
        // It cannot make RAR, and nobody here may teach it.
        assert!(lib.writer(lib.format("Rar5").unwrap()).is_none());
        let fits = |name: &str, head: &[u8]| lib.format(name).unwrap().fits(head);
        assert_eq!(fits("zip", b"PK\x03\x04\x14\0\0\0\x08\0................................"), Some(true));
        assert_eq!(fits("7z", b"PK\x03\x04"), Some(false));
        assert_eq!(fits("Rar5", b"Rar!\x1a\x07\x01\x00...."), Some(true));
        assert_eq!((fits("Split", b"anything"), fits("Base64", b"QUJD")), (None, None));
    }
}
