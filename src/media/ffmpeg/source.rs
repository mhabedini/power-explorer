//! The file as FFmpeg reads it. It is read here rather than by FFmpeg itself for two reasons: a wait
//! for the drive ends as soon as the user jumps elsewhere, and a part that is missing is noticed. A
//! download that stopped half way has its full size, but only zeros where nothing arrived, and
//! FFmpeg would read gigabytes of them in search of the next picture.

use super::layout::*;
use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io::{Cursor, ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Bytes read in one go.
pub const PART: usize = 128 << 10;
/// Fewer zeros than this in a row mean nothing, and nor do fewer than these seconds of the film.
const LEAST: u64 = 4 << 20;
const SECONDS: f64 = 3.0;

/// Where the bytes come from.
pub trait Body: Send {
    /// `Interrupted` when nothing came for a moment: it is asked again, unless the reading was ended.
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize>;
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64>;
    /// `None` for what has no end, or does not say it. Then one can only read on.
    fn size(&self) -> Option<u64>;
    /// After an error, before a jump.
    fn try_again(&mut self) {}
}

impl Body for File {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        Read::read(self, to)
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        Seek::seek(self, to)
    }

    fn size(&self) -> Option<u64> {
        self.metadata().ok().map(|m| m.len())
    }
}

impl Body for Cursor<Vec<u8>> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        Read::read(self, to)
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        Seek::seek(self, to)
    }

    fn size(&self) -> Option<u64> {
        Some(self.get_ref().len() as u64)
    }
}

pub struct Source {
    body: Box<dyn Body>,
    size: u64,
    /// Zeros in a row up to here, and how many mean that a part is missing.
    empty: u64,
    most: u64,
    /// Zeros count only while one packet is searched for: silence in a sound file is zeros too.
    each: bool,
    /// A missing part was met. Nothing more is read until the next jump.
    pub hole: bool,
    /// Any of these ends the reading.
    pub halt: Vec<Arc<AtomicBool>>,
}

impl Source {
    pub fn open(path: &str, stop: &Arc<AtomicBool>) -> Result<Self, i32> {
        let code = |e: std::io::Error| match e.kind() {
            ErrorKind::NotFound | ErrorKind::InvalidFilename => AVERROR_ENOENT,
            ErrorKind::PermissionDenied => AVERROR_EACCES,
            // Another program has it open for itself alone.
            _ if e.raw_os_error() == Some(32) => AVERROR_EACCES,
            _ => AVERROR_EIO,
        };
        let file = File::open(path).map_err(code)?;
        file.metadata().map_err(code)?;
        Ok(Self { most: 16 * LEAST, ..Self::of(Box::new(file), vec![stop.clone()]) })
    }

    /// What arrives while it plays is waited for, so zeros in it are no hole.
    pub fn of(body: Box<dyn Body>, halt: Vec<Arc<AtomicBool>>) -> Self {
        Self { size: body.size().unwrap_or(0), body, empty: 0, most: u64::MAX, each: false, hole: false, halt }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Whether one can go anywhere in it.
    pub fn is_whole(&self) -> bool {
        self.body.size().is_some()
    }

    pub fn most(&self) -> u64 {
        self.most
    }

    /// Once the length of the film is known.
    pub fn measure(&mut self, seconds: Option<f64>, pictures: bool) {
        if self.most == u64::MAX {
            return;
        }
        let share = seconds.filter(|s| *s > 0.0).map_or(0.0, |s| self.size as f64 * SECONDS / s);
        self.most = LEAST.max(share as u64);
        self.each = !pictures;
    }

    /// Before a jump.
    pub fn start_over(&mut self) {
        (self.empty, self.hole) = (0, false);
        self.body.try_again();
    }

    /// Before each packet.
    pub fn next_packet(&mut self) {
        if self.each {
            self.empty = 0;
        }
    }

    pub fn halted(&self) -> bool {
        self.halt.iter().any(|h| h.load(Relaxed))
    }

    fn read(&mut self, to: &mut [u8]) -> c_int {
        if self.hole || self.halted() {
            return AVERROR_EXIT;
        }
        let count = loop {
            match self.body.read(to) {
                Ok(n) => break n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {
                    if self.halted() {
                        return AVERROR_EXIT;
                    }
                }
                Err(_) => return AVERROR_EIO,
            }
        };
        if count == 0 {
            return AVERROR_EOF;
        }
        match to[..count].iter().rposition(|b| *b != 0) {
            Some(last) => self.empty = (count - 1 - last) as u64,
            None => self.empty += count as u64,
        }
        if self.empty >= self.most {
            self.hole = true;
            return AVERROR_EXIT;
        }
        count as c_int
    }

    fn seek(&mut self, to: i64, whence: c_int) -> i64 {
        let to = match whence & !AVSEEK_FORCE {
            AVSEEK_SIZE => {
                // It may still grow.
                let Some(size) = self.body.size() else { return AVERROR_EIO as i64 };
                self.size = size;
                return size as i64;
            }
            0 if to >= 0 => SeekFrom::Start(to as u64),
            1 => SeekFrom::Current(to),
            2 => SeekFrom::End(to),
            _ => return AVERROR_EIO as i64,
        };
        self.body.seek(to).map_or(AVERROR_EIO as i64, |at| at as i64)
    }
}

/// `source` is a [`Source`] that nothing else uses during the call.
pub unsafe extern "C" fn read(source: *mut c_void, to: *mut u8, size: c_int) -> c_int {
    unsafe { (*(source as *mut Source)).read(std::slice::from_raw_parts_mut(to, size.max(0) as usize)) }
}

/// As [`read`].
pub unsafe extern "C" fn seek(source: *mut c_void, to: i64, whence: c_int) -> i64 {
    unsafe { (*(source as *mut Source)).seek(to, whence) }
}
