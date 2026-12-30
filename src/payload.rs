//! The files that go with the program: the libraries of FFmpeg and 7-Zip, and their licences. An
//! installed program has them in two folders beside it. Right beside it are our own library for File Explorer, the licences
//! of what is compiled in, and that of the program itself. The setup is one file, so there they are packed and joined to the
//! end of the program, where Windows does not mind them.

use crate::archives::seven;
use crate::explorer::in_windows::LIBRARY;
use crate::media::ffmpeg::{FILES, FOLDER};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::Compression::{
    COMPRESS_ALGORITHM_LZMS, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, CloseCompressor, CloseDecompressor, Compress, CreateCompressor,
    CreateDecompressor, Decompress, SetCompressorInformation,
};
use xxhash_rust::xxh3::xxh3_64;

pub const LICENCE: &str = "LICENSE.txt";
/// 7-Zip as it was given out by its maker.
const SEVEN: &str = seven::FOLDER;
const SEVEN_FILES: [&str; 3] = ["7z.dll", "7z.sfx", SEVEN_LICENCE];
/// Both licences have the same name in their folders.
const SEVEN_LICENCE: &str = "7zip-LICENSE.txt";
/// The licences of the crates in the program, written by `src/licences.rs`.
pub const OTHERS: &str = "third-party-licences.txt";
/// The licence of the program itself, put together by `build.rs`. FFmpeg's has the usual name.
pub const OWN: &str = "PowerExplorer-LICENSE.txt";

/// Where a file of the payload belongs, from the folder of the program.
pub fn home(name: &str) -> PathBuf {
    match name {
        SEVEN_LICENCE => Path::new(SEVEN).join(LICENCE),
        n if SEVEN_FILES.contains(&n) => Path::new(SEVEN).join(n),
        LIBRARY | OTHERS | OWN => name.into(),
        n => Path::new(FOLDER).join(n),
    }
}

fn names() -> impl Iterator<Item = &'static str> {
    FILES.into_iter().chain([LICENCE]).chain(SEVEN_FILES).chain([LIBRARY, OTHERS, OWN])
}
const MARK: &[u8; 16] = b"ToolboxPayload 1";
/// The mark, and the lengths of the program, of the list and of what is packed.
const END: u64 = 16 + 3 * 8;

/// One file of the payload.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Item {
    pub name: String,
    pub size: u64,
    hash: String,
}

impl Item {
    fn of(name: &str, bytes: &[u8]) -> Self {
        Self { name: name.to_owned(), size: bytes.len() as u64, hash: Self::hash(bytes) }
    }

    fn hash(bytes: &[u8]) -> String {
        format!("{:016x}", xxh3_64(bytes))
    }

    /// The file is there already, whole.
    pub fn is_at(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|m| m.len() == self.size) && std::fs::read(path).is_ok_and(|b| Self::hash(&b) == self.hash)
    }
}

/// Where the files of a program come from.
pub enum Payload {
    /// From the folders beside it.
    Folder(PathBuf),
    /// From the end of its own file.
    Packed { file: PathBuf, program: u64, list: Vec<Item>, packed: u64 },
}

impl Payload {
    /// Of the program or setup at `exe`. `None` when it came without.
    pub fn of(exe: &Path) -> Option<Self> {
        if let Some(packed) = Self::packed(exe) {
            return Some(packed);
        }
        let folder = exe.parent()?.to_owned();
        names().all(|f| folder.join(home(f)).is_file()).then_some(Self::Folder(folder))
    }

    fn packed(exe: &Path) -> Option<Self> {
        let mut file = File::open(exe).ok()?;
        let whole = file.seek(SeekFrom::End(0)).ok()?;
        file.seek(SeekFrom::Start(whole.checked_sub(END)?)).ok()?;
        let mut end = [0u8; END as usize];
        file.read_exact(&mut end).ok()?;
        let number = |i: usize| u64::from_le_bytes(end[16 + i * 8..24 + i * 8].try_into().unwrap());
        let (program, list, packed) = (number(0), number(1), number(2));
        if !end.starts_with(MARK) || list > 1 << 20 || [program, list, packed, END].iter().try_fold(0u64, |a, b| a.checked_add(*b)) != Some(whole) {
            return None;
        }
        let mut names = vec![0u8; list as usize];
        file.seek(SeekFrom::Start(program)).ok()?;
        file.read_exact(&mut names).ok()?;
        let list: Vec<Item> = serde_json::from_slice(&names).ok()?;
        // A name is only a name, never a way out of the folder.
        let plain = |n: &str| !n.is_empty() && !n.contains(['/', '\\', ':']) && n != "..";
        list.iter().all(|i| plain(&i.name)).then(|| Self::Packed { file: exe.to_owned(), program, list, packed })
    }

    /// The bytes of the program itself in its file.
    pub fn program(&self) -> Option<u64> {
        match self {
            Self::Folder(_) => None,
            Self::Packed { program, .. } => Some(*program),
        }
    }

    /// What it holds. Of a folder this reads the files.
    pub fn list(&self) -> Result<Vec<Item>> {
        match self {
            Self::Packed { list, .. } => Ok(list.clone()),
            Self::Folder(folder) => Ok(read_folder(folder)?.iter().map(|(n, b)| Item::of(n, b)).collect()),
        }
    }

    /// Gives each file that `wanted` says yes to, to `put`.
    pub fn unpack(&self, wanted: impl Fn(&Item) -> bool, mut put: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
        match self {
            Self::Folder(folder) => {
                for (name, bytes) in read_folder(folder)? {
                    if wanted(&Item::of(&name, &bytes)) {
                        put(&name, &bytes)?;
                    }
                }
            }
            Self::Packed { file, program, list, packed } => {
                let wanted: Vec<bool> = list.iter().map(wanted).collect();
                if !wanted.contains(&true) {
                    return Ok(());
                }
                let mut file = File::open(file)?;
                let names = file.metadata()?.len() - END - packed - program;
                file.seek(SeekFrom::Start(program + names))?;
                let mut bytes = vec![0u8; *packed as usize];
                file.read_exact(&mut bytes)?;
                let whole = expand(&bytes, list.iter().map(|i| i.size).sum::<u64>() as usize)?;
                let mut from = 0;
                for (item, wanted) in list.iter().zip(wanted) {
                    let bytes = &whole[from..from + item.size as usize];
                    from += bytes.len();
                    if Item::hash(bytes) != item.hash {
                        return Err(Error::new(ErrorKind::InvalidData, "the setup file is damaged"));
                    }
                    if wanted {
                        put(&item.name, bytes)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn read_folder(folder: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    names().map(|name| Ok((name.to_owned(), std::fs::read(folder.join(home(name)))?))).collect()
}

/// `--pack`: writes the setup, which is this program with the files beside it joined on.
pub fn pack(to: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let files = read_folder(exe.parent().unwrap_or(Path::new("")))?;
    join(&exe, &files, to)
}

pub fn join(exe: &Path, files: &[(String, Vec<u8>)], to: &Path) -> Result<()> {
    let program = std::fs::read(exe)?;
    let list = serde_json::to_vec(&files.iter().map(|(n, b)| Item::of(n, b)).collect::<Vec<_>>())?;
    let packed = shrink(&files.iter().map(|(_, b)| b.as_slice()).collect::<Vec<_>>().concat())?;
    let mut out = File::create(to)?;
    out.write_all(&program)?;
    out.write_all(&list)?;
    out.write_all(&packed)?;
    out.write_all(MARK)?;
    for length in [program.len(), list.len(), packed.len()] {
        out.write_all(&(length as u64).to_le_bytes())?;
    }
    out.sync_all()
}

/// For a setup that runs the program without installing it: the folder with the files, unpacked
/// among the temporary files the first time.
pub fn unpacked() -> Option<PathBuf> {
    let payload = Payload::packed(&std::env::current_exe().ok()?)?;
    let list = payload.list().ok()?;
    let name = Item::hash(list.iter().map(|i| i.hash.as_str()).collect::<String>().as_bytes());
    let folder = std::env::temp_dir().join("Windows Toolbox").join(name);
    std::fs::create_dir_all(&folder).ok()?;
    let put = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes);
    // A copy that is already open is in use by another window, and is whole then.
    // File Explorer is only given a library that stays, which one among the temporary files does not.
    let missing = |item: &Item| item.name != LIBRARY && !item.is_at(&folder.join(&item.name));
    payload.unpack(missing, put).ok()?;
    Some(folder)
}

// --- Windows' own compression, the one of its updates ---

fn problem(e: windows::core::Error) -> Error {
    Error::other(e.message())
}

fn shrink(bytes: &[u8]) -> Result<Vec<u8>> {
    // The larger the blocks, the more it finds that is alike.
    let block: u32 = 64 << 20;
    let mut handle = Default::default();
    unsafe {
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut handle).map_err(problem)?;
        let _ = SetCompressorInformation(handle, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, (&raw const block).cast(), 4);
        let mut out = vec![0u8; bytes.len() + bytes.len() / 8 + 4096];
        let mut size = 0;
        let done = Compress(handle, Some(bytes.as_ptr().cast()), bytes.len(), Some(out.as_mut_ptr().cast()), out.len(), &mut size);
        let _ = CloseCompressor(handle);
        done.map_err(problem)?;
        out.truncate(size);
        Ok(out)
    }
}

fn expand(bytes: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut handle = Default::default();
    unsafe {
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut handle).map_err(problem)?;
        let mut out = vec![0u8; size];
        let mut got = 0;
        let done = Decompress(handle, Some(bytes.as_ptr().cast()), bytes.len(), Some(out.as_mut_ptr().cast()), out.len(), Some(&mut got));
        let _ = CloseDecompressor(handle);
        done.map_err(problem)?;
        if got == size { Ok(out) } else { Err(ErrorKind::InvalidData.into()) }
    }
}

/// The folders for the libraries.
pub const FOLDERS: [&str; 2] = [FOLDER, SEVEN];

/// Everything that a setup put beside the program and into the folders for the libraries, also an older one.
pub fn installed_in(program: &Path) -> Vec<PathBuf> {
    let ours = |p: &PathBuf, starts: &[&str], ends: &[&str]| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        name == LICENCE.to_ascii_lowercase() || starts.iter().any(|s| name.starts_with(s)) && ends.iter().any(|e| name.ends_with(e))
    };
    let all = |folder: &str| std::fs::read_dir(program.join(folder)).into_iter().flatten().flatten().map(|e| e.path());
    let mut found: Vec<PathBuf> = all(FOLDER).filter(|p| ours(p, &["av", "sw"], &[".dll", ".new"])).collect();
    found.extend(all(SEVEN).filter(|p| ours(p, &["7z", "license"], &[".dll", ".sfx", ".new"])));
    for own in [LIBRARY, OTHERS, OWN].map(|name| program.join(name)) {
        found.extend([own.with_extension("new"), own].into_iter().filter(|p| p.is_file()));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_joined_comes_apart() {
        let folder = crate::scratch::Scratch::new("payload");
        std::fs::create_dir_all(&folder).unwrap();
        let (exe, setup) = (folder.join("program.exe"), folder.join("setup.exe"));
        std::fs::write(&exe, "the program").unwrap();
        assert!(Payload::of(&exe).is_none());
        let files = vec![("a.dll".to_owned(), vec![7u8; 300_000]), ("LICENSE.txt".to_owned(), b"free".to_vec())];
        join(&exe, &files, &setup).unwrap();
        assert!(std::fs::metadata(&setup).unwrap().len() < 100_000);

        let payload = Payload::of(&setup).unwrap();
        assert_eq!(payload.program(), Some(11));
        let mut got = Vec::new();
        let mut put = |name: &str, bytes: &[u8]| {
            got.push((name.to_owned(), bytes.to_vec()));
            Ok(())
        };
        payload.unpack(|_| true, &mut put).unwrap();
        assert_eq!(got, files);

        // A changed byte is noticed, and a name that leads elsewhere is refused.
        let mut bytes = std::fs::read(&setup).unwrap();
        let middle = bytes.len() - END as usize - 20;
        bytes[middle] ^= 0xFF;
        std::fs::write(&setup, &bytes).unwrap();
        assert!(Payload::of(&setup).unwrap().unpack(|_| true, |_, _| Ok(())).is_err());
        join(&exe, &[("..\\a.dll".to_owned(), vec![1])], &setup).unwrap();
        assert!(Payload::of(&setup).is_none());
    }
}
