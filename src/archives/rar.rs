//! RAR archives are made and changed only by WinRAR's own `Rar.exe`, and only when WinRAR is
//! installed. The licence of the code that opens them forbids to make them with it.

use super::make::{Changes, Making, Order};
use super::names;
use super::open::Archive;
use super::unpack::Report;
use super::{Answer, Question, Result, Same, Talk, Trouble};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::OnceLock;

/// `Rar.exe` of an installed WinRAR.
pub fn program() -> Option<&'static Path> {
    static ONCE: OnceLock<Option<PathBuf>> = OnceLock::new();
    ONCE.get_or_init(|| {
        let said = ["exe64", "exe32"].iter().find_map(|n| crate::win::reg_string(r"SOFTWARE\WinRAR", n));
        let beside = said.and_then(|exe| Some(Path::new(&exe).parent()?.join("Rar.exe")));
        let usual = std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("WinRAR").join("Rar.exe"));
        beside.into_iter().chain(usual).find(|p| p.is_file())
    })
    .as_deref()
}

/// Runs it and reads its percents. `password` goes through its input, where no other program sees it.
/// There it takes only plain letters. On its command line it would take all, but there others could read it.
fn run(words: &[String], folder: Option<&Path>, password: Option<&str>, talk: &Arc<dyn Talk>) -> Result<i32> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let program = program().ok_or(Trouble::Cannot)?;
    if password.is_some_and(|p| !p.bytes().all(|b| (b' '..=b'~').contains(&b))) {
        return Err(Trouble::Windows("WinRAR takes only passwords with English letters, digits and signs here.".into()));
    }
    let mut command = Command::new(program);
    command.args(words).creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let mut child = command.spawn()?;
    if let Some(mut to) = child.stdin.take()
        && let Some(password) = password
    {
        let _ = to.write_all(format!("{password}\r\n").as_bytes());
    }
    let mut out = child.stdout.take().ok_or(Trouble::Crashed)?;
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut piece, mut number) = ([0; 4096], String::new());
        while let Ok(n @ 1..) = out.read(&mut piece) {
            for &b in &piece[..n] {
                match b {
                    b'0'..=b'9' if number.len() < 3 => number.push(b as char),
                    b'%' => {
                        let _ = number.parse::<u64>().map(|p| tell.send(p));
                        number.clear();
                    }
                    _ => number.clear(),
                }
            }
        }
    });
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(-1));
        }
        if !talk.goes_on() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Trouble::Stopped);
        }
        if let Ok(percent) = told.recv_timeout(std::time::Duration::from_millis(100)) {
            talk.progress(percent.min(100), 100);
        }
    }
}

/// What its exit codes mean. 1 is only a warning.
fn went(code: i32) -> Result<bool> {
    match code {
        0 => Ok(true),
        1 => Ok(false),
        3 => Err(Trouble::Damaged),
        5 => Err(Trouble::NoRoom),
        6 => Err(Trouble::Gone),
        8 => Err(Trouble::Windows("There is not enough memory. Choose a smaller dictionary.".into())),
        10 => Err(Trouble::Gone),
        11 => Err(Trouble::WrongPassword),
        255 => Err(Trouble::Stopped),
        code => Err(Trouble::Windows(format!("WinRAR could not do it (code {code})."))),
    }
}

/// A list of names in a file of its own, as a command line has an end. It is gone afterwards.
struct List(PathBuf);

impl List {
    fn new(lines: &[String], name: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("toolbox-{name}-{}.txt", std::process::id()));
        let mut text = vec![0xFF, 0xFE];
        text.extend(lines.iter().flat_map(|l| l.encode_utf16().chain("\r\n".encode_utf16())).flat_map(u16::to_le_bytes));
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }

    fn word(&self) -> String {
        format!("@{}", self.0.display())
    }
}

impl Drop for List {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// So that it asks nothing, reads nobody's settings, and takes names as they are.
fn quiet() -> Vec<String> {
    ["-y", "-o+", "-cfg-", "-idcdn", "-scul"].map(str::to_owned).to_vec()
}

pub fn make(order: &Order, making: &Making, talk: &Arc<dyn Talk>) -> Result<Report> {
    let mut to = std::path::absolute(&order.to)?;
    let several = |to: &Path| to.with_extension("part1.rar");
    let there = |to: &Path| to.exists() || making.split.is_some() && several(to).exists();
    if there(&to) {
        let about = std::fs::metadata(&to).or_else(|_| std::fs::metadata(several(&to)))?;
        let mut same = order.same;
        if same == Same::Ask {
            let time = about.modified().map_or(0, super::unpack::ticks);
            match talk.ask(Question::Exists { path: to.clone(), old: (about.len(), time), new: (None, None) }) {
                Answer::Same(answer, _) => same = answer,
                _ => return Err(Trouble::Stopped),
            }
        }
        match same {
            Same::Replace => {}
            Same::Both => to = names::free(&to, there),
            _ => return Ok(Report { to, skipped: 1, ..Report::default() }),
        }
    }
    // It is made in a folder of its own, so that a failure leaves the old one.
    let shop = to.with_file_name(format!("{}.making-{}", to.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    std::fs::create_dir(&shop)?;
    let done = make_in(&shop, &to, order, making, talk);
    let _ = std::fs::remove_dir_all(&shop);
    done
}

fn make_in(shop: &Path, to: &Path, order: &Order, making: &Making, talk: &Arc<dyn Talk>) -> Result<Report> {
    // Without `-r`, which would look for files of the same name in all folders below.
    let mut words = vec!["a".to_owned(), "-ep1".into(), "-tsmca".into(), "-ma5".into()];
    words.extend(quiet());
    // Theirs goes from 0 to 5.
    words.push(format!("-m{}", [0, 1, 1, 2, 2, 3, 3, 4, 4, 5][making.level as usize]));
    words.push(if making.solid { "-s" } else { "-s-" }.into());
    words.extend(making.dictionary.map(|d| format!("-md{}m", d.max(1).next_power_of_two())));
    words.extend(making.threads.map(|t| format!("-mt{}", t.min(64))));
    words.extend(making.split.map(|s| format!("-v{s}b")));
    if making.recovery > 0 {
        words.push(format!("-rr{}p", making.recovery.min(100)));
    }
    if making.sfx {
        words.push("-sfx".into());
    }
    if making.password.is_some() {
        words.push(if making.hide_names { "-hp" } else { "-p" }.into());
    }
    let comment = if making.comment.is_empty() { None } else { Some(List::new(&[making.comment.clone()], "comment")?) };
    words.extend(comment.iter().map(|c| format!("-z{}", c.0.display())));
    let sources: Vec<String> = order.sources.iter().map(|s| std::path::absolute(s).map(|s| s.to_string_lossy().into_owned())).collect::<std::io::Result<_>>()?;
    let list = List::new(&sources, "files")?;
    words.push("--".into());
    let name = to.file_name().unwrap_or_default();
    words.push(shop.join(name).to_string_lossy().into_owned());
    words.push(list.word());
    let whole = went(run(&words, None, making.password.as_deref(), talk)?)?;
    let mut made: Vec<PathBuf> = std::fs::read_dir(shop)?.flatten().map(|e| e.path()).collect();
    made.sort_by_key(|p| (p.as_os_str().len(), p.clone()));
    let mut first = None;
    for from in &made {
        let to = to.with_file_name(from.file_name().unwrap_or_default());
        std::fs::rename(from, &to)?;
        first.get_or_insert(to);
    }
    let mut report = Report { to: first.ok_or(Trouble::Gone)?, ..Report::default() };
    let keys = super::Keys { given: making.password.clone(), saved: Vec::new() };
    let listing = Archive::open(&report.to, &keys, talk)?.listing()?;
    (report.files, report.bytes) = (listing.files() as u64, listing.bytes());
    if !whole {
        report.bad.push((String::new(), Trouble::Windows("WinRAR could not read some of the files.".into())));
    }
    if order.test || order.delete_after {
        report.bad.extend(super::unpack::test(&report.to, &keys, talk)?.bad);
    }
    if order.delete_after && report.bad.is_empty() {
        crate::win::recycle(&sources).map_err(Trouble::Windows)?;
    }
    Ok(report)
}

/// Works on a copy, which then takes the place of the old one.
pub fn change(archive: &Archive, changes: &Changes, talk: &Arc<dyn Talk>) -> Result<Report> {
    if program().is_none() || archive.parts.len() > 1 {
        return Err(Trouble::Cannot);
    }
    let place = std::path::absolute(&archive.path)?;
    let shop = place.with_file_name(format!("{}.changing-{}", place.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    std::fs::create_dir(&shop)?;
    let done = change_in(&shop, &place, archive, changes, talk);
    let _ = std::fs::remove_dir_all(&shop);
    done
}

fn change_in(shop: &Path, place: &Path, archive: &Archive, changes: &Changes, talk: &Arc<dyn Talk>) -> Result<Report> {
    let copy = shop.join(place.file_name().unwrap_or_default());
    std::fs::copy(place, &copy)?;
    let copy_word = copy.to_string_lossy().into_owned();
    let password = archive.password.as_deref();
    let with = |first: &str| {
        let mut words = vec![first.to_owned()];
        words.extend(quiet());
        if password.is_some() {
            words.push(if archive.hidden { "-hp" } else { "-p" }.into());
        }
        words
    };
    let mut files = 0;
    if !changes.delete.is_empty() {
        let list = List::new(&changes.delete, "delete")?;
        let mut words = with("d");
        words.extend(["--".into(), copy_word.clone(), list.word()]);
        // 10: there was nothing of that name, as with a folder that is only a part of a name.
        went(run(&words, None, password, talk)?)?;
    }
    if !changes.rename.is_empty() {
        let list = List::new(&changes.rename.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect::<Vec<_>>(), "rename")?;
        let mut words = with("rn");
        words.extend(["--".into(), copy_word.clone(), list.word()]);
        went(run(&words, None, password, talk)?)?;
    }
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (source, to) in &changes.add {
        let source = std::path::absolute(source)?;
        let folder = to.rsplit_once('\\').map(|(f, _)| f.to_owned()).unwrap_or_default();
        let source = source.to_string_lossy().into_owned();
        match groups.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, all)) => all.push(source),
            None => groups.push((folder, vec![source])),
        }
    }
    let empty = shop.join("new");
    for name in &changes.new_folders {
        let (folder, own) = name.rsplit_once('\\').unwrap_or(("", name));
        let Some((own, _)) = names::clean(own) else { continue };
        std::fs::create_dir_all(empty.join(&own))?;
        groups.push((folder.to_owned(), vec![empty.join(own).to_string_lossy().into_owned()]));
    }
    for (folder, sources) in &groups {
        let list = List::new(sources, "add")?;
        let mut words = with("a");
        words.extend(["-ep1".into(), "-tsmca".into()]);
        if !folder.is_empty() {
            words.push(format!("-ap{folder}"));
        }
        words.extend(["--".into(), copy_word.clone(), list.word()]);
        went(run(&words, None, password, talk)?)?;
        files += sources.len() as u64;
    }
    // Nothing takes the place of the old one that cannot be opened. WinRAR deletes an empty archive.
    if copy.exists() {
        Archive::open(&copy, &super::Keys { given: archive.password.clone(), saved: Vec::new() }, talk)?.entries()?;
    } else {
        return Err(Trouble::Windows("A RAR cannot be empty. Delete the archive itself.".into()));
    }
    super::make::swap(&copy, place)?;
    Ok(Report { to: place.to_owned(), files, password: archive.password.clone(), ..Report::default() })
}

/// Mends a RAR with what WinRAR put in it for that. `None` when it is no RAR or WinRAR is not here.
pub fn repair(archive: &Path, talk: &Arc<dyn Talk>) -> Result<Option<Report>> {
    let mut head = [0; 6];
    let is_rar = std::fs::File::open(archive)?.read_exact(&mut head).is_ok() && &head == b"Rar!\x1a\x07";
    if !is_rar || program().is_none() {
        return Ok(None);
    }
    let archive = std::path::absolute(archive)?;
    let shop = archive.with_file_name(format!("{}.repairing-{}", archive.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    std::fs::create_dir(&shop)?;
    let done = (|| {
        let mut words = vec!["r".to_owned()];
        words.extend(quiet());
        words.extend(["--".into(), archive.to_string_lossy().into_owned(), format!("{}\\", shop.display())]);
        went(run(&words, None, None, talk)?)?;
        // `fixed.name.rar` was mended, `rebuilt.name.rar` was only put together from what is left.
        let made: Vec<PathBuf> = std::fs::read_dir(&shop)?.flatten().map(|e| e.path()).collect();
        let Some(fixed) = made.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("fixed."))) else { return Ok(None) };
        let to = archive.with_file_name(format!("{} (repaired).rar", archive.file_stem().unwrap_or_default().to_string_lossy()));
        let to = names::free(&to, Path::exists);
        std::fs::rename(fixed, &to)?;
        if let Some(zone) = names::zone_of(&archive) {
            let _ = names::mark(&to, zone);
        }
        Ok(Some(Report { to, ..Report::default() }))
    })();
    let _ = std::fs::remove_dir_all(&shop);
    match done {
        // Then what is left is saved in the other way.
        Err(Trouble::Stopped) => Err(Trouble::Stopped),
        done => Ok(done.unwrap_or(None)),
    }
}
