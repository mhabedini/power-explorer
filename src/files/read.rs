//! Reading files gently: unbuffered, in large aligned blocks, at low I/O priority, and without
//! leaving a new "last opened" time behind.

use crate::win::{GENERIC_READ, Handle, wide};
use std::alloc::{Layout, alloc, dealloc};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_BEGIN, FILE_FLAG_NO_BUFFERING,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_FLAGS_AND_ATTRIBUTES, FILE_IO_PRIORITY_HINT_INFO,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    FileIoPriorityHintInfo, IoPriorityHintLow, OPEN_EXISTING,
    ReadFile, SetFileInformationByHandle, SetFilePointerEx, SetFileTime,
};
use windows::core::PCWSTR;

/// One read of a whole file. Large enough that a disk streams, small enough to stop quickly.
pub const BLOCK: usize = 1 << 20;
/// What the quick look reads at each end of a file. Also the alignment that unbuffered reads need.
pub const PEEK: usize = 4096;
/// Files up to this size are read whole by a quick look with its tail.
pub const COVERED: u64 = 2 * PEEK as u64;
/// What a spot check reads at each of its places.
pub const PIECE: usize = 64 << 10;
/// How many places a spot check reads, spread evenly from the start of a file to its end.
pub const PIECES: u64 = 16;
/// Files up to this size are read whole by a spot check.
pub const SPOTS_WHOLE: u64 = PIECE as u64 * PIECES;

/// A block of memory aligned for unbuffered reads.
struct Block(*mut u8);

// Only one thread uses a block at a time.
unsafe impl Send for Block {}

impl Block {
    fn layout() -> Layout {
        Layout::from_size_align(BLOCK, PEEK).unwrap()
    }

    fn new() -> Self {
        let ptr = unsafe { alloc(Self::layout()) };
        assert!(!ptr.is_null(), "out of memory");
        Block(ptr)
    }

    fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.0, BLOCK) }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        unsafe { dealloc(self.0, Self::layout()) }
    }
}

struct Open {
    handle: Handle,
    unbuffered: bool,
    path: Vec<u16>,
}

pub struct Reader {
    block: Block,
    /// Windows would write the time of each read into the file's record.
    keep_stamp: bool,
}

impl Reader {
    pub fn new(keep_stamp: bool) -> Self {
        Self { block: Block::new(), keep_stamp }
    }

    fn open_with(&self, path: &[u16], unbuffered: bool) -> Option<Handle> {
        let mut flags = FILE_FLAG_SEQUENTIAL_SCAN;
        if unbuffered {
            // The owner's own files stay in memory instead of being pushed out by ours.
            flags |= FILE_FLAG_NO_BUFFERING;
        }
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let open = |access: u32| unsafe {
            CreateFileW(PCWSTR(path.as_ptr()), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(flags.0), None)
                .ok()
                .map(Handle)
        };
        let handle = if self.keep_stamp {
            match open(GENERIC_READ | FILE_WRITE_ATTRIBUTES.0) {
                Some(h) => {
                    keep_access_time(&h);
                    Some(h)
                }
                None => open(GENERIC_READ),
            }
        } else {
            open(GENERIC_READ)
        }?;
        low_priority(&handle);
        Some(handle)
    }

    fn open(&self, path: &str) -> Option<Open> {
        let path = wide(path);
        if let Some(handle) = self.open_with(&path, true) {
            return Some(Open { handle, unbuffered: true, path });
        }
        let handle = self.open_with(&path, false)?;
        Some(Open { handle, unbuffered: false, path })
    }

    /// Reads up to `len` bytes from `offset`, both multiples of [`PEEK`], into the block.
    fn read_at(&mut self, file: &mut Open, offset: u64, len: usize) -> Option<usize> {
        for _ in 0..2 {
            unsafe { SetFilePointerEx(file.handle.0, offset as i64, None, FILE_BEGIN) }.ok()?;
            let mut got = 0u32;
            let into = &mut self.block.bytes()[..len];
            match unsafe { ReadFile(file.handle.0, Some(into), Some(&mut got), None) } {
                Ok(()) => return Some(got as usize),
                // Some drivers refuse unbuffered reads. Then the ordinary way.
                Err(_) if file.unbuffered => {
                    file.handle = self.open_with(&file.path, false)?;
                    file.unbuffered = false;
                }
                Err(_) => return None,
            }
        }
        None
    }

    /// A hash of the first 4 KB, and with `tail` of the last 4 KB too, which for small files is
    /// all of it. A spinning disk reads the heads in one sweep and the tails in a second one, so
    /// that the arm never turns back in between.
    pub fn quick(&mut self, path: &str, size: u64, tail: bool) -> Option<u128> {
        let mut file = self.open(path)?;
        let mut hash = xxhash_rust::xxh3::Xxh3::new();
        let got = self.read_at(&mut file, 0, PEEK)?;
        hash.update(&self.block.bytes()[..got]);
        if tail && size > PEEK as u64 {
            let start = (size - PEEK as u64) & !(PEEK as u64 - 1);
            let got = self.read_at(&mut file, start, 2 * PEEK)?;
            hash.update(&self.block.bytes()[..got]);
        }
        Some(hash.digest128())
    }

    /// A hash of the last 4 KB, for the second sweep of a spinning disk. Nothing is left for files
    /// that the first 4 KB already covered.
    pub fn tail(&mut self, path: &str, size: u64) -> Option<u128> {
        if size <= PEEK as u64 {
            return Some(0);
        }
        let mut file = self.open(path)?;
        let start = (size - PEEK as u64) & !(PEEK as u64 - 1);
        let got = self.read_at(&mut file, start, 2 * PEEK)?;
        Some(xxhash_rust::xxh3::xxh3_128(&self.block.bytes()[..got]))
    }

    /// A hash of 16 pieces of 64 KB spread evenly over the file, the first at its start and the
    /// last at its end. Files of 1 MB or less are read whole.
    pub fn spots(&mut self, path: &str, size: u64) -> Option<u128> {
        if size <= SPOTS_WHOLE {
            return self.full(path, |_| true);
        }
        let mut file = self.open(path)?;
        let mut hash = xxhash_rust::xxh3::Xxh3::new();
        let align = !(PEEK as u64 - 1);
        let last = (size - PIECE as u64) & align;
        for k in 0..PIECES {
            let at = (last * k / (PIECES - 1)) & align;
            let got = self.read_at(&mut file, at, PIECE)?;
            hash.update(&self.block.bytes()[..got]);
        }
        Some(hash.digest128())
    }

    /// A hash of the whole file. `read` hears of every block, and stops the reading by returning false.
    pub fn full(&mut self, path: &str, mut read: impl FnMut(u64) -> bool) -> Option<u128> {
        let mut file = self.open(path)?;
        let mut hash = xxhash_rust::xxh3::Xxh3::new();
        let mut offset = 0u64;
        loop {
            let got = self.read_at(&mut file, offset, BLOCK)?;
            hash.update(&self.block.bytes()[..got]);
            offset += got as u64;
            if !read(got as u64) {
                return None;
            }
            if got < BLOCK {
                return Some(hash.digest128());
            }
        }
    }
}

/// Windows serves other programs' reads and writes first, for all that goes through this handle.
pub fn low_priority(handle: &Handle) {
    let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
    unsafe {
        let _ = SetFileInformationByHandle(handle.0, FileIoPriorityHintInfo, (&raw const hint).cast(), size_of_val(&hint) as u32);
    }
}

/// The number of a file's record in the NTFS file table: its ID without the reuse count in the top
/// 16 bits. Records in this order lie one after another on the disk.
pub fn record(id: u64) -> u64 {
    id & 0xFFFF_FFFF_FFFF
}

/// Tells NTFS not to record access through this handle: a time of all ones means "leave it".
/// The handle needs the right to write attributes, though nothing is written.
pub fn keep_access_time(handle: &Handle) {
    let never = FILETIME { dwLowDateTime: u32::MAX, dwHighDateTime: u32::MAX };
    unsafe {
        let _ = SetFileTime(handle.0, None, Some(&never), None);
    }
}

/// Where on the disk the file begins, in clusters, from the file system's map of it. Only metadata
/// is read. Unknown places sort last.
pub fn place(path: &str) -> u64 {
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_GET_RETRIEVAL_POINTERS;
    let path = wide(path);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let opened = unsafe {
        CreateFileW(PCWSTR(path.as_ptr()), FILE_READ_ATTRIBUTES.0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
    };
    let Ok(handle) = opened.map(Handle) else { return u64::MAX };
    // From the first cluster of the file. The answer holds its first run, and says "more data"
    // for a file in several pieces, which is fine: the first run is all that is wanted.
    let start = 0i64;
    let mut out = [0i64; 4];
    let mut returned = 0u32;
    let _ = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_GET_RETRIEVAL_POINTERS,
            Some((&raw const start).cast()),
            8,
            Some(out.as_mut_ptr().cast()),
            32,
            Some(&mut returned),
            None,
        )
    };
    // ExtentCount, StartingVcn, then NextVcn and Lcn of the first run.
    let (count, lcn) = (out[0] as u32, out[3]);
    if returned >= 32 && count > 0 && lcn >= 0 { lcn as u64 } else { u64::MAX }
}
