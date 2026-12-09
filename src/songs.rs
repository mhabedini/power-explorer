//! Songs that a page in the browser made itself, for which there is no link. The extension hands over their bytes, a
//! stretch after the other. They wait here until the user has said where they go, and at most a day.

use crate::media::ffmpeg::{self, AV_NOPTS_VALUE, AVMEDIA_TYPE_AUDIO, Input, Packet, Writer};
use crate::media::web;
use crate::places;
use serde::Deserialize;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// What the links of them begin with.
const MADE: &str = "made:";
/// The extension keeps no more of one.
const MOST: u64 = 64 << 20;

/// A stretch of one.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Part {
    id: String,
    from: u64,
    /// The bytes, in letters.
    text: String,
}

/// One that is ready to be saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub file: PathBuf,
    pub ending: &'static str,
    pub size: u64,
    /// How long it plays, in seconds.
    pub length: f64,
}

fn folder() -> PathBuf {
    crate::scratch::home("songs").unwrap_or_else(|| places::data().join("songs"))
}

fn place(id: &str) -> Option<PathBuf> {
    ((8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| folder().join(id))
}

fn file_of(link: &str) -> Option<PathBuf> {
    place(link.strip_prefix(MADE)?)
}

pub fn is_made(link: &str) -> bool {
    link.starts_with(MADE)
}

pub fn is_here(link: &str) -> bool {
    file_of(link).is_some_and(|f| f.is_file())
}

/// The usual way to write bytes as letters, four for three.
fn from_letters(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let (mut held, mut bits) = (0u32, 0);
    for letter in text.bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        (held, bits) = (held << 6 | u32::from(value), bits + 6);
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
        }
    }
    Some(bytes)
}

/// Those that nobody wanted.
fn sweep() {
    let Ok(all) = std::fs::read_dir(folder()) else { return };
    for file in all.flatten() {
        let old = file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e > Duration::from_secs(24 * 3600)));
        if old {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

pub fn take(part: &Part) -> Option<()> {
    let (path, bytes) = (place(&part.id)?, from_letters(&part.text)?);
    if part.from == 0 {
        std::fs::create_dir_all(folder()).ok()?;
        sweep();
    }
    let mut file = std::fs::OpenOptions::new().create(part.from == 0).truncate(part.from == 0).write(true).open(path).ok()?;
    if file.seek(SeekFrom::End(0)).ok()? != part.from || part.from + bytes.len() as u64 > MOST {
        return None;
    }
    file.write_all(&bytes).ok()
}

const LOCKED: &str = "Copy-protected. It plays only in the browser.";
const BROKEN: &str = "This is not a media file, or it is damaged.";

/// Looks at one, and makes a proper file of pieces: in order, each once.
pub fn look(link: &str, pieces: bool) -> Result<Ready, String> {
    let path = file_of(link).ok_or(BROKEN)?;
    let begin = std::fs::read(&path).map_err(|_| BROKEN)?;
    let head = &begin[..begin.len().min(64 << 10)];
    let has = |word: &[u8]| memchr::memmem::find(head, word).is_some();
    // How an MP4 and a WebM say that they are encrypted.
    if has(b"enca") || has(b"pssh") || has(b"\x47\xe2") && has(b"\x47\xe1") && head.starts_with(b"\x1a\x45") {
        return Err(LOCKED.into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let mut input = Input::open(&path.to_string_lossy(), &stop).map_err(ffmpeg::meaning)?;
    let at = input.best(AVMEDIA_TYPE_AUDIO).ok_or(BROKEN)?;
    let name = |kinds: &[(&[u8], &'static str)]| kinds.iter().find(|(word, _)| head.starts_with(word)).map(|k| k.1);
    let whole = name(&[(b"OggS", "ogg"), (b"fLaC", "flac"), (b"RIFF", "wav"), (b"ID3", "mp3"), (b"\xff\xfb", "mp3"), (b"\xff\xf3", "mp3"), (b"\xff\xf2", "mp3"), (b"\xff\xf1", "aac"), (b"\xff\xf9", "aac")]);
    if let Some(ending) = whole.or((!pieces).then(|| if head.starts_with(b"\x1a\x45") { "webm" } else { "m4a" })) {
        return Ok(Ready { size: begin.len() as u64, length: input.duration().unwrap_or(0.0), file: path, ending });
    }
    drop(begin);
    let base = ffmpeg::seconds(input.streams()[at].time_base);
    input.only(|i| i == at);
    let mut all: Vec<(i64, Packet)> = Vec::new();
    let mut failures = 0;
    loop {
        match input.read() {
            Ok(p) if p.get().stream_index as usize != at || p.get().pts == AV_NOPTS_VALUE => {}
            Ok(p) => all.push((p.get().pts, p)),
            Err(ffmpeg::AVERROR_EOF) => break,
            Err(_) if failures > 50 => break,
            Err(_) => failures += 1,
        }
    }
    // Who jumps back and forth in a song gets its pieces in that order, and some twice.
    all.sort_by_key(|p| p.0);
    all.dedup_by_key(|p| p.0);
    let Some(&(mut next, _)) = all.first() else { return Err(BROKEN.into()) };
    let mut off = next;
    let first = next;
    let (kind, ending) = if input.parameters(at).is_some_and(|p| p.is_aac()) { (c"ipod", "m4a") } else { (c"ogg", "ogg") };
    let done = path.with_extension(ending);
    let bad = |code: i32| ffmpeg::meaning(code);
    let mut writer = Writer::new(&done.to_string_lossy(), kind, &input, &[at], &[]).map_err(bad)?;
    for (pts, mut packet) in all {
        // Where a stretch was skipped, the rest follows at once.
        if pts > next + (0.3 / base) as i64 {
            off += pts - next;
        }
        next = pts + packet.get().duration.max(0);
        packet.shift(-off);
        writer.write(packet).map_err(bad)?;
    }
    if !writer.end() {
        return Err(BROKEN.into());
    }
    let size = std::fs::metadata(&done).map_err(|e| e.to_string())?.len();
    Ok(Ready { file: done, ending, size, length: (next - first - (off - first)) as f64 * base })
}

/// Puts it where the user wants it. What is there already stays.
pub fn save(ready: &Ready, folder: &Path, name: &str) -> Result<PathBuf, String> {
    let name: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() {
        return Err("The file needs a name.".into());
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let to = web::free_name(&folder.join(name));
    std::fs::copy(&ready.file, &to).map_err(|e| e.to_string())?;
    crate::win::mark_from_web(&to);
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, from: u64, text: &str) -> Part {
        Part { id: id.into(), from, text: text.into() }
    }

    #[test]
    fn stretches_become_a_file() {
        assert_eq!(from_letters("aGVsbG8gdG9vbGJveA==").unwrap(), b"hello toolbox");
        assert!(from_letters("a*b").is_none());
        let id = format!("abcdef{:08x}", std::process::id());
        let link = format!("{MADE}{id}");
        assert!(!is_here(&link));
        take(&part(&id, 0, "aGVsbG8g")).unwrap();
        assert!(take(&part(&id, 3, "dG9vbGJveA==")).is_none(), "one is missing between");
        take(&part(&id, 6, "dG9vbGJveA==")).unwrap();
        assert!(is_here(&link));
        assert_eq!(std::fs::read(file_of(&link).unwrap()).unwrap(), b"hello toolbox");
        assert!(look(&link, true).is_err());
        for bad in ["../../x", "", "C:/Windows", "abcdef0123/../x"] {
            assert!(take(&part(bad, 0, "aGVsbG8g")).is_none() && !is_here(&format!("{MADE}{bad}")));
        }
        std::fs::remove_file(file_of(&link).unwrap()).unwrap();
    }

    /// Pieces of a song, with a jump back and one that came twice, made by `TOOLBOX_SONG`: a list of files, in the order
    /// in which a page would hand them on.
    #[test]
    #[ignore]
    fn pieces_become_a_song() {
        let Ok(list) = std::env::var("TOOLBOX_SONG") else { return };
        let id = format!("fedcba{:08x}", std::process::id());
        std::fs::create_dir_all(folder()).unwrap();
        let bytes: Vec<u8> = list.split(';').flat_map(|f| std::fs::read(f).unwrap()).collect();
        std::fs::write(place(&id).unwrap(), bytes).unwrap();
        let ready = look(&format!("{MADE}{id}"), true).unwrap();
        println!("{ready:?}");
        let mut again = Input::open(&ready.file.to_string_lossy(), &Arc::default()).unwrap();
        println!("length {:?}", again.duration());
        let mut last = i64::MIN;
        while let Ok(p) = again.read() {
            assert!(p.get().pts > last);
            last = p.get().pts;
        }
        drop(again);
        std::fs::remove_file(&ready.file).unwrap();
        let _ = std::fs::remove_file(place(&id).unwrap());
    }
}
