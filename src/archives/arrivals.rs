//! Archives that Downloads has finished are unpacked by themselves, when the user wants that.

use super::queue::{After, desk};
use super::settings::kept;
use super::unpack::{Order, own_name};
use super::worker::{Outcome, Run, Task};
use super::{Keys, Trouble, open};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// A torrent with more archives than this is left to the user.
const MOST: usize = 30;

/// The first parts that were taken already. Several parts often end at about the same time.
static TAKEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A download is complete: a file, or the folder of a torrent. The files of a torrent stay where
/// they are, as others may still get them from here.
pub fn arrived(file: PathBuf, torrent: bool) {
    if !kept().settings().downloads {
        return;
    }
    std::thread::spawn(move || {
        for archive in archives_in(&file) {
            // Another part of it may still be on its way.
            let name = own_name(&archive).to_lowercase();
            let rows = &crate::downloads::manager().view().rows;
            if !torrent && rows.iter().any(|r| !r.done && crate::pages::archives::is_archive(&r.name) && own_name(Path::new(&r.name)).to_lowercase() == name) {
                continue;
            }
            if is_whole(&archive) && take(&archive) {
                unpack(archive, torrent);
            }
        }
    });
}

/// Each archive once, by its first part.
fn archives_in(file: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![(file.to_owned(), 0)];
    while let Some((path, depth)) = waiting.pop() {
        if path.is_dir() {
            if depth < 4 {
                waiting.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| (e.path(), depth + 1)));
            }
        } else if wanted(&path)
            && let Some(first) = open::parts_of(&path).into_iter().next()
            && !found.contains(&first)
        {
            found.push(first);
        }
    }
    found.sort();
    if found.len() > MOST { Vec::new() } else { found }
}

/// What people download to have what is in it. A program for Android or a picture of a disc is used
/// as it is.
fn wanted(path: &Path) -> bool {
    let name = path.to_string_lossy();
    crate::pages::archives::is_archive(&name) && !crate::viewer::is_shown(&name) && !["jar", "apk", "xpi", "iso", "wim", "esd", "swm", "dmg", "vhd", "vhdx", "deb", "rpm", "pkg", "ar", "squashfs"].contains(&open::ending(path).as_str())
}

fn is_whole(archive: &Path) -> bool {
    let run = Run::start(&Task::List { archive: archive.into(), keys: Keys { given: None, saved: kept().passwords() } }, || {});
    for _ in 0..1200 {
        let live = run.live();
        // The user is asked for the password once it is in the list.
        if live.question.is_some() {
            return true;
        }
        match live.outcome {
            Some(Ok(Outcome::Listing(all))) => return !matches!(all.trouble, Some(Trouble::CutOff | Trouble::PartMissing(_))),
            Some(_) => return false,
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    false
}

fn take(archive: &Path) -> bool {
    let mut taken = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    let new = !taken.iter().any(|t| t == archive);
    if new {
        taken.push(archive.to_owned());
    }
    new
}

fn unpack(archive: PathBuf, torrent: bool) {
    let s = kept().settings();
    let to = archive.parent().unwrap_or(Path::new("")).to_owned();
    let order = Order { archive, to, items: None, base: String::new(), own_folder: true, same: s.same, keep_damaged: false, keys: Keys::default() };
    desk().add(Task::Unpack(order), After { show: false, recycle: s.downloads_recycle && !torrent, by_itself: true });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_archive_is_found_once() {
        let folder = crate::scratch::Scratch::new("archive arrivals");
        std::fs::create_dir_all(folder.join("in")).unwrap();
        for name in ["a.part1.rar", "a.part2.rar", "in\\b.zip", "in\\c.iso", "in\\readme.txt", "d.7z.001", "d.7z.002"] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        assert_eq!(archives_in(&folder), [folder.join("a.part1.rar"), folder.join("d.7z.001"), folder.join("in\\b.zip")]);
        assert_eq!(archives_in(&folder.join("a.part2.rar")), [folder.join("a.part1.rar")]);
        assert!(!is_whole(&folder.join("in\\b.zip")));
        assert!(take(&folder.join("x.zip")) && !take(&folder.join("x.zip")));
    }
}
