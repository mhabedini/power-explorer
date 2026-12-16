//! What 7-Zip reads from and writes to: files, files in several parts, and streams that only go
//! forwards. A stream that is unpacked on the way is read as if it lay on the drive.

use super::seven::com::*;
use std::fs::File;
use std::io::{self, Error, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use windows_core::{HRESULT, Interface, implement};

pub fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

pub trait Target: Write + Seek + Send {
    fn cut(&mut self, size: u64) -> io::Result<()>;
}

impl Target for File {
    fn cut(&mut self, size: u64) -> io::Result<()> {
        self.set_len(size)
    }
}

/// The last thing that went wrong with a file, as 7-Zip only passes numbers on.
pub type Wrong = Arc<Mutex<Option<Error>>>;

fn code(e: &Error) -> HRESULT {
    match e.raw_os_error() {
        Some(n) if n > 0 => HRESULT(0x8007_0000_u32 as i32 | (n & 0xFFFF)),
        _ if e.kind() == ErrorKind::Interrupted => ABORT,
        _ => FAIL,
    }
}

fn note(wrong: &Wrong, e: Error) -> HRESULT {
    let code = code(&e);
    lock(wrong).get_or_insert(e);
    code
}

// --- What 7-Zip reads ---

#[implement(IInStream, IStreamGetSize)]
struct In {
    from: Mutex<Box<dyn Source>>,
    wrong: Wrong,
}

impl ISequentialInStream_Impl for In_Impl {
    unsafe fn Read(&self, data: *mut u8, size: u32, done: *mut u32) -> HRESULT {
        unsafe { read(&mut **lock(&self.from), &self.wrong, data, size, done) }
    }
}

unsafe fn read<R: Read + ?Sized>(from: &mut R, wrong: &Wrong, data: *mut u8, size: u32, done: *mut u32) -> HRESULT {
    unsafe {
        if !done.is_null() {
            *done = 0;
        }
        if size == 0 {
            return OK;
        }
        let into = std::slice::from_raw_parts_mut(data, size as usize);
        match from.read(into) {
            Ok(n) => {
                if !done.is_null() {
                    *done = n as u32;
                }
                OK
            }
            Err(e) => note(wrong, e),
        }
    }
}

fn seek_from(offset: i64, from: u32) -> Option<SeekFrom> {
    match from {
        0 => Some(SeekFrom::Start(offset as u64)),
        1 => Some(SeekFrom::Current(offset)),
        2 => Some(SeekFrom::End(offset)),
        _ => None,
    }
}

unsafe fn seek<S: Seek + ?Sized>(what: &mut S, wrong: &Wrong, offset: i64, from: u32, at: *mut u64) -> HRESULT {
    let Some(to) = seek_from(offset, from) else { return INVALID };
    match what.seek(to) {
        Ok(new) => {
            if !at.is_null() {
                unsafe { *at = new };
            }
            OK
        }
        // Damaged archives ask for places before the beginning. That is no fault of the drive.
        Err(e) if e.kind() == ErrorKind::InvalidInput || e.raw_os_error() == Some(131) => HRESULT(0x8007_0083_u32 as i32),
        Err(e) => note(wrong, e),
    }
}

impl IInStream_Impl for In_Impl {
    unsafe fn Seek(&self, offset: i64, from: u32, at: *mut u64) -> HRESULT {
        unsafe { seek(&mut **lock(&self.from), &self.wrong, offset, from, at) }
    }
}

impl IStreamGetSize_Impl for In_Impl {
    unsafe fn GetSize(&self, size: *mut u64) -> HRESULT {
        let mut from = lock(&self.from);
        let found = from.stream_position().and_then(|at| {
            let end = from.seek(SeekFrom::End(0))?;
            from.seek(SeekFrom::Start(at))?;
            Ok(end)
        });
        match found {
            Ok(end) => {
                unsafe { *size = end };
                OK
            }
            Err(e) => note(&self.wrong, e),
        }
    }
}

pub fn input(from: Box<dyn Source>, wrong: &Wrong) -> IInStream {
    In { from: Mutex::new(from), wrong: wrong.clone() }.into()
}

#[implement(ISequentialInStream)]
struct InOnce {
    from: Mutex<Box<dyn Read + Send>>,
    wrong: Wrong,
}

impl ISequentialInStream_Impl for InOnce_Impl {
    unsafe fn Read(&self, data: *mut u8, size: u32, done: *mut u32) -> HRESULT {
        unsafe { read(&mut **lock(&self.from), &self.wrong, data, size, done) }
    }
}

/// One that is read from its start to its end.
pub fn input_once(from: Box<dyn Read + Send>, wrong: &Wrong) -> ISequentialInStream {
    InOnce { from: Mutex::new(from), wrong: wrong.clone() }.into()
}

// --- What 7-Zip writes ---

unsafe fn write<W: Write + ?Sized>(to: &mut W, wrong: &Wrong, data: *const u8, size: u32, done: *mut u32) -> HRESULT {
    unsafe {
        if !done.is_null() {
            *done = 0;
        }
        if size == 0 {
            return OK;
        }
        match to.write_all(std::slice::from_raw_parts(data, size as usize)) {
            Ok(()) => {
                if !done.is_null() {
                    *done = size;
                }
                OK
            }
            Err(e) => note(wrong, e),
        }
    }
}

#[implement(ISequentialOutStream)]
struct OutOnce {
    to: Mutex<Box<dyn Write + Send>>,
    wrong: Wrong,
}

impl ISequentialOutStream_Impl for OutOnce_Impl {
    unsafe fn Write(&self, data: *const u8, size: u32, done: *mut u32) -> HRESULT {
        unsafe { write(&mut **lock(&self.to), &self.wrong, data, size, done) }
    }
}

pub fn output_once(to: Box<dyn Write + Send>, wrong: &Wrong) -> ISequentialOutStream {
    OutOnce { to: Mutex::new(to), wrong: wrong.clone() }.into()
}

#[implement(IOutStream)]
struct Out {
    to: Mutex<Box<dyn Target>>,
    wrong: Wrong,
}

impl ISequentialOutStream_Impl for Out_Impl {
    unsafe fn Write(&self, data: *const u8, size: u32, done: *mut u32) -> HRESULT {
        unsafe { write(&mut **lock(&self.to), &self.wrong, data, size, done) }
    }
}

impl IOutStream_Impl for Out_Impl {
    unsafe fn Seek(&self, offset: i64, from: u32, at: *mut u64) -> HRESULT {
        unsafe { seek(&mut **lock(&self.to), &self.wrong, offset, from, at) }
    }

    unsafe fn SetSize(&self, size: u64) -> HRESULT {
        lock(&self.to).cut(size).map_or_else(|e| note(&self.wrong, e), |()| OK)
    }
}

pub fn output(to: Box<dyn Target>, wrong: &Wrong) -> IOutStream {
    Out { to: Mutex::new(to), wrong: wrong.clone() }.into()
}

// --- What 7-Zip gives to read ---

/// Objects of 7-Zip may be used by any thread, though only by one at a time.
pub struct Free<T>(pub T);
unsafe impl<T> Send for Free<T> {}

impl<T: Clone> Free<T> {
    pub fn again(&self) -> Self {
        Self(self.0.clone())
    }
}

/// A file inside an archive that can be read anywhere.
pub struct Inner(pub Free<IInStream>);

impl Read for Inner {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut done = 0;
        let size = into.len().min(1 << 30) as u32;
        unsafe { self.0.0.Read(into.as_mut_ptr(), size, &mut done) }.ok().map_err(|e| Error::other(e.message()))?;
        Ok(done as usize)
    }
}

impl Seek for Inner {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (offset, from) = match to {
            SeekFrom::Start(n) => (n as i64, 0),
            SeekFrom::Current(n) => (n, 1),
            SeekFrom::End(n) => (n, 2),
        };
        let mut at = 0;
        unsafe { self.0.0.Seek(offset, from, &mut at) }.ok().map_err(|_| Error::from(ErrorKind::InvalidInput))?;
        Ok(at)
    }
}

impl Inner {
    /// Takes what an archive gave for reading a file in it.
    ///
    /// # Safety
    /// `raw` is a stream that 7-Zip gave, or null.
    pub unsafe fn take(raw: Pointer) -> Option<Self> {
        if raw.is_null() {
            return None;
        }
        let once = unsafe { ISequentialInStream::from_raw(raw) };
        Some(Self(Free(once.cast().ok()?)))
    }
}

// --- Files in parts ---

/// Counts how far a file has been read.
#[derive(Clone, Default)]
pub struct Meter(Arc<AtomicU64>);

impl Meter {
    pub fn at(&self) -> u64 {
        self.0.load(Relaxed)
    }
}

/// One file, or several that belong together, read as one.
pub struct Parts {
    files: Vec<(File, u64)>,
    at: u64,
    /// Which file was read last, and where its next byte is.
    last: (usize, u64),
    meter: Meter,
}

impl Parts {
    pub fn open(paths: &[PathBuf], meter: &Meter) -> io::Result<Self> {
        let files = paths.iter().map(|p| File::open(p).and_then(|f| f.metadata().map(|m| (f, m.len())))).collect::<io::Result<Vec<_>>>()?;
        Ok(Self { files, at: 0, last: (usize::MAX, 0), meter: meter.clone() })
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.1).sum()
    }
}

impl Read for Parts {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut start = 0;
        for (i, (file, size)) in self.files.iter_mut().enumerate() {
            if self.at < start + *size {
                let inside = self.at - start;
                if self.last != (i, inside) {
                    file.seek(SeekFrom::Start(inside))?;
                }
                let most = into.len().min((*size - inside).min(1 << 30) as usize);
                let n = file.read(&mut into[..most])?;
                self.at += n as u64;
                self.last = (i, inside + n as u64);
                self.meter.0.store(self.at, Relaxed);
                return Ok(n);
            }
            start += *size;
        }
        Ok(0)
    }
}

impl Seek for Parts {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.size().checked_add_signed(n),
        };
        self.at = new.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// Writes one file after another, each of at most `most` bytes: `name.001`, `name.002` and so on.
pub struct Splitter {
    base: PathBuf,
    most: u64,
    files: Vec<File>,
    at: u64,
    size: u64,
    made: Arc<Mutex<Vec<PathBuf>>>,
}

impl Splitter {
    /// `made` gets the names of the files, also when it breaks off.
    pub fn new(base: &Path, most: u64, made: &Arc<Mutex<Vec<PathBuf>>>) -> Self {
        Self { base: base.to_owned(), most: most.max(1 << 16), files: Vec::new(), at: 0, size: 0, made: made.clone() }
    }

    pub fn part(base: &Path, number: usize) -> PathBuf {
        let mut name = base.as_os_str().to_owned();
        name.push(format!(".{number:03}"));
        name.into()
    }

    fn file(&mut self, number: usize) -> io::Result<&mut File> {
        while self.files.len() <= number {
            // One that lies before the end is as long as all others.
            if let Some(last) = self.files.last() {
                last.set_len(self.most)?;
            }
            let path = Self::part(&self.base, self.files.len() + 1);
            self.files.push(File::options().read(true).write(true).create_new(true).open(&path)?);
            lock(&self.made).push(path);
        }
        Ok(&mut self.files[number])
    }
}

impl Write for Splitter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let (number, inside) = ((self.at / self.most) as usize, self.at % self.most);
        let most = data.len().min((self.most - inside).min(1 << 30) as usize);
        let file = self.file(number)?;
        file.seek(SeekFrom::Start(inside))?;
        let n = file.write(&data[..most])?;
        self.at += n as u64;
        self.size = self.size.max(self.at);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Splitter {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
        };
        self.at = new.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl Target for Splitter {
    fn cut(&mut self, size: u64) -> io::Result<()> {
        let keep = size.div_ceil(self.most).max(1) as usize;
        self.file(keep - 1)?;
        while self.files.len() > keep {
            self.files.pop();
            if let Some(path) = lock(&self.made).pop() {
                std::fs::remove_file(path)?;
            }
        }
        self.files[keep - 1].set_len(size - (keep as u64 - 1) * self.most)?;
        self.size = size;
        Ok(())
    }
}

// --- From one that writes to one that reads ---

const PIECE: usize = 1 << 18;

/// The writing end. Dropping it without [`Feed::end`] says that all is there.
pub struct Feed {
    to: SyncSender<io::Result<Vec<u8>>>,
    piece: Vec<u8>,
}

impl Feed {
    fn send(&mut self) -> io::Result<()> {
        if self.piece.is_empty() {
            return Ok(());
        }
        let piece = std::mem::replace(&mut self.piece, Vec::with_capacity(PIECE));
        self.to.send(Ok(piece)).map_err(|_| Error::new(ErrorKind::Interrupted, "nobody reads any more"))
    }

    /// Passes on how it ended.
    pub fn end(mut self, how: io::Result<()>) {
        let _ = self.send();
        if let Err(e) = how {
            let _ = self.to.send(Err(e));
        }
    }
}

impl Write for Feed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = data.len().min(PIECE - self.piece.len());
        self.piece.extend_from_slice(&data[..n]);
        if self.piece.len() == PIECE {
            self.send()?;
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        let _ = self.send();
    }
}

pub struct Tap {
    from: Option<Receiver<io::Result<Vec<u8>>>>,
    piece: Vec<u8>,
    at: usize,
    /// Who writes. It is waited for, as it uses the archive that the next one needs.
    writer: Option<std::thread::JoinHandle<()>>,
}

impl Read for Tap {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.at == self.piece.len() {
            match self.from.as_ref().and_then(|f| f.recv().ok()) {
                Some(Ok(piece)) => (self.piece, self.at) = (piece, 0),
                Some(Err(e)) => return Err(e),
                None => return Ok(0),
            }
        }
        let n = into.len().min(self.piece.len() - self.at);
        into[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        drop(self.from.take());
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

pub fn pipe() -> (Feed, Tap) {
    let (to, from) = sync_channel(4);
    (Feed { to, piece: Vec::with_capacity(PIECE) }, Tap { from: Some(from), piece: Vec::new(), at: 0, writer: None })
}

/// Reads what `write` writes on a thread of its own.
pub fn piped(write: impl FnOnce(Feed) + Send + 'static) -> Tap {
    let (feed, mut tap) = pipe();
    tap.writer = Some(std::thread::spawn(move || write(feed)));
    tap
}

// --- A stream that only goes forwards, read as a file ---

type Again = Box<dyn FnMut() -> io::Result<Box<dyn Read + Send>> + Send>;

/// Going forwards skips, and going back begins anew. Those who read a `.tar` in order never go back.
pub struct Rewind {
    again: Again,
    now: Option<Box<dyn Read + Send>>,
    /// Where the stream is, and where the next byte is wanted.
    at: u64,
    want: u64,
    size: Option<u64>,
}

/// Nobody knows how long it is before its end.
const ENDLESS: u64 = 1 << 60;

impl Rewind {
    pub fn new(again: Again) -> Self {
        Self { again, now: None, at: 0, want: 0, size: None }
    }
}

impl Read for Rewind {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.size.is_some_and(|s| self.want >= s) {
            return Ok(0);
        }
        if self.now.is_none() || self.want < self.at {
            // The old one ends first.
            self.now = None;
            (self.now, self.at) = (Some((self.again)()?), 0);
        }
        let now = self.now.as_mut().unwrap();
        if self.want > self.at {
            let skipped = io::copy(&mut now.take(self.want - self.at), &mut io::sink())?;
            self.at += skipped;
            if self.at < self.want {
                self.size = Some(self.at);
                return Ok(0);
            }
        }
        let n = now.read(into)?;
        if n == 0 && !into.is_empty() {
            self.size = Some(self.at);
        }
        self.at += n as u64;
        self.want = self.at;
        Ok(n)
    }
}

impl Seek for Rewind {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.want.checked_add_signed(n),
            SeekFrom::End(n) => self.size.unwrap_or(ENDLESS).checked_add_signed(n),
        };
        self.want = new.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.want)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    #[test]
    fn parts_are_one_file() {
        let folder = crate::scratch::Scratch::new("archive parts");
        let whole = numbers(300_000);
        let made = Arc::default();
        let base = folder.join("a.7z");
        let mut out = Splitter::new(&base, 70_000, &made);
        out.write_all(&[0; 32]).unwrap();
        out.write_all(&whole[32..]).unwrap();
        // The beginning is written last, as 7z does it.
        out.seek(SeekFrom::Start(0)).unwrap();
        out.write_all(&whole[..32]).unwrap();
        drop(out);
        let files = lock(&made).clone();
        assert_eq!(files.len(), 5);
        assert_eq!(files[4], folder.join("a.7z.005"));
        assert_eq!(std::fs::metadata(&files[0]).unwrap().len(), 70_000);
        let meter = Meter::default();
        let mut parts = Parts::open(&files, &meter).unwrap();
        let mut got = Vec::new();
        parts.read_to_end(&mut got).unwrap();
        assert!(got == whole && meter.at() == 300_000);
        parts.seek(SeekFrom::End(-230_010)).unwrap();
        let mut some = [0; 20];
        parts.read_exact(&mut some).unwrap();
        assert_eq!(some, whole[69_990..70_010]);
        assert!(parts.seek(SeekFrom::Current(-1 << 40)).is_err());
    }

    #[test]
    fn a_stream_is_read_like_a_file() {
        let begun = Arc::new(AtomicU64::new(0));
        let count = begun.clone();
        let mut file = Rewind::new(Box::new(move || {
            count.fetch_add(1, Relaxed);
            Ok(Box::new(piped(|mut feed| {
                let how = feed.write_all(&numbers(700_000));
                feed.end(how);
            })))
        }));
        let whole = numbers(700_000);
        let mut some = [0; 1000];
        for at in [0usize, 5000, 400_000, 698_999] {
            file.seek(SeekFrom::Start(at as u64)).unwrap();
            file.read_exact(&mut some).unwrap();
            assert_eq!(some, whole[at..at + 1000]);
        }
        assert_eq!(begun.load(Relaxed), 1);
        assert_eq!(file.read(&mut some).unwrap(), 1);
        assert_eq!(file.read(&mut some).unwrap(), 0);
        file.seek(SeekFrom::Start(3)).unwrap();
        file.read_exact(&mut some).unwrap();
        assert_eq!((some[0], begun.load(Relaxed)), (whole[3], 2));
        file.seek(SeekFrom::Start(9_000_000)).unwrap();
        assert_eq!(file.read(&mut some).unwrap(), 0);
        // What went wrong while writing is told to the reader.
        let mut broken = piped(|mut feed| {
            let _ = feed.write_all(b"half");
            feed.end(Err(Error::other("damaged")));
        });
        let mut got = Vec::new();
        assert_eq!(broken.read_to_end(&mut got).unwrap_err().to_string(), "damaged");
        assert_eq!(got, b"half");
    }
}
