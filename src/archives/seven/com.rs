//! The interfaces of 7-Zip, as its headers `IArchive.h`, `IStream.h`, `IPassword.h` and `PropID.h`
//! have them. Objects go in and out as plain pointers, as 7-Zip also passes null.

#![allow(non_snake_case, reason = "the names of 7-Zip")]

use std::ffi::c_void;
use windows_core::{BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl, interface};

pub type Pointer = *mut c_void;

pub const OK: HRESULT = HRESULT(0);
pub const FALSE: HRESULT = HRESULT(1);
pub const ABORT: HRESULT = HRESULT(0x8000_4004_u32 as i32);
pub const FAIL: HRESULT = HRESULT(0x8000_4005_u32 as i32);
pub const INVALID: HRESULT = HRESULT(0x8007_0057_u32 as i32);
pub const NO_MEMORY: HRESULT = HRESULT(0x8007_000E_u32 as i32);
pub const NOT_BUILT: HRESULT = HRESULT(0x8000_4001_u32 as i32);

/// The class of a format, by its number.
pub fn class(number: u8) -> GUID {
    GUID { data1: 0x2317_0F69, data2: 0x40C1, data3: 0x278A, data4: [0x10, 0, 0, 1, 0x10, number, 0, 0] }
}

// --- What is known of a file or an archive ---

pub mod prop {
    pub const MAIN: u32 = 1;
    pub const PATH: u32 = 3;
    pub const NAME: u32 = 4;
    pub const IS_DIR: u32 = 6;
    pub const SIZE: u32 = 7;
    pub const PACKED: u32 = 8;
    pub const ATTRIB: u32 = 9;
    pub const CREATED: u32 = 10;
    pub const READ: u32 = 11;
    pub const CHANGED: u32 = 12;
    pub const SOLID: u32 = 13;
    pub const ENCRYPTED: u32 = 15;
    pub const CRC: u32 = 19;
    pub const IS_ANTI: u32 = 21;
    pub const METHOD: u32 = 22;
    pub const BLOCK: u32 = 27;
    pub const COMMENT: u32 = 28;
    pub const POSIX: u32 = 53;
    pub const LINK: u32 = 54;
    pub const ERROR: u32 = 55;
    pub const IS_STREAM: u32 = 63;
    pub const IS_DELETED: u32 = 65;
    pub const ERROR_FLAGS: u32 = 71;
    pub const WARNING_FLAGS: u32 = 72;
    pub const HARD_LINK: u32 = 90;
    pub const COPY_LINK: u32 = 95;
}

/// What a value is, by the numbers of Windows.
mod kind {
    pub const EMPTY: u16 = 0;
    pub const I2: u16 = 2;
    pub const I4: u16 = 3;
    pub const TEXT: u16 = 8;
    pub const BOOL: u16 = 11;
    pub const U1: u16 = 17;
    pub const U2: u16 = 18;
    pub const U4: u16 = 19;
    pub const I8: u16 = 20;
    pub const U8: u16 = 21;
    pub const TIME: u16 = 64;
}

/// A `PROPVARIANT` with the few kinds of values that 7-Zip uses.
#[repr(C)]
#[derive(Default)]
pub struct Value {
    kind: u16,
    more: [u16; 3],
    data: u64,
    rest: u64,
}

impl Value {
    pub fn text(text: &str) -> Self {
        Self { kind: kind::TEXT, data: BSTR::from(text).into_raw() as u64, ..Self::default() }
    }

    pub fn yes(on: bool) -> Self {
        Self { kind: kind::BOOL, data: if on { 0xFFFF } else { 0 }, ..Self::default() }
    }

    pub fn small(number: u32) -> Self {
        Self { kind: kind::U4, data: number.into(), ..Self::default() }
    }

    pub fn large(number: u64) -> Self {
        Self { kind: kind::U8, data: number, ..Self::default() }
    }

    /// In steps of 100 ns since 1601, as Windows counts.
    pub fn time(ticks: u64) -> Self {
        Self { kind: kind::TIME, data: ticks, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.kind == kind::EMPTY
    }

    pub fn as_text(&self) -> Option<String> {
        if self.kind != kind::TEXT {
            return None;
        }
        Some(String::from_utf16_lossy(self.units()))
    }

    fn units(&self) -> &[u16] {
        if self.data == 0 {
            return &[];
        }
        // Its length stands before it, in bytes.
        unsafe {
            let start = self.data as *const u16;
            let bytes = *(start as *const u32).sub(1);
            std::slice::from_raw_parts(start, bytes as usize / 2)
        }
    }

    /// Texts are also used for plain bytes.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        if self.kind != kind::TEXT || self.data == 0 {
            return None;
        }
        unsafe {
            let start = self.data as *const u8;
            let bytes = *(start as *const u32).sub(1);
            Some(std::slice::from_raw_parts(start, bytes as usize))
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        (self.kind == kind::BOOL).then_some(self.data as u16 != 0)
    }

    pub fn as_number(&self) -> Option<u64> {
        match self.kind {
            kind::U1 => Some(self.data & 0xFF),
            kind::I2 | kind::U2 => Some(self.data & 0xFFFF),
            kind::I4 | kind::U4 => Some(self.data & 0xFFFF_FFFF),
            kind::I8 | kind::U8 => Some(self.data),
            _ => None,
        }
    }

    pub fn as_time(&self) -> Option<u64> {
        (self.kind == kind::TIME && self.data != 0).then_some(self.data)
    }

    /// Hands it over to 7-Zip.
    ///
    /// # Safety
    /// `to` is a place for a value, as 7-Zip gives it.
    pub unsafe fn give(self, to: *mut Value) {
        // What is there is empty by the rules of 7-Zip.
        unsafe { to.write(self) };
    }
}

impl Clone for Value {
    fn clone(&self) -> Self {
        let data = if self.kind == kind::TEXT { BSTR::from_wide(self.units()).into_raw() as u64 } else { self.data };
        Self { data, ..*self }
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        if self.kind == kind::TEXT {
            drop(unsafe { BSTR::from_raw(self.data as *const u16) });
        }
    }
}

// --- Streams ---

#[interface("23170F69-40C1-278A-0000-000300010000")]
pub unsafe trait ISequentialInStream: IUnknown {
    pub unsafe fn Read(&self, data: *mut u8, size: u32, done: *mut u32) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000300020000")]
pub unsafe trait ISequentialOutStream: IUnknown {
    pub unsafe fn Write(&self, data: *const u8, size: u32, done: *mut u32) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000300030000")]
pub unsafe trait IInStream: ISequentialInStream {
    pub unsafe fn Seek(&self, offset: i64, from: u32, at: *mut u64) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000300040000")]
pub unsafe trait IOutStream: ISequentialOutStream {
    pub unsafe fn Seek(&self, offset: i64, from: u32, at: *mut u64) -> HRESULT;
    pub unsafe fn SetSize(&self, size: u64) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000300060000")]
pub unsafe trait IStreamGetSize: IUnknown {
    pub unsafe fn GetSize(&self, size: *mut u64) -> HRESULT;
}

// --- Progress and passwords ---

#[interface("23170F69-40C1-278A-0000-000000050000")]
pub unsafe trait IProgress: IUnknown {
    pub unsafe fn SetTotal(&self, total: u64) -> HRESULT;
    pub unsafe fn SetCompleted(&self, done: *const u64) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000500100000")]
pub unsafe trait ICryptoGetTextPassword: IUnknown {
    pub unsafe fn CryptoGetTextPassword(&self, password: *mut *const u16) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000500110000")]
pub unsafe trait ICryptoGetTextPassword2: IUnknown {
    pub unsafe fn CryptoGetTextPassword2(&self, is_set: *mut i32, password: *mut *const u16) -> HRESULT;
}

// --- Archives ---

#[interface("23170F69-40C1-278A-0000-000600030000")]
pub unsafe trait ISetProperties: IUnknown {
    pub unsafe fn SetProperties(&self, names: *const *const u16, values: *const Value, count: u32) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600100000")]
pub unsafe trait IArchiveOpenCallback: IUnknown {
    pub unsafe fn SetTotal(&self, files: *const u64, bytes: *const u64) -> HRESULT;
    pub unsafe fn SetCompleted(&self, files: *const u64, bytes: *const u64) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600200000")]
pub unsafe trait IArchiveExtractCallback: IProgress {
    pub unsafe fn GetStream(&self, index: u32, stream: *mut Pointer, mode: i32) -> HRESULT;
    pub unsafe fn PrepareOperation(&self, mode: i32) -> HRESULT;
    pub unsafe fn SetOperationResult(&self, result: i32) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600300000")]
pub unsafe trait IArchiveOpenVolumeCallback: IUnknown {
    pub unsafe fn GetProperty(&self, id: u32, value: *mut Value) -> HRESULT;
    pub unsafe fn GetStream(&self, name: *const u16, stream: *mut Pointer) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600400000")]
pub unsafe trait IInArchiveGetStream: IUnknown {
    pub unsafe fn GetStream(&self, index: u32, stream: *mut Pointer) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600600000")]
pub unsafe trait IInArchive: IUnknown {
    pub unsafe fn Open(&self, stream: Pointer, search: *const u64, callback: Pointer) -> HRESULT;
    pub unsafe fn Close(&self) -> HRESULT;
    pub unsafe fn GetNumberOfItems(&self, count: *mut u32) -> HRESULT;
    pub unsafe fn GetProperty(&self, index: u32, id: u32, value: *mut Value) -> HRESULT;
    pub unsafe fn Extract(&self, indices: *const u32, count: u32, test: i32, callback: Pointer) -> HRESULT;
    pub unsafe fn GetArchiveProperty(&self, id: u32, value: *mut Value) -> HRESULT;
    pub unsafe fn GetNumberOfProperties(&self, count: *mut u32) -> HRESULT;
    pub unsafe fn GetPropertyInfo(&self, index: u32, name: *mut *const u16, id: *mut u32, kind: *mut u16) -> HRESULT;
    pub unsafe fn GetNumberOfArchiveProperties(&self, count: *mut u32) -> HRESULT;
    pub unsafe fn GetArchivePropertyInfo(&self, index: u32, name: *mut *const u16, id: *mut u32, kind: *mut u16) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600800000")]
pub unsafe trait IArchiveUpdateCallback: IProgress {
    pub unsafe fn GetUpdateItemInfo(&self, index: u32, new_data: *mut i32, new_props: *mut i32, old: *mut u32) -> HRESULT;
    pub unsafe fn GetProperty(&self, index: u32, id: u32, value: *mut Value) -> HRESULT;
    pub unsafe fn GetStream(&self, index: u32, stream: *mut Pointer) -> HRESULT;
    pub unsafe fn SetOperationResult(&self, result: i32) -> HRESULT;
}

#[interface("23170F69-40C1-278A-0000-000600A00000")]
pub unsafe trait IOutArchive: IUnknown {
    pub unsafe fn UpdateItems(&self, stream: Pointer, count: u32, callback: Pointer) -> HRESULT;
    pub unsafe fn GetFileTimeType(&self, kind: *mut u32) -> HRESULT;
}

/// How the unpacking of one file ended.
pub mod result {
    pub const OK: i32 = 0;
    pub const METHOD: i32 = 1;
    pub const DATA: i32 = 2;
    pub const CRC: i32 = 3;
    pub const UNAVAILABLE: i32 = 4;
    pub const END: i32 = 5;
    pub const AFTER_END: i32 = 6;
    pub const PASSWORD: i32 = 9;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_what_they_hold() {
        assert_eq!(size_of::<Value>(), 24);
        assert_eq!(Value::text("فیلم 🎬").clone().as_text().as_deref(), Some("فیلم 🎬"));
        assert_eq!(Value::text("").as_text().as_deref(), Some(""));
        assert_eq!((Value::small(7).as_number(), Value::large(1 << 40).as_number()), (Some(7), Some(1 << 40)));
        assert_eq!((Value::yes(true).as_bool(), Value::yes(false).as_bool(), Value::small(1).as_bool()), (Some(true), Some(false), None));
        assert!(Value::default().is_empty() && Value::default().as_text().is_none());
        assert_eq!(format!("{:?}", class(7)), "23170F69-40C1-278A-1000-000110070000");
    }
}
