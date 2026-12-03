//! Checksums, by the functions of Windows: whether a file came as its maker published it.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_MD5_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash,
    BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sum {
    Sha256,
    Sha1,
    Md5,
}

impl Sum {
    pub fn name(self) -> &'static str {
        match self {
            Sum::Sha256 => "SHA-256",
            Sum::Sha1 => "SHA-1",
            Sum::Md5 => "MD5",
        }
    }

    fn handle(self) -> BCRYPT_ALG_HANDLE {
        match self {
            Sum::Sha256 => BCRYPT_SHA256_ALG_HANDLE,
            Sum::Sha1 => BCRYPT_SHA1_ALG_HANDLE,
            Sum::Md5 => BCRYPT_MD5_ALG_HANDLE,
        }
    }

    fn bytes(self) -> usize {
        match self {
            Sum::Sha256 => 32,
            Sum::Sha1 => 20,
            Sum::Md5 => 16,
        }
    }

    /// Which one a text is, by its length. Sites write the name of the file behind it.
    pub fn read(text: &str) -> Option<(Sum, String)> {
        let word = text.split(|c: char| !c.is_ascii_hexdigit()).find(|w| matches!(w.len(), 32 | 40 | 64))?;
        let kind = [Sum::Sha256, Sum::Sha1, Sum::Md5].into_iter().find(|k| k.bytes() * 2 == word.len())?;
        Some((kind, word.to_ascii_lowercase()))
    }
}

struct Hash(BCRYPT_HASH_HANDLE);

impl Drop for Hash {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

/// Counts a checksum piece by piece.
pub struct Counter(Hash, Sum);

// Windows lets any thread use it, one at a time.
unsafe impl Send for Counter {}

impl Counter {
    pub fn new(kind: Sum) -> Option<Self> {
        let mut hash = Hash(Default::default());
        unsafe { BCryptCreateHash(kind.handle(), &mut hash.0, None, None, 0) }.ok().ok()?;
        Some(Self(hash, kind))
    }

    pub fn add(&mut self, bytes: &[u8]) -> Option<()> {
        unsafe { BCryptHashData(self.0.0, bytes, 0) }.ok().ok()
    }

    pub fn end(self) -> Option<String> {
        let mut out = vec![0; self.1.bytes()];
        unsafe { BCryptFinishHash(self.0.0, &mut out, 0) }.ok().ok()?;
        Some(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// The checksum of a file, or `None` when it cannot be read or `go_on` says no.
pub fn of(file: &Path, kind: Sum, mut go_on: impl FnMut(u64) -> bool) -> Option<String> {
    let mut file = File::open(file).ok()?;
    let mut counter = Counter::new(kind)?;
    let mut buffer = vec![0; 1 << 20];
    let mut read = 0;
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        counter.add(&buffer[..n])?;
        read += n as u64;
        if !go_on(read) {
            return None;
        }
    }
    counter.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sums() {
        let folder = crate::scratch::Scratch::new("sums");
        let file = folder.join("abc");
        std::fs::write(&file, "abc").unwrap();
        for (kind, sum) in [
            (Sum::Sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (Sum::Sha1, "a9993e364706816aba3e25717850c26c9cd0d89d"),
            (Sum::Md5, "900150983cd24fb0d6963f7d28e17f72"),
        ] {
            assert_eq!(of(&file, kind, |_| true).as_deref(), Some(sum));
            assert_eq!(Sum::read(&format!("{}: {} *file.zip", kind.name(), sum.to_uppercase())), Some((kind, sum.to_owned())));
        }
        assert_eq!(of(&file, Sum::Md5, |_| false), None);
        assert_eq!(Sum::read("abc"), None);
    }
}
