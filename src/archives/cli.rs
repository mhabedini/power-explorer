//! Archives without a window, for scripts: `WindowsToolbox.exe --archive test photos.rar`.
//!
//! Ends with 0 when all is well, 1 when something in the archive was wrong, and 2 when it did not
//! work at all. Nobody can be asked, so what needs an answer fails, unless a word allows it.

use super::make::{self, Kind, Making};
use super::worker::{Outcome, Task, run};
use super::{Answer, Keys, Question, Result, Same, Talk, Trouble, unpack};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

pub const HELP: &str = "\
WindowsToolbox.exe --archive list    ARCHIVE
WindowsToolbox.exe --archive test    ARCHIVE
WindowsToolbox.exe --archive unpack  ARCHIVE [FOLDER]
WindowsToolbox.exe --archive pack    ARCHIVE FILE [FILE ...]
WindowsToolbox.exe --archive sums    FILE [FILE ...]

  --password-in       the password is the first line of the input
  --hide-names        with a password: hide the names, too
  --level 0..9        how strongly to pack
  --part SIZE         parts of so many MB
  --replace, --skip, --both
                      what to do when a file is there already
  --large             unpack also what becomes very large

The ending of ARCHIVE says how it is packed: 7z, zip, tar, tar.gz, tar.bz2,
tar.xz, tar.zst, wim, and rar where WinRAR is installed.
";

struct Quiet {
    same: Same,
    large: bool,
}

impl Talk for Quiet {
    fn goes_on(&self) -> bool {
        true
    }

    fn progress(&self, _: u64, _: u64) {}

    fn at(&self, _: &str) {}

    fn ask(&self, what: Question) -> Answer {
        match what {
            Question::Exists { path, .. } if self.same == Same::Ask => {
                say(&format!("{} is there already. Use --replace, --skip or --both.", path.display()));
                Answer::No
            }
            Question::Exists { .. } => Answer::Same(self.same, true),
            Question::Grows { .. } if self.large => Answer::Yes,
            Question::Grows { .. } => {
                say("It becomes very large. Use --large if you trust it.");
                Answer::No
            }
            Question::Password { .. } | Question::Room { .. } => Answer::No,
        }
    }
}

fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
}

/// Which kind the name asks for.
fn kind_of(name: &str) -> Option<Kind> {
    let name = name.to_lowercase();
    let several = Kind::ALL.into_iter().filter(|k| k.holds_one()).find(|k| name.ends_with(&format!(".{}", k.ending(true))));
    several.or_else(|| Kind::ALL.into_iter().find(|k| name.ends_with(&format!(".{}", k.ending(false)))))
}

#[derive(Debug)]
struct Call {
    task: Task,
    same: Same,
    large: bool,
}

/// Reads the words. `line` gives the password.
fn read(words: &[&str], line: impl FnOnce() -> Option<String>) -> std::result::Result<Call, String> {
    let (mut same, mut large, mut ask, mut making, mut plain) = (Same::Ask, false, false, Making::default(), Vec::new());
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        let mut number = || rest.next().and_then(|n| n.parse::<u64>().ok()).ok_or(format!("{word} needs a number"));
        match *word {
            "--password-in" => ask = true,
            "--hide-names" => making.hide_names = true,
            "--level" => making.level = number()?.min(9) as u8,
            "--part" => making.split = Some(number()?.clamp(1, 1 << 30) << 20),
            "--replace" => same = Same::Replace,
            "--skip" => same = Same::Skip,
            "--both" => same = Same::Both,
            "--large" => large = true,
            w if w.starts_with("--") => return Err(format!("{w} is not known")),
            w => plain.push(PathBuf::from(w)),
        }
    }
    let password = ask.then(line).flatten().filter(|p| !p.is_empty());
    let keys = Keys { given: password.clone(), saved: Vec::new() };
    let task = match &plain[..] {
        [verb, archive] if verb.as_os_str() == "list" => Task::List { archive: archive.clone(), keys },
        [verb, archive] if verb.as_os_str() == "test" => Task::Test { archive: archive.clone(), keys },
        [verb, archive, to @ ..] if verb.as_os_str() == "unpack" && to.len() < 2 => {
            let to = to.first().cloned().unwrap_or_else(|| PathBuf::from("."));
            Task::Unpack(unpack::Order { archive: archive.clone(), to, items: None, base: String::new(), own_folder: false, same, keep_damaged: false, keys })
        }
        [verb, archive, sources @ ..] if verb.as_os_str() == "pack" && !sources.is_empty() => {
            making.kind = kind_of(&archive.to_string_lossy()).ok_or("The ending of the archive is not known")?;
            making.method = making.kind.methods().first().copied().unwrap_or_default();
            making.password = password;
            let sources = sources.iter().map(|s| std::path::absolute(s).unwrap_or_else(|_| s.clone())).collect();
            Task::Make(make::Order { to: archive.clone(), sources, making, same, delete_after: false, test: false })
        }
        [verb, files @ ..] if verb.as_os_str() == "sums" && !files.is_empty() => Task::SumsOf(files.to_vec()),
        _ => return Err(String::new()),
    };
    Ok(Call { task, same, large })
}

/// The exit code.
pub fn serve(words: &[&str]) -> i32 {
    // Started from a console, it writes there, though it has no console of its own.
    unsafe {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
        if GetStdHandle(STD_OUTPUT_HANDLE).map_or(true, |h| h.is_invalid() || h.0.is_null()) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    let line = || {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).ok()?;
        Some(line.trim_end_matches(['\r', '\n']).to_owned())
    };
    let call = match read(words, line) {
        Ok(call) => call,
        Err(why) => {
            say(&if why.is_empty() { HELP.to_owned() } else { format!("{why}\n\n{HELP}") });
            return 2;
        }
    };
    let talk: Arc<dyn Talk> = Arc::new(Quiet { same: call.same, large: call.large });
    tell(run(call.task, &talk))
}

fn tell(outcome: Result<Outcome>) -> i32 {
    match outcome {
        Ok(Outcome::Listing(all)) => {
            for e in &all.entries {
                say(&format!("{:>15}  {}  {}{}", e.size.unwrap_or(0), e.crc.map_or_else(|| " ".repeat(8), |c| format!("{c:08X}")), e.path, if e.dir { "\\" } else { "" }));
            }
            i32::from(all.trouble.is_some())
        }
        Ok(Outcome::Report(report)) => {
            for (name, trouble) in &report.bad {
                say(&format!("{name}: {}", trouble.text()));
            }
            for name in &report.left_out {
                say(&format!("{name}: a link that was left out"));
            }
            say(&format!("{} files, {} bytes", report.files, report.bytes));
            i32::from(!report.bad.is_empty())
        }
        Ok(Outcome::Sums(all)) => {
            all.iter().for_each(|s| say(&format!("{} *{}", s.sha256, s.name)));
            0
        }
        Err(trouble) => {
            say(&match trouble {
                Trouble::NeedsPassword => "It has a password. Use --password-in.".to_owned(),
                t => t.text(),
            });
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_what_it_is_told() {
        let folder = crate::scratch::Scratch::new("archive words");
        std::fs::create_dir_all(&folder).unwrap();
        let at = |n: &str| folder.join(n).to_string_lossy().into_owned();
        std::fs::write(at("a.txt"), "hello").unwrap();
        let go = |words: &[&str]| {
            let call = read(words, || Some("pw".into())).unwrap();
            run(call.task, &(Arc::new(Quiet { same: call.same, large: call.large }) as Arc<dyn Talk>))
        };
        assert!(go(&["pack", &at("x.tar.zst"), &at("a.txt")]).is_ok());
        assert!(go(&["pack", &at("x.7z"), &at("a.txt"), "--password-in", "--hide-names", "--level", "1"]).is_ok());
        assert_eq!(go(&["test", &at("x.7z")]), Err(Trouble::NeedsPassword));
        assert!(go(&["test", &at("x.7z"), "--password-in"]).is_ok());
        assert!(go(&["unpack", &at("x.tar.zst"), &at("out")]).is_ok());
        assert_eq!(std::fs::read(at("out\\a.txt")).unwrap(), b"hello");
        assert_eq!(go(&["unpack", &at("x.tar.zst"), &at("out")]), Err(Trouble::Stopped));
        assert!(go(&["unpack", &at("x.tar.zst"), &at("out"), "--replace"]).is_ok());
    }

    #[test]
    fn words_are_checked() {
        assert_eq!((kind_of("a.TAR.GZ"), kind_of("a.gz"), kind_of("a.7z"), kind_of("a.txt")), (Some(Kind::Gz), Some(Kind::Gz), Some(Kind::SevenZip), None));
        for wrong in [&["list"][..], &["pack", "a.7z"], &["pack", "a.xyz", "b"], &["test", "a.7z", "--level"], &["test", "a.7z", "--what"], &[]] {
            assert!(read(wrong, || None).is_err(), "{wrong:?}");
        }
    }
}
