//! Small made-up archives, each opened again and compared. With `SEVEN_ZIP=<folder>\7z.exe` in the
//! environment 7-Zip's own program looks at them, too.

use super::make::{Changes, Convert, Kind, Making, Method};
use super::open::Archive;
use super::*;
use crate::scratch::Scratch;
use std::collections::{BTreeMap, VecDeque};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Gives the answers that a test has prepared, and keeps the questions.
#[derive(Default)]
pub struct Prepared {
    answers: Mutex<VecDeque<Answer>>,
    pub asked: Mutex<Vec<Question>>,
    stop: AtomicBool,
}

impl Talk for Prepared {
    fn goes_on(&self) -> bool {
        !self.stop.load(Relaxed)
    }
    fn progress(&self, done: u64, all: u64) {
        assert!(all == 0 || done <= all + (all >> 3) + (1 << 20), "{done} of {all}");
    }
    fn at(&self, _: &str) {}
    fn ask(&self, what: Question) -> Answer {
        self.asked.lock().unwrap().push(what.clone());
        self.answers.lock().unwrap().pop_front().unwrap_or_else(|| panic!("nobody answers {what:?}"))
    }
}

fn prepared(answers: Vec<Answer>) -> (Arc<Prepared>, Arc<dyn Talk>) {
    let one = Arc::new(Prepared { answers: Mutex::new(answers.into()), ..Prepared::default() });
    (one.clone(), one)
}

fn quiet() -> Arc<dyn Talk> {
    prepared(Vec::new()).1
}

fn noise(n: usize, mut seed: u32) -> Vec<u8> {
    (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect()
}

/// A folder with what usually goes wrong: names in other languages, empty things, long and short files.
fn things(at: &Path) -> PathBuf {
    let top = at.join("My things");
    std::fs::create_dir_all(top.join("one").join("two three")).unwrap();
    std::fs::create_dir_all(top.join("empty folder")).unwrap();
    std::fs::write(top.join("read me.txt"), "a line of text\r\n".repeat(4000)).unwrap();
    std::fs::write(top.join("empty.txt"), "").unwrap();
    std::fs::write(top.join("one").join("فیلم خوب 🎬.bin"), noise(150_000, 7)).unwrap();
    std::fs::write(top.join("one").join("two three").join("deep.dat"), noise(3000, 9)).unwrap();
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::File::options().write(true).open(top.join("read me.txt")).unwrap().set_modified(time).unwrap();
    top
}

/// Every file below a folder with its bytes, and every folder.
fn tree(folder: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut all = BTreeMap::new();
    let mut waiting = vec![folder.to_owned()];
    while let Some(at) = waiting.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            let path = entry.path();
            let name = path.strip_prefix(folder).unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                all.insert(name, None);
                waiting.push(path);
            } else {
                all.insert(name, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    all
}

fn names(folder: &Path) -> Vec<String> {
    tree(folder).into_keys().collect()
}

fn order(archive: &Path, to: &Path) -> unpack::Order {
    unpack::Order { archive: archive.to_owned(), to: to.to_owned(), items: None, base: String::new(), own_folder: false, same: Same::Ask, keep_damaged: false, keys: Keys::default() }
}

fn with(password: &str) -> Keys {
    Keys { given: Some(password.into()), saved: Vec::new() }
}

fn list(archive: &Path) -> Listing {
    Archive::open(archive, &Keys::default(), &quiet()).unwrap().listing().unwrap()
}

/// 7-Zip's own program, when the environment says where it is.
fn seven(words: &[&str], folder: &Path) -> Option<String> {
    let exe = std::env::var_os("SEVEN_ZIP")?;
    let out = Command::new(exe).args(words).current_dir(folder).stdin(std::process::Stdio::null()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "7z {words:?}: {text} {}", String::from_utf8_lossy(&out.stderr));
    Some(text)
}

fn pack(to: &Path, sources: &[&Path], making: Making) -> unpack::Report {
    make::make(&make::Order { to: to.to_owned(), sources: sources.iter().map(|p| p.to_path_buf()).collect(), making, same: Same::Ask, delete_after: false, test: true }, &quiet()).unwrap()
}

fn compare(folder: &Path, name: &str, archive: &Path, password: Option<&str>, top: &Path) {
    let whole = tree(top.parent().unwrap());
    let whole: BTreeMap<_, _> = whole.into_iter().filter(|(n, _)| n.starts_with("My things")).collect();
    let to = folder.join(format!("out {name}"));
    let mut order = order(archive, &to);
    order.keys.given = password.map(str::to_owned);
    let report = unpack::unpack(&order, &quiet()).unwrap();
    assert_eq!(report.bad, [], "{name}");
    assert!(tree(&to) == whole, "{name}: {:?} instead of {:?}", names(&to), whole.keys());
    assert_eq!((report.files, report.renamed), (4, 0), "{name}");
    let time = std::fs::metadata(to.join("My things").join("read me.txt")).unwrap().modified().unwrap();
    let time = time.duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap().as_secs();
    assert!(time.abs_diff(1_600_000_000) <= 2, "{name}: {time}");
    let theirs = folder.join(format!("theirs {name}"));
    let (out, key) = (format!("-o{}", theirs.display()), format!("-p{}", password.unwrap_or("none")));
    if seven(&["x", "-y", &key, &out, archive.to_str().unwrap()], folder).is_some() {
        let one = std::fs::read_dir(&theirs).unwrap().flatten().next().unwrap().path();
        // It leaves the layer in between for a second step.
        if one.extension().is_some_and(|e| e == "tar") {
            seven(&["x", "-y", &out, one.to_str().unwrap()], folder);
            std::fs::remove_file(one).unwrap();
        }
        assert!(tree(&theirs) == whole, "{name} by 7-Zip: {:?}", names(&theirs));
    }
}

#[test]
fn every_kind_is_made_and_opened() {
    let folder = Scratch::new("archive makes");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    let base = Making::default();
    let kinds: Vec<(&str, Making, Vec<&str>)> = vec![
        ("lzma2.7z", base.clone(), vec!["7z"]),
        ("lzma.7z", Making { method: Method::Lzma, dictionary: Some(2), level: 9, ..base.clone() }, vec!["7z"]),
        ("ppmd.7z", Making { method: Method::Ppmd, dictionary: Some(16), solid: false, ..base.clone() }, vec!["7z"]),
        ("bzip2.7z", Making { method: Method::BZip2, threads: Some(2), ..base.clone() }, vec!["7z"]),
        ("store.7z", Making { level: 0, ..base.clone() }, vec!["7z"]),
        ("locked.7z", Making { password: Some("گذرواژه 1".into()), ..base.clone() }, vec!["7z"]),
        ("hidden.7z", Making { password: Some("s3cret".into()), hide_names: true, ..base.clone() }, vec!["7z"]),
        ("deflate.zip", Making { kind: Kind::Zip, ..base.clone() }, vec!["zip"]),
        ("deflate64.zip", Making { kind: Kind::Zip, method: Method::Deflate64, ..base.clone() }, vec!["zip"]),
        ("bzip2.zip", Making { kind: Kind::Zip, method: Method::BZip2, ..base.clone() }, vec!["zip"]),
        ("lzma.zip", Making { kind: Kind::Zip, method: Method::Lzma, dictionary: Some(1), ..base.clone() }, vec!["zip"]),
        ("locked.zip", Making { kind: Kind::Zip, password: Some("s3cret".into()), comment: "Grüße, سلام".into(), ..base.clone() }, vec!["zip"]),
        ("a.tar", Making { kind: Kind::Tar, ..base.clone() }, vec!["tar"]),
        ("a.tar.gz", Making { kind: Kind::Gz, ..base.clone() }, vec!["gzip", "tar"]),
        ("a.tar.bz2", Making { kind: Kind::Bz2, ..base.clone() }, vec!["bzip2", "tar"]),
        ("a.tar.xz", Making { kind: Kind::Xz, ..base.clone() }, vec!["xz", "tar"]),
        ("a.tar.zst", Making { kind: Kind::Zst, ..base.clone() }, vec!["zstd", "tar"]),
        ("a.wim", Making { kind: Kind::Wim, ..base.clone() }, vec!["wim"]),
    ];
    std::thread::scope(|s| {
        for (name, making, formats) in kinds {
            let (folder, top) = (&folder, &top);
            s.spawn(move || {
                let to = folder.join(name);
                let password = making.password.clone();
                let comment = making.comment.clone();
                let (hidden, solid) = (making.hide_names, making.solid);
                let report = pack(&to, &[top], making);
                assert_eq!((report.files, report.bad.len(), report.bytes), (4, 0, 64_000 + 153_000), "{name}");
                let keys = Keys { given: password.clone().filter(|_| hidden), saved: Vec::new() };
                let listing = Archive::open(&to, &keys, &quiet()).unwrap().listing().unwrap();
                assert_eq!(listing.formats, formats, "{name}");
                assert_eq!((listing.files(), listing.bytes(), listing.trouble.clone()), (4, 217_000, None), "{name}");
                assert_eq!((listing.hidden, listing.comment.as_str(), listing.changes), (hidden, comment.as_str(), true), "{name}");
                assert_eq!(listing.entries.iter().any(|e| e.locked), password.is_some(), "{name}");
                assert!(solid || !listing.solid, "{name}");
                compare(folder, name, &to, password.as_deref(), top);
            });
        }
    });
    // One file alone needs no .tar.
    let single = top.join("read me.txt");
    for kind in [Kind::Gz, Kind::Bz2, Kind::Xz, Kind::Zst] {
        let to = folder.join(format!("read me.txt.{}", kind.ending(false)));
        pack(&to, &[&single], Making { kind, ..base.clone() });
        let out = folder.join(format!("single {}", kind.name()));
        let report = unpack::unpack(&order(&to, &out), &quiet()).unwrap();
        assert_eq!((report.files, report.bad.len()), (1, 0));
        assert_eq!(std::fs::read(out.join("read me.txt")).unwrap(), std::fs::read(&single).unwrap(), "{}", kind.name());
        seven(&["t", to.to_str().unwrap()], &folder);
    }
}

#[test]
fn parts_and_programs_open() {
    let folder = Scratch::new("archive parts made");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    let to = folder.join("cut.7z");
    let made = pack(&to, &[&top], Making { split: Some(1 << 16), level: 1, ..Making::default() });
    assert_eq!(made.to, folder.join("cut.7z.001"));
    assert!(!to.exists() && std::fs::metadata(&made.to).unwrap().len() == 1 << 16);
    let last = folder.join("cut.7z.003");
    assert_eq!(list(&last).parts.len(), 3);
    compare(&folder, "cut", &made.to, None, &top);
    std::fs::rename(&last, folder.join("elsewhere")).unwrap();
    let lost = Archive::open(&made.to, &Keys::default(), &quiet()).map(|a| a.listing().unwrap().trouble);
    assert!(matches!(lost, Err(Trouble::NotAnArchive | Trouble::CutOff | Trouble::Damaged) | Ok(Some(_))), "{lost:?}");

    // As a program that unpacks itself. It is only opened here, never run.
    let exe = folder.join("self.exe");
    pack(&exe, &[&top], Making { sfx: true, ..Making::default() });
    assert!(std::fs::read(&exe).unwrap().starts_with(b"MZ"));
    let listing = list(&exe);
    assert_eq!((listing.formats.as_slice(), listing.files()), (["7z".to_owned()].as_slice(), 4));
    compare(&folder, "self", &exe, None, &top);
    // A changed one is still a program.
    let changes = Changes { delete: vec![r"My things\empty.txt".into()], ..Changes::default() };
    make::change(&exe, &changes, &Keys::default(), &quiet()).unwrap();
    assert!(std::fs::read(&exe).unwrap().starts_with(b"MZ") && list(&exe).files() == 3);
}

#[test]
fn other_kinds_are_known_by_their_content() {
    let folder = Scratch::new("archive formats");
    let run = |program: &str, words: &[&str]| {
        let out = Command::new(program).args(words).current_dir(&*folder).output().unwrap();
        assert!(out.status.success(), "{program} {words:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    };
    std::fs::create_dir(folder.join("in")).unwrap();
    std::fs::write(folder.join("in").join("a.txt"), "first ".repeat(1000)).unwrap();
    std::fs::write(folder.join("in").join("b.txt"), "second").unwrap();
    // The program for archives that comes with Windows.
    let tar = r"C:\Windows\System32\tar.exe";
    for (name, words) in [
        ("disc.iso", vec!["--format", "iso9660"]),
        ("unix.cpio", vec!["--format", "newc"]),
        ("old.tar", vec!["--format", "ustar"]),
        ("small.tar.lzma", vec!["--lzma"]),
    ] {
        let mut all = vec!["-c"];
        all.extend(words);
        all.extend(["-f", name, "-C", "in", "a.txt", "b.txt"]);
        run(tar, &all);
    }
    let mut lz4 = lz4_flex::frame::FrameEncoder::new(std::fs::File::create(folder.join("fast.tar.lz4")).unwrap());
    std::io::copy(&mut std::fs::File::open(folder.join("old.tar")).unwrap(), &mut lz4).unwrap();
    lz4.finish().unwrap();
    std::fs::write(folder.join("makecab.ddf"), ".Set CabinetNameTemplate=box.cab\r\n.Set DiskDirectoryTemplate=.\r\nin\\a.txt\r\nin\\b.txt\r\n").unwrap();
    run("makecab.exe", &["/F", "makecab.ddf"]);
    // A package of Debian: three files in an `ar`, of which the last holds the real ones.
    run(tar, &["-c", "-J", "-f", "data.tar.xz", "-C", "in", "a.txt", "b.txt"]);
    run(tar, &["-c", "-z", "-f", "control.tar.gz", "-C", "in", "b.txt"]);
    let mut deb = b"!<arch>\n".to_vec();
    for (name, bytes) in [("debian-binary", b"2.0\n".to_vec()), ("control.tar.gz", std::fs::read(folder.join("control.tar.gz")).unwrap()), ("data.tar.xz", std::fs::read(folder.join("data.tar.xz")).unwrap())] {
        deb.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, "100644", bytes.len()).bytes());
        deb.extend(&bytes);
        if bytes.len() % 2 == 1 {
            deb.push(b'\n');
        }
    }
    std::fs::write(folder.join("package.deb"), deb).unwrap();
    // LZH that only stores: the size of the head, its sum, and then the head itself.
    let text = b"second";
    let crc16 = |bytes: &[u8]| bytes.iter().fold(0u16, |crc, b| (0..8).fold(crc ^ u16::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xA001 } else { c >> 1 }));
    let mut head = b"-lh0-".to_vec();
    head.extend((text.len() as u32).to_le_bytes());
    head.extend((text.len() as u32).to_le_bytes());
    head.extend([0, 0, 0x21, 0x50, 0x20, 0, 5]);
    head.extend(b"b.txt");
    head.extend(crc16(text).to_le_bytes());
    let mut lzh = vec![head.len() as u8, head.iter().fold(0u8, |a, b| a.wrapping_add(*b))];
    lzh.extend(&head);
    lzh.extend(text);
    lzh.push(0);
    std::fs::write(folder.join("japan.lzh"), lzh).unwrap();
    // RAR 4, as today's WinRAR makes only the newer kind.
    let crc32 = |bytes: &[u8]| !bytes.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    let block = |rest: Vec<u8>| [&(crc32(&rest) as u16).to_le_bytes()[..], &rest].concat();
    let mut rar = b"Rar!\x1a\x07\0".to_vec();
    rar.extend(block([&[0x73, 0, 0, 13, 0][..], &[0; 6]].concat()));
    let mut head = vec![0x74, 0, 0x80, 32 + 5, 0];
    head.extend((text.len() as u32).to_le_bytes());
    head.extend((text.len() as u32).to_le_bytes());
    head.push(2);
    head.extend(crc32(text).to_le_bytes());
    head.extend([0, 0, 0x21, 0x50, 20, 0x30, 5, 0, 0x20, 0, 0, 0]);
    head.extend(b"b.txt");
    rar.extend(block(head));
    rar.extend(text);
    rar.extend([0xC4, 0x3D, 0x7B, 0, 0x40, 7, 0]);
    std::fs::write(folder.join("four.rar"), rar).unwrap();

    let wanted = |name: &str| if matches!(name, "japan.lzh" | "four.rar") { vec!["b.txt"] } else { vec!["a.txt", "b.txt"] };
    for (name, formats) in [
        ("disc.iso", vec!["Iso"]),
        ("unix.cpio", vec!["Cpio"]),
        ("old.tar", vec!["tar"]),
        ("fast.tar.lz4", vec!["lz4", "tar"]),
        ("small.tar.lzma", vec!["lzma", "tar"]),
        ("box.cab", vec!["Cab"]),
        ("package.deb", vec!["Ar", "xz", "tar"]),
        ("japan.lzh", vec!["Lzh"]),
        ("four.rar", vec!["Rar"]),
    ] {
        // Also under a name that says something else. Only LZMA has no mark of its own.
        let wrong = folder.join(if name.ends_with("lzma") { "renamed.lzma" } else { "renamed.dat" });
        std::fs::copy(folder.join(name), &wrong).unwrap();
        for path in [folder.join(name), wrong] {
            let listing = list(&path);
            assert_eq!(listing.formats, formats, "{name}");
            let out = folder.join(format!("out {name}"));
            let report = unpack::unpack(&unpack::Order { same: Same::Replace, ..order(&path, &out) }, &quiet()).unwrap();
            assert_eq!(report.bad, [], "{name}");
            let got = tree(&out);
            assert_eq!(got.keys().map(|k| k.to_lowercase()).collect::<Vec<_>>(), wanted(name), "{name}");
            assert_eq!(got.last_key_value().unwrap().1.as_deref(), Some(&text[..]), "{name}");
        }
    }
    std::fs::write(folder.join("plain.txt"), "no archive at all".repeat(100)).unwrap();
    std::fs::write(folder.join("empty.zip"), "").unwrap();
    for (name, trouble) in [("plain.txt", Trouble::NotAnArchive), ("empty.zip", Trouble::NotAnArchive), ("nowhere.zip", Trouble::Gone)] {
        assert_eq!(Archive::open(&folder.join(name), &Keys::default(), &quiet()).err(), Some(trouble), "{name}");
    }
}

#[test]
fn passwords_are_asked_for_and_found() {
    let folder = Scratch::new("archive passwords");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    for (name, kind, hide) in [("names.7z", Kind::SevenZip, true), ("files.7z", Kind::SevenZip, false), ("files.zip", Kind::Zip, false)] {
        let to = folder.join(name);
        pack(&to, &[&top], Making { kind, password: Some("right".into()), hide_names: hide, ..Making::default() }.mended());
        let out = |n: &str| folder.join(format!("{name} {n}"));
        // Asked twice, as the first was wrong.
        let (talk, dynamic) = prepared(vec![Answer::Password("wrong".into()), Answer::Password("right".into())]);
        let report = unpack::unpack(&order(&to, &out("asked")), &dynamic).unwrap();
        assert_eq!((report.password.as_deref(), report.files), (Some("right"), 4), "{name}");
        let asked: Vec<bool> = talk.asked.lock().unwrap().iter().map(|q| matches!(q, Question::Password { again: true, .. })).collect();
        assert_eq!(asked, [false, true], "{name}");
        // Found among the saved ones, without a question.
        let keys = Keys { given: None, saved: vec!["one".into(), "right".into(), "three".into()] };
        let report = unpack::unpack(&unpack::Order { keys, ..order(&to, &out("saved")) }, &quiet()).unwrap();
        assert_eq!((report.password.as_deref(), report.bad.len()), (Some("right"), 0), "{name}");
        // Nobody knows it.
        let none = unpack::unpack(&order(&to, &out("none")), &prepared(vec![Answer::No]).1);
        assert_eq!(none, Err(Trouble::NeedsPassword), "{name}");
        assert!(!out("none").exists(), "{name}");
        let wrong = unpack::test(&to, &with("wrong"), &prepared(vec![Answer::No]).1);
        assert_eq!(wrong, Err(Trouble::WrongPassword), "{name}");
    }
}

/// A ZIP that only stores, with names that no honest program would write.
fn hostile_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut zip, mut list) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let at = zip.len() as u32;
        let crc = !bytes.iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        let mut common = vec![0x14, 0, 0, 8, 0, 0, 0, 0, 0x21, 0x50];
        common.extend(crc.to_le_bytes());
        common.extend((bytes.len() as u32).to_le_bytes());
        common.extend((bytes.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0, 0]);
        zip.extend(b"PK\x03\x04");
        zip.extend(&common);
        zip.extend(name.bytes());
        zip.extend(*bytes);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&common);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.bytes());
    }
    let at = zip.len() as u32;
    zip.extend(&list);
    zip.extend(b"PK\x05\x06\0\0\0\0");
    zip.extend((files.len() as u16).to_le_bytes());
    zip.extend((files.len() as u16).to_le_bytes());
    zip.extend((list.len() as u32).to_le_bytes());
    zip.extend(at.to_le_bytes());
    zip.extend([0, 0]);
    zip
}

/// A `.tar` of these: name, kind, where a link leads, bytes.
fn hostile_tar(files: &[(&str, u8, &str, &[u8])]) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, kind, link, bytes) in files {
        let mut head = [0u8; 512];
        head[..name.len()].copy_from_slice(name.as_bytes());
        head[100..107].copy_from_slice(b"0000644");
        head[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
        head[136..147].copy_from_slice(b"13737500000");
        head[156] = *kind;
        head[157..157 + link.len()].copy_from_slice(link.as_bytes());
        head[257..265].copy_from_slice(b"ustar\x0000");
        head[148..156].fill(b' ');
        let sum: u32 = head.iter().map(|b| u32::from(*b)).sum();
        head[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        tar.extend(head);
        tar.extend(*bytes);
        tar.resize(tar.len().next_multiple_of(512), 0);
    }
    tar.resize(tar.len() + 1024, 0);
    tar
}

#[test]
fn nothing_leaves_the_chosen_folder() {
    let folder = Scratch::new("archive hostile");
    let zip = folder.join("evil.zip");
    let absolute = format!("{}/absolute.txt", folder.display()).replace('\\', "/");
    std::fs::write(
        &zip,
        hostile_zip(&[
            ("../../up.txt", b"1"),
            ("fine/../../../side.txt", b"2"),
            (&absolute, b"3"),
            ("a.txt:stream", b"4"),
            ("NUL", b"5"),
            ("same.txt", b"6"),
            ("SAME.txt", b"7"),
            ("dot./x. ", b"8"),
            ("photo\u{202E}gpj.exe", b"9"),
        ]),
    )
    .unwrap();
    let out = folder.join("deep").join("chosen");
    let before = names(&folder);
    let report = unpack::unpack(&order(&zip, &out), &quiet()).unwrap();
    assert_eq!((report.files, report.bad.len()), (9, 0));
    assert!(report.renamed >= 6);
    let after: Vec<String> = names(&folder).into_iter().filter(|n| !before.contains(n) && n != "deep" && n != r"deep\chosen").collect();
    assert!(after.iter().all(|n| n.starts_with(r"deep\chosen\")), "{after:?}");
    assert_eq!(std::fs::read(out.join("same.txt")).unwrap(), b"6");
    assert_eq!(std::fs::read(out.join("SAME (2).txt")).unwrap(), b"7");
    assert!(out.join("up.txt").exists() && out.join("photo_gpj.exe").exists());
    // Nothing hides behind another file.
    assert!(std::fs::metadata(format!("{}:stream", out.join("a.txt").display())).is_err());
}

#[test]
fn links_become_copies_or_nothing() {
    let folder = Scratch::new("archive links");
    let secret = folder.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    let tar = folder.join("links.tar");
    std::fs::write(
        &tar,
        hostile_tar(&[
            ("lib/a.so.1", b'0', "", b"library"),
            ("lib/a.so", b'2', "a.so.1", b""),
            ("lib/chain", b'2', "a.so", b""),
            ("hard.txt", b'1', "lib/a.so.1", b""),
            ("out", b'2', "../..", b""),
            ("out/planted.txt", b'0', "", b"planted"),
            ("steal", b'2', "../secret.txt", b""),
            ("root", b'2', "/etc/passwd", b""),
            ("hardout", b'1', "../secret.txt", b""),
        ]),
    )
    .unwrap();
    let out = folder.join("x").join("chosen");
    let report = unpack::unpack(&order(&tar, &out), &quiet()).unwrap();
    for name in [r"lib\a.so", r"lib\chain", "hard.txt"] {
        let path = out.join(name);
        assert_eq!(std::fs::read(&path).unwrap(), b"library", "{name}");
        assert!(!path.symlink_metadata().unwrap().is_symlink());
    }
    assert_eq!(report.copied, 3);
    let mut left = report.left_out.clone();
    left.sort();
    assert!(["out", "root", "steal"].iter().all(|n| left.iter().any(|l| l == n)), "{left:?}");
    // The link was never made, so this is a plain file in a plain folder.
    assert!(out.join("out").join("planted.txt").exists() && !folder.join("planted.txt").exists());
    assert!(!out.join("steal").exists());
    // A folder on the way that already leads elsewhere is not used.
    let elsewhere = folder.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let second = folder.join("second");
    std::fs::create_dir(&second).unwrap();
    let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(second.join("lib")).arg(&elsewhere).output().unwrap();
    assert!(made.status.success());
    let report = unpack::unpack(&order(&tar, &second), &quiet()).unwrap();
    assert!(report.bad.iter().any(|(n, _)| n == r"lib\a.so.1"), "{:?}", report.bad);
    assert_eq!(names(&elsewhere), Vec::<String>::new());
    std::fs::remove_dir(second.join("lib")).unwrap();
}

#[test]
fn it_asks_before_much_comes_out() {
    let folder = Scratch::new("archive safety");
    // 1.2 GB of nothing, packed twice. It is never written.
    let bomb = folder.join("bomb.gz");
    {
        let mut packer = zstd::Encoder::new(std::fs::File::create(folder.join("bomb.zst")).unwrap(), 3).unwrap();
        std::io::copy(&mut std::io::Read::take(std::io::repeat(0), 1_200 << 20), &mut packer).unwrap();
        packer.finish().unwrap();
    }
    let bomb = bomb.with_extension("zst");
    let size = std::fs::metadata(&bomb).unwrap().len();
    assert!(size < 200_000);
    let (talk, dynamic) = prepared(vec![Answer::No]);
    let out = folder.join("out");
    assert_eq!(unpack::unpack(&order(&bomb, &out), &dynamic), Err(Trouble::Stopped));
    let asked = talk.asked.lock().unwrap().clone();
    assert!(matches!(asked[..], [Question::Grows { packed, .. }] if packed == size), "{asked:?}");
    assert!(!out.exists() || names(&out).is_empty(), "the half file is gone");

    // The mark of the internet goes along, and only the zone.
    let zip = folder.join("web.zip");
    std::fs::write(&zip, hostile_zip(&[("setup.exe", b"MZ"), ("folder/read.txt", b"text")])).unwrap();
    std::fs::write(format!("{}:Zone.Identifier", zip.display()), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://a.example/private\r\n").unwrap();
    assert!(list(&zip).from_web);
    let out = folder.join("web");
    unpack::unpack(&order(&zip, &out), &quiet()).unwrap();
    for name in ["setup.exe", r"folder\read.txt"] {
        let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", out.join(name).display())).unwrap();
        assert_eq!(mark, "[ZoneTransfer]\r\nZoneId=3\r\n", "{name}");
    }
}

#[test]
fn what_is_there_is_not_overwritten_unasked() {
    let folder = Scratch::new("archive same");
    let zip = folder.join("a.zip");
    std::fs::write(&zip, hostile_zip(&[("a.txt", b"new a"), ("b.txt", b"new b"), ("c.txt", b"new c")])).unwrap();
    let out = folder.join("out");
    std::fs::create_dir(&out).unwrap();
    let old = || ["a.txt", "b.txt", "c.txt"].iter().for_each(|n| std::fs::write(out.join(n), "old").unwrap());
    let read = |n: &str| std::fs::read_to_string(out.join(n)).unwrap();
    old();
    let (talk, dynamic) = prepared(vec![Answer::Same(Same::Skip, false), Answer::Same(Same::Replace, false), Answer::Same(Same::Both, false)]);
    let report = unpack::unpack(&order(&zip, &out), &dynamic).unwrap();
    assert_eq!((read("a.txt"), read("b.txt"), read("c.txt"), read("c (2).txt")), ("old".into(), "new b".into(), "old".into(), "new c".into()));
    assert_eq!((report.files, report.skipped, talk.asked.lock().unwrap().len()), (2, 1, 3));
    old();
    let (talk, dynamic) = prepared(vec![Answer::Same(Same::Replace, true)]);
    unpack::unpack(&order(&zip, &out), &dynamic).unwrap();
    assert_eq!((read("a.txt"), read("c.txt"), talk.asked.lock().unwrap().len()), ("new a".into(), "new c".into(), 1));
    // Damaged in the middle: the old file stays.
    old();
    let mut bytes = std::fs::read(&zip).unwrap();
    let at = bytes.windows(5).position(|w| w == b"new b").unwrap();
    bytes[at] ^= 0xFF;
    std::fs::write(&zip, bytes).unwrap();
    let report = unpack::unpack(&unpack::Order { same: Same::Replace, ..order(&zip, &out) }, &quiet()).unwrap();
    assert_eq!((read("a.txt"), read("b.txt")), ("new a".into(), "old".into()));
    assert_eq!(report.bad, [("b.txt".to_owned(), Trouble::Damaged)]);
    assert_eq!(names(&out).len(), 4, "no half file is left: {:?}", names(&out));
    assert_eq!(unpack::test(&zip, &Keys::default(), &quiet()).unwrap().bad, [("b.txt".to_owned(), Trouble::Damaged)]);

    // In a folder of its own, unless everything is in one already.
    let own = |archive: &Path| unpack::unpack(&unpack::Order { own_folder: true, same: Same::Both, ..order(archive, &folder.join("own")) }, &quiet()).unwrap().to;
    assert_eq!(own(&zip), folder.join("own").join("a"));
    let one = folder.join("b.tar.zip");
    std::fs::write(&one, hostile_zip(&[("Top/a.txt", b"1"), ("Top/in/b.txt", b"2")])).unwrap();
    assert_eq!(own(&one), folder.join("own").join("Top"));
    assert!(folder.join("own").join("Top").join("in").join("b.txt").exists());
    // Only a few, and without the folders above them.
    let entries = list(&one).entries;
    let some = unpack::Order { items: Some(vec![entries[1].index]), base: "Top".into(), ..order(&one, &folder.join("some")) };
    unpack::unpack(&some, &quiet()).unwrap();
    assert_eq!(names(&folder.join("some")), ["in", r"in\b.txt"]);
}

#[test]
fn archives_are_changed_inside() {
    let folder = Scratch::new("archive changes");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    std::fs::write(folder.join("new.txt"), "brand new").unwrap();
    std::fs::write(folder.join("empty.txt"), "not empty now").unwrap();
    let changes = Changes {
        delete: vec![r"My things\one\two three".into()],
        rename: vec![(r"My things\read me.txt".into(), r"My things\خوانده.txt".into()), (r"My things\empty folder".into(), r"My things\still empty".into())],
        add: vec![(folder.join("new.txt"), r"My things\one\new.txt".into()), (folder.join("empty.txt"), r"My things\empty.txt".into())],
        new_folders: vec!["Fresh".into()],
    };
    for (name, making) in [
        ("a.7z", Making::default()),
        ("locked.7z", Making { password: Some("pw".into()), hide_names: true, ..Making::default() }),
        ("a.zip", Making { kind: Kind::Zip, ..Making::default() }),
        ("a.tar", Making { kind: Kind::Tar, ..Making::default() }),
        ("a.tar.gz", Making { kind: Kind::Gz, ..Making::default() }),
        ("a.tar.zst", Making { kind: Kind::Zst, ..Making::default() }),
        ("a.wim", Making { kind: Kind::Wim, ..Making::default() }),
    ] {
        let to = folder.join(name);
        let password = making.password.clone();
        pack(&to, &[&top], making.mended());
        let keys = Keys { given: password.clone(), saved: Vec::new() };
        let report = make::change(&to, &changes, &keys, &quiet()).unwrap_or_else(|t| panic!("{name}: {t:?}"));
        assert_eq!(report.bad, [], "{name}");
        let out = folder.join(format!("out {name}"));
        unpack::unpack(&unpack::Order { keys: keys.clone(), ..order(&to, &out) }, &quiet()).unwrap();
        let got = tree(&out);
        let expected = ["Fresh", "My things", r"My things\empty.txt", r"My things\one", r"My things\one\new.txt", r"My things\one\فیلم خوب 🎬.bin", r"My things\still empty", r"My things\خوانده.txt"];
        assert_eq!(got.keys().collect::<Vec<_>>(), expected, "{name}");
        assert_eq!(got[r"My things\empty.txt"].as_deref(), Some(&b"not empty now"[..]), "{name}");
        assert_eq!(got[r"My things\one\فیلم خوب 🎬.bin"].as_deref(), Some(&noise(150_000, 7)[..]), "{name}");
        let listing = Archive::open(&to, &keys, &quiet()).unwrap().listing().unwrap();
        assert_eq!(listing.hidden, password.is_some(), "{name}");
        seven(&["t", &format!("-p{}", password.unwrap_or("x".into())), to.to_str().unwrap()], &folder);
        // Two of one name do not come about.
        let twice = Changes { rename: vec![(r"My things\empty.txt".into(), r"My things\one\new.txt".into())], ..Changes::default() };
        let before = std::fs::read(&to).unwrap();
        assert!(make::change(&to, &twice, &keys, &quiet()).is_err(), "{name}");
        assert!(std::fs::read(&to).unwrap() == before, "a change that fails leaves the archive");
    }
    let left: Vec<String> = std::fs::read_dir(&*folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("changing") || n.contains("before")).collect();
    assert!(left.is_empty(), "{left:?}");
    // It breaks off while it writes: a file that somebody holds.
    let to = folder.join("a.7z");
    let before = std::fs::read(&to).unwrap();
    let (talk, dynamic) = prepared(Vec::new());
    talk.stop.store(true, Relaxed);
    assert_eq!(make::change(&to, &changes, &Keys::default(), &dynamic), Err(Trouble::Stopped));
    assert!(std::fs::read(&to).unwrap() == before);
}

#[test]
fn one_kind_becomes_another_and_the_rest_is_saved() {
    let folder = Scratch::new("archive repair");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    let zip = folder.join("a.zip");
    pack(&zip, &[&top], Making { kind: Kind::Zip, ..Making::default() }.mended());
    let to = folder.join("a.7z");
    let convert = Convert { archive: zip.clone(), to: to.clone(), making: Making::default(), same: Same::Ask, keys: Keys::default(), rescue: false };
    let report = make::convert(&convert, &quiet()).unwrap();
    assert_eq!((report.files, report.bad.len(), report.to.clone()), (4, 0, to.clone()));
    compare(&folder, "converted", &to, None, &top);

    // Without its list at the end, and with one file damaged.
    let mut bytes = std::fs::read(&zip).unwrap();
    let end = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    bytes.truncate(end);
    let at = bytes.windows(8).position(|w| w == b"deep.dat").unwrap() + 100;
    bytes[at] ^= 0xFF;
    let broken = folder.join("broken.zip");
    std::fs::write(&broken, bytes).unwrap();
    let report = make::repair(&broken, &Keys::default(), &quiet()).unwrap();
    assert_eq!(report.to, folder.join("broken (repaired).zip"));
    assert_eq!(report.bad.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), [r"My things\one\two three\deep.dat"]);
    let saved = list(&report.to);
    assert_eq!((saved.files(), saved.trouble), (3, None));
    assert!(broken.exists());
    let left: Vec<String> = std::fs::read_dir(&*folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".work-")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Only where WinRAR is installed.
#[test]
fn winrar_makes_rar() {
    if rar::program().is_none() {
        return;
    }
    let folder = Scratch::new("archive rar");
    std::fs::create_dir(folder.join("in")).unwrap();
    let top = things(&folder.join("in"));
    let rar = |making: Making| Making { kind: Kind::Rar, ..making };
    for (name, making) in [
        ("plain.rar", rar(Making { comment: "سلام".into(), recovery: 5, ..Making::default() })),
        ("locked.rar", rar(Making { password: Some("a b-1!".into()), solid: false, ..Making::default() })),
        ("hidden.rar", rar(Making { password: Some("pw".into()), hide_names: true, ..Making::default() })),
        ("cut.rar", rar(Making { split: Some(70_000), level: 1, ..Making::default() })),
    ] {
        let to = folder.join(name);
        let password = making.password.clone();
        let (split, comment) = (making.split.is_some(), making.comment.clone());
        let hidden = making.hide_names;
        let report = pack(&to, &[&top], making);
        let keys = Keys { given: password.clone().filter(|_| hidden), saved: Vec::new() };
        let listing = Archive::open(&report.to, &keys, &quiet()).unwrap().listing().unwrap();
        assert_eq!((listing.formats.as_slice(), listing.files(), listing.comment.trim()), (["Rar5".to_owned()].as_slice(), 4, comment.as_str()), "{name}");
        assert_eq!((listing.parts.len() > 1, listing.hidden), (split, hidden), "{name}");
        compare(&folder, name, &report.to, password.as_deref(), &top);
        if split {
            let last = listing.parts.last().unwrap();
            assert_eq!(list(last).files(), 4, "any part opens it");
            std::fs::remove_file(last).unwrap();
            let lost = Archive::open(&report.to, &Keys::default(), &quiet()).unwrap().listing().unwrap().trouble;
            assert!(matches!(&lost, Some(Trouble::PartMissing(n)) if *n == *last.file_name().unwrap().to_string_lossy()), "{lost:?}");
            continue;
        }
        std::fs::write(folder.join("new.txt"), "brand new").unwrap();
        let changes = Changes {
            delete: vec![r"My things\one\two three".into()],
            rename: vec![(r"My things\read me.txt".into(), r"My things\other.txt".into())],
            add: vec![(folder.join("new.txt"), r"My things\one\new.txt".into())],
            new_folders: vec![r"My things\Fresh".into()],
        };
        let keys = Keys { given: password.clone(), saved: Vec::new() };
        make::change(&to, &changes, &keys, &quiet()).unwrap_or_else(|t| panic!("{name}: {t:?}"));
        let out = folder.join(format!("changed {name}"));
        unpack::unpack(&unpack::Order { keys, ..order(&to, &out) }, &quiet()).unwrap();
        assert_eq!(names(&out), ["My things", r"My things\Fresh", r"My things\empty folder", r"My things\empty.txt", r"My things\one", r"My things\one\new.txt", r"My things\one\فیلم خوب 🎬.bin", r"My things\other.txt"], "{name}");
    }
    // Only the one that is meant, not others of the same name.
    let two = folder.join("two.rar");
    std::fs::create_dir_all(folder.join("twice").join("sub")).unwrap();
    std::fs::write(folder.join("twice").join("a.txt"), "1").unwrap();
    std::fs::write(folder.join("twice").join("sub").join("a.txt"), "2").unwrap();
    pack(&two, &[&folder.join("twice").join("a.txt"), &folder.join("twice").join("sub")], rar(Making::default()));
    assert_eq!(list(&two).files(), 2);
    make::change(&two, &Changes { delete: vec!["a.txt".into()], ..Changes::default() }, &Keys::default(), &quiet()).unwrap();
    assert_eq!(list(&two).entries.iter().filter(|e| !e.dir).map(|e| e.path.as_str()).collect::<Vec<_>>(), [r"sub\a.txt"]);
    let foreign = make::Order { to: folder.join("foreign.rar"), sources: vec![top.clone()], making: rar(Making { password: Some("گذر".into()), ..Making::default() }), same: Same::Ask, delete_after: false, test: false };
    assert!(matches!(make::make(&foreign, &quiet()), Err(Trouble::Windows(_))) && !foreign.to.exists());
    // Mended with the recovery record that it was given.
    let plain = folder.join("plain.rar");
    let mut bytes = std::fs::read(&plain).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..middle + 40].fill(0);
    let hurt = folder.join("hurt.rar");
    std::fs::write(&hurt, bytes).unwrap();
    assert!(!unpack::test(&hurt, &Keys::default(), &quiet()).unwrap().bad.is_empty());
    let report = make::repair(&hurt, &Keys::default(), &quiet()).unwrap();
    assert_eq!(unpack::test(&report.to, &Keys::default(), &quiet()).unwrap().bad, []);
}
