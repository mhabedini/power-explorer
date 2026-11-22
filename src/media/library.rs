//! Media files in folders, and playlists in M3U files.

use super::links;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::path::Path;

/// What is taken for video and for music, of the many kinds that FFmpeg opens.
#[rustfmt::skip]
pub const VIDEO: [&str; 53] = [
    "mp4", "m4v", "mov", "mkv", "webm", "wmv", "avi", "3gp", "3g2", "ts", "m2ts", "mts", "mpg", "mpeg", "mpe", "m1v", "m2v", "mpv",
    "vob", "evo", "vro", "tp", "trp", "m2t", "flv", "f4v", "ogv", "ogm", "asf", "rm", "rmvb", "divx", "xvid", "dv", "mxf", "nut",
    "mk3d", "wtv", "qt", "nsv", "amv", "bik", "smk", "roq", "ivf", "y4m", "mjpeg", "h264", "h265", "hevc", "obu", "insv", "lrv",
];
#[rustfmt::skip]
pub const AUDIO: [&str; 55] = [
    "mp3", "m4a", "aac", "flac", "wav", "wma", "ogg", "opus", "alac", "aiff", "aif", "ac3", "m4b", "m4r", "mka", "oga", "spx", "weba",
    "ape", "wv", "tta", "tak", "mpc", "mp2", "mp1", "mpa", "eac3", "ec3", "dts", "dtshd", "thd", "truehd", "mlp", "amr", "awb",
    "au", "snd", "ra", "caf", "w64", "rf64", "dsf", "dff", "aifc", "aa3", "oma", "at3", "shn", "voc", "gsm", "xwma", "mod", "xm", "s3m", "it",
];

/// The name of a file, or of the one a link leads to.
fn name(path: &str) -> Cow<'_, str> {
    if links::is_link(path) { links::file_name(path).into() } else { path.into() }
}

fn extension(path: &str) -> String {
    Path::new(&*name(path)).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_media(path: &str) -> bool {
    let e = extension(path);
    VIDEO.contains(&e.as_str()) || AUDIO.contains(&e.as_str())
}

pub fn is_audio(path: &str) -> bool {
    AUDIO.contains(&extension(path).as_str())
}

pub fn is_playlist(path: &str) -> bool {
    matches!(extension(path).as_str(), "m3u" | "m3u8")
}

/// The name of a file without its folder and extension.
pub fn title(path: &str) -> String {
    let name = name(path);
    // "radio.example" is a site, and has no ending to leave out.
    if links::is_link(path) && !is_media(&name) {
        return name.into_owned();
    }
    Path::new(&*name).file_stem().map_or_else(|| name.clone().into_owned(), |s| s.to_string_lossy().into_owned())
}

/// Names in the order people count: "Part 2" before "Part 10".
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        n.push(c);
                        it.next();
                    }
                    n
                };
                let (m, n) = (take(&mut a), take(&mut b));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Every media file in a folder and the folders in it, in natural order, folder by folder.
/// Links to other folders are not followed.
pub fn scan(folder: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(dir) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut here: Vec<String> = Vec::new();
        let mut deeper: Vec<String> = Vec::new();
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path().to_string_lossy().into_owned();
            if kind.is_dir() {
                deeper.push(path);
            } else if kind.is_file() && is_media(&path) {
                here.push(path);
            }
        }
        here.sort_by(|a, b| natural(a, b));
        found.extend(here);
        deeper.sort_by(|a, b| natural(b, a));
        folders.extend(deeper);
    }
    found
}

/// The files of an M3U playlist. Lines with a path relative to the list are taken from its folder.
pub fn read_m3u(path: &str) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&bytes);
    let base = Path::new(path).parent().unwrap_or(Path::new(""));
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{FEFF}'))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let p = Path::new(l);
            if p.is_absolute() || links::is_link(l) { l.to_owned() } else { base.join(p).to_string_lossy().into_owned() }
        })
        .collect()
}

pub fn write_m3u(path: &str, files: &[String]) -> std::io::Result<()> {
    let mut text = String::from("#EXTM3U\r\n");
    for f in files {
        text.push_str(&format!("#EXTINF:-1,{}\r\n{f}\r\n", title(f)));
    }
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_sort_as_numbers() {
        let mut names = vec!["Part 10.mp4", "part 2.mp4", "Part 1.mp4", "Part 02b.mp4"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["Part 1.mp4", "part 2.mp4", "Part 02b.mp4", "Part 10.mp4"]);
    }

    #[test]
    fn playlists_go_out_and_come_back() {
        let folder = crate::scratch::Scratch::new("m3u");
        std::fs::create_dir_all(&folder).unwrap();
        let list = folder.join("list.m3u8").to_string_lossy().into_owned();
        let files = vec![r"C:\Music\a song.mp3".to_owned(), r"D:\Films\b.mkv".to_owned(), "https://a.example/live.m3u8?x=1".to_owned()];
        write_m3u(&list, &files).unwrap();
        assert_eq!(read_m3u(&list), files);
        std::fs::write(&list, "#EXTM3U\nsub\\c.mp3\n").unwrap();
        assert_eq!(read_m3u(&list), [folder.join("sub").join("c.mp3").to_string_lossy().into_owned()]);
        assert!(is_media("X.MKV") && is_audio("a.flac") && !is_media("a.txt") && is_playlist("b.M3U"));
    }
}
