//! The folders of the tests, among the temporary files: `toolbox <name> <process>`. None is left behind.

#[cfg(test)]
pub use made::{Scratch, home};

/// In a test, a place apart from what the user has. The program itself has none.
#[cfg(not(test))]
pub fn home(_: &str) -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
mod made {
    use std::path::{Path, PathBuf};
    use std::sync::Once;
    use std::time::Duration;

    /// Every name there is, besides `links …`. What is not here is never deleted by `sweep`.
    const NAMES: &[&str] = &[
        // As long as the process.
        "archives",
        "downloads", "gathering", "island", "songs", "test links", "test torrents",
        // Of one test each.
        "archive changes", "archive downloads", "archive first part", "archive formats", "archive hostile", "archive links", "archive makes", "archive menu", "archive crowd", "archive words", "archive arrivals", "archive parts",
        "archive parts made",
        "archive passwords", "archive queue", "archive rar", "archive repair", "archive safety", "archive same", "archive settings", "archive worker",
        "explorer clip", "explorer columns", "explorer wide", "explorer panes", "explorer mails", "viewer sites", "viewer mails", "viewer fonts", "viewer models", "viewer models seen", "viewer pane", "viewer base all", "viewer base many", "viewer base open", "viewer base broken", "viewer shapes", "explorer deeds", "explorer hand", "explorer look", "explorer right", "explorer small", "explorer typed", "explorer find", "explorer list", "explorer menu", "explorer pictures", "explorer place", "explorer tab", "explorer work",
        "files", "goes on", "keeper", "large film", "list goes on", "list hours", "list mend", "list player", "list queue", "list stuck", "list torrent", "list undo", "list waits",
        "look", "m3u", "memory", "names", "names place", "one film", "others", "payload", "pieces", "place", "places", "print", "pull", "real setup", "recycle",
        "scratch", "search", "setup", "small film", "steps", "stills", "stuck", "subs", "sums", "tone", "torrent", "update", "update way", "viewer falls", "viewer hand", "viewer kept", "viewer reading", "viewer novels", "viewer comics", "explorer novels", "viewer kinds", "viewer list", "viewer pages", "explorer reads", "explorer writes", "explorer plays", "explorer keeps", "explorer films", "explorer inside", "viewer leaves", "viewer names", "viewer reads", "viewer writes", "viewer locks", "viewer ways on", "viewer many", "viewer paper", "viewer print", "viewer lies", "viewer moves", "viewer rights", "viewer runs", "viewer tables", "viewer texts", "viewer walks", "viewer worker", "viewer office", "viewer books", "explorer office", "waits", "wall", "wallpaper", "windows", "windows home",
    ];
    /// Written with lines between the words by older versions.
    const OLDER: &[&str] = &["pull", "print"];

    /// A folder of one test, empty at first. It goes with the test, also when that fails.
    pub struct Scratch(PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let folder = path(name);
            std::fs::create_dir(&folder).unwrap_or_else(|e| panic!("each test has a name of its own, {name}: {e}"));
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            remove(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    /// The same folder each time, for what lives as long as the process. The next tests take it away.
    pub fn home(name: &str) -> Option<PathBuf> {
        Some(path(name))
    }

    fn path(name: &str) -> PathBuf {
        static SWEPT: Once = Once::new();
        // Before this process has made any, so one with its number is from an earlier process.
        SWEPT.call_once(|| sweep(&std::env::temp_dir(), |id| id == std::process::id() || !runs(id)));
        let full = format!("toolbox {name} {}", std::process::id());
        assert!(owner(&full).is_some(), "{name} is not in the list of names");
        std::env::temp_dir().join(full)
    }

    /// The process that made a folder of this name, when it is one of the tests'.
    fn owner(folder: &str) -> Option<u32> {
        let (rest, names) = folder.strip_prefix("toolbox ").map(|r| (r, NAMES)).or_else(|| Some((folder.strip_prefix("toolbox-")?, OLDER)))?;
        let (name, id) = rest.rsplit_once(if names == NAMES { ' ' } else { '-' })?;
        let of_links = || name.strip_prefix("links ").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b == b' '));
        let ours = names.contains(&name) || names == NAMES && of_links();
        // Written as a number is, with nothing before it.
        id.parse().ok().filter(|n: &u32| ours && n.to_string() == id)
    }

    fn sweep(among: &Path, gone: impl Fn(u32) -> bool) {
        for entry in std::fs::read_dir(among).into_iter().flatten().flatten() {
            // A link to a folder is none.
            let folder = entry.file_type().is_ok_and(|t| t.is_dir());
            if folder && entry.file_name().to_str().and_then(owner).is_some_and(&gone) {
                remove(&entry.path());
            }
        }
    }

    /// Whether there is such a process. When Windows does not tell, there is.
    fn runs(id: u32) -> bool {
        use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        unsafe {
            match OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
                Ok(process) => {
                    let ended = WaitForSingleObject(process, 0) == WAIT_OBJECT_0;
                    let _ = CloseHandle(process);
                    !ended
                }
                Err(e) => e.code() != ERROR_INVALID_PARAMETER.to_hresult(),
            }
        }
    }

    /// Something may still be written for a moment, or a test has taken the rights to a folder away.
    fn remove(folder: &Path) {
        for _ in 0..20 {
            match std::fs::remove_dir_all(folder) {
                Ok(()) => return,
                Err(_) if !folder.exists() => return,
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    let _ = std::process::Command::new("icacls").arg(folder).args(["/reset", "/T", "/C", "/Q"]).output();
                }
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("{} is still there", folder.display());
    }

    #[test]
    fn only_folders_of_tests_are_known() {
        for name in ["toolbox links plays 12", "toolbox links list goes on 12", "toolbox test links 12", "toolbox goes on 12", "toolbox-pull-12", "toolbox-print-12"] {
            assert_eq!(owner(name), Some(12), "{name}");
        }
        let others = [
            "toolbox", "toolbox 12", "toolbox links 12", "toolbox links", "toolbox island", "toolbox island 12.old", "toolbox island +12", "toolbox island 012", "toolbox island  12",
            "toolbox mine 12", "toolbox links ../x 12", "my toolbox island 12", "Windows Toolbox", "toolbox-island-12", "toolbox-pull 12", "toolbox pull-12", "toolbox-tone-12.wav",
        ];
        for name in others {
            assert_eq!(owner(name), None, "{name}");
        }
    }

    #[test]
    fn what_ended_processes_left_goes() {
        let base = Scratch::new("scratch");
        let mut child = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        child.wait().unwrap();
        // Its number is not given to another while `child` is here.
        let (ended, here) = (child.id(), std::process::id());
        assert!(!runs(ended) && runs(here) && runs(4), "the last is Windows itself");
        let left = [format!("toolbox island {ended}"), format!("toolbox links plays {ended}")];
        let stay = [format!("toolbox island {here}"), format!("toolbox mine {ended}"), "Windows Toolbox".to_owned()];
        for name in left.iter().chain(&stay) {
            std::fs::create_dir_all(base.join(name).join("deep")).unwrap();
            std::fs::write(base.join(name).join("deep").join("a.txt"), "x").unwrap();
        }
        std::fs::write(base.join(format!("toolbox pull {ended}")), "a file, no folder").unwrap();
        sweep(&base, |id| !runs(id));
        assert!(left.iter().all(|n| !base.join(n).exists()));
        assert!(stay.iter().all(|n| base.join(n).join("deep").join("a.txt").exists()) && base.join(format!("toolbox pull {ended}")).exists());
    }

    #[test]
    fn a_failed_test_leaves_nothing() {
        let mut was = PathBuf::new();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let folder = Scratch::new("links failed");
            was = folder.to_path_buf();
            std::fs::create_dir(folder.join("shut")).unwrap();
            std::fs::write(folder.join("shut").join("a.txt"), "x").unwrap();
            // As the test of the search does it.
            let me = format!("{}:(OI)(CI)(RC,WDAC,DE,RA,S)", std::env::var("USERNAME").unwrap());
            assert!(std::process::Command::new("icacls").arg(folder.join("shut")).args(["/inheritance:r", "/grant:r", &me]).output().unwrap().status.success());
            assert!(std::fs::read_dir(folder.join("shut")).is_err());
            std::panic::resume_unwind(Box::new("failed"));
        }));
        assert!(failed.is_err() && was.is_absolute() && !was.exists());
    }
}
