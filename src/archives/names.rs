//! Names out of archives. A stranger chose them, so none is used before it is clean: it must stay in
//! the folder, be a name that Windows can have, and be what it looks like.

use std::path::{Component, Path, PathBuf};

/// Names of devices. A file called so would never be a file.
const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];

fn is_device(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).trim_end().to_lowercase();
    let numbered = || {
        let rest = base.strip_prefix("com").or_else(|| base.strip_prefix("lpt"));
        rest.is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    };
    DEVICES.contains(&base.as_str()) || numbered()
}

/// Signs that turn the direction of writing, so that `gpj.exe` would be read as `exe.jpg`.
fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// One name that Windows can have.
fn clean_part(part: &str) -> String {
    let swap = |c: char| if c < ' ' || c == '\u{7F}' || turns(c) || "<>:\"|?*/\\".contains(c) { '_' } else { c };
    let mut name: String = part.chars().map(swap).collect();
    // Windows drops dots and blanks at the end, and then it would be another name.
    let kept = name.trim_end_matches(['.', ' ']).len();
    let dropped = name.len() - kept;
    name.truncate(kept);
    name.extend(std::iter::repeat_n('_', dropped));
    if is_device(&name) {
        name.insert(0, '_');
    }
    // As long as a name may be, with room for a number, and with its ending kept.
    if name.encode_utf16().count() > 240 {
        let ending = name.rsplit_once('.').map(|(_, e)| e).filter(|e| e.len() < 16).map(|e| format!(".{e}")).unwrap_or_default();
        let mut short = String::new();
        let mut room = 236 - ending.encode_utf16().count();
        for c in name.chars() {
            match room.checked_sub(c.len_utf16()) {
                Some(left) => room = left,
                None => break,
            }
            short.push(c);
        }
        name = short + &ending;
    }
    name
}

/// The path below the chosen folder, and whether it had to be changed. `None` when nothing is left.
pub fn clean(path: &str) -> Option<(PathBuf, bool)> {
    let mut whole = PathBuf::new();
    let mut changed = path.starts_with(['/', '\\']);
    for (i, part) in path.split(['/', '\\']).enumerate() {
        match part {
            "" | "." => continue,
            ".." => {
                changed = true;
                continue;
            }
            // The letter of a drive.
            p if i == 0 && p.len() == 2 && p.ends_with(':') => {
                changed = true;
                continue;
            }
            _ => {}
        }
        let name = clean_part(part);
        changed |= name != part;
        whole.push(name);
    }
    (!whole.as_os_str().is_empty()).then_some((whole, changed))
}

/// Where a link in an archive leads, from the top of the archive. `None` when that is outside.
pub fn target(link: &str, to: &str, from_top: bool) -> Option<String> {
    let to = to.replace('/', "\\");
    if !from_top && (to.starts_with('\\') || to.contains(':')) || to.is_empty() {
        return None;
    }
    let link = link.replace('/', "\\");
    let mut way: Vec<&str> = if from_top { Vec::new() } else { link.rsplit_once('\\').map(|(f, _)| f.split('\\').collect()).unwrap_or_default() };
    for part in to.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                way.pop()?;
            }
            part => way.push(part),
        }
    }
    (!way.is_empty()).then(|| way.join("\\"))
}

/// The same path in the form that may be longer than 260 signs.
pub fn long(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if text.starts_with(r"\\?\") || !path.is_absolute() {
        return path.to_owned();
    }
    let plain: PathBuf = path.components().filter(|c| !matches!(c, Component::CurDir)).collect();
    let text = plain.to_string_lossy();
    match text.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}").into(),
        None => format!(r"\\?\{text}").into(),
    }
}

/// The path without what [`long`] put before it, for people and for the shell.
pub fn short(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}").into(),
        None => text.strip_prefix(r"\\?\").map_or_else(|| path.to_owned(), Into::into),
    }
}

/// `name.txt` as `name (2).txt`, or the first number that is free.
pub fn free(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(path) {
        return path.to_owned();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // `a.tar.gz` stays one.
    let two = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"].into_iter().find(|e| name.to_lowercase().ends_with(e) && name.len() > e.len());
    let cut = two.map(|e| name.len() - e.len()).or_else(|| name.rfind('.').filter(|n| *n > 0)).unwrap_or(name.len());
    let (stem, ending) = name.split_at(cut);
    (2..).map(|n| path.with_file_name(format!("{stem} ({n}){ending}"))).find(|p| !taken(p)).unwrap()
}

// --- "From the internet" ---

fn zone_stream(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    name.into()
}

/// Where a file came from, when that is the internet or a place that is not trusted.
pub fn zone_of(path: &Path) -> Option<u8> {
    let text = std::fs::read(zone_stream(path)).ok()?;
    let text = String::from_utf8_lossy(&text);
    let zone = text.lines().find_map(|l| l.trim().strip_prefix("ZoneId="))?.trim().parse().ok()?;
    (3..=4).contains(&zone).then_some(zone)
}

/// Marks a file like the archive it came from. The address is not passed on.
pub fn mark(path: &Path, zone: u8) -> std::io::Result<()> {
    std::fs::write(zone_stream(path), format!("[ZoneTransfer]\r\nZoneId={zone}\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_leads_outside() {
        let clean = |p: &str| clean(p).map(|(p, changed)| (p.to_string_lossy().into_owned(), changed));
        let same = |p: &str| Some((p.replace('/', "\\"), false));
        for fine in ["a.txt", "one/two/three.txt", "پوشه/فیلم خوب.mkv", "می‌خواهم.txt", "...a", ".gitignore", "con-tent.txt", "a b.txt"] {
            assert_eq!(clean(fine), same(fine), "{fine}");
        }
        for (bad, good) in [
            (r"..\..\evil.exe", "evil.exe"),
            ("a/../../../evil.exe", r"a\evil.exe"),
            (r"C:\Windows\evil.dll", r"Windows\evil.dll"),
            (r"\\server\share\x", r"server\share\x"),
            ("/etc/passwd", r"etc\passwd"),
            ("a.txt:hidden.exe", "a.txt_hidden.exe"),
            ("C:evil.exe", "C_evil.exe"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("com1 .log", "_com1 .log"),
            ("a/LPT9/b", r"a\_LPT9\b"),
            ("ends. ", "ends__"),
            (".. /x", r"___\x"),
            ("photo\u{202E}gpj.exe", "photo_gpj.exe"),
            ("line\nbreak?.txt", "line_break_.txt"),
        ] {
            assert_eq!(clean(bad), Some((good.to_owned(), true)), "{bad}");
        }
        for nothing in ["", ".", "..", "/", r"..\..", "C:", "./"] {
            assert_eq!(clean(nothing), None, "{nothing}");
        }
        let long = clean(&format!("{}.jpeg", "ل".repeat(400))).unwrap().0;
        assert!(long.encode_utf16().count() <= 240 && long.ends_with(".jpeg"));
        let base = Path::new(r"C:\chosen");
        for hostile in [r"..\..\..\x", r"a\..\..\b", "/../x", r"\\?\C:\x", r"\\.\pipe\x", "..", r"C:..\x"] {
            if let Some((path, _)) = super::clean(hostile) {
                assert!(path.components().all(|c| matches!(c, Component::Normal(_))) && base.join(&path).starts_with(base), "{hostile}: {path:?}");
            }
        }
    }

    #[test]
    fn links_are_followed_only_inside() {
        assert_eq!(target("lib/a.so", "a.so.1", false).as_deref(), Some(r"lib\a.so.1"));
        assert_eq!(target("lib/x/a", "../b", false).as_deref(), Some(r"lib\b"));
        assert_eq!(target("bin/a", "lib/b", true).as_deref(), Some(r"lib\b"));
        for outside in ["../../b", "/etc/passwd", r"C:\Windows", r"\\server\x", ""] {
            assert_eq!(target("lib/a", outside, false), None, "{outside}");
        }
    }

    #[test]
    fn numbers_go_before_the_ending() {
        let taken = |names: &'static [&str]| move |p: &Path| names.contains(&p.to_str().unwrap());
        assert_eq!(free(Path::new("a.txt"), taken(&[])), Path::new("a.txt"));
        assert_eq!(free(Path::new("a.txt"), taken(&["a.txt", "a (2).txt"])), Path::new("a (3).txt"));
        assert_eq!(free(Path::new("a.tar.gz"), taken(&["a.tar.gz"])), Path::new("a (2).tar.gz"));
        assert_eq!(free(Path::new("folder"), taken(&["folder"])), Path::new("folder (2)"));
        assert_eq!(free(Path::new(".env"), taken(&[".env"])), Path::new(".env (2)"));
    }

    #[test]
    fn long_paths_come_back_short() {
        for path in [r"C:\a\b.txt", r"\\server\share\b.txt"] {
            assert_ne!(long(Path::new(path)), Path::new(path));
            assert_eq!(short(&long(Path::new(path))), Path::new(path));
        }
    }
}
