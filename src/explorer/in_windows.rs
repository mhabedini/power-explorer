//! The preview pane of Windows' own File Explorer: which files the library beside this program shows there. Only when the user
//! turns it on, and only for that user. What had the place before is noted, and comes back when it is turned off.

use crate::viewer::kind;
use crate::win::{self, wide};
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR, ASSOCSTR_PROGID, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{PCWSTR, PWSTR};

pub const LIBRARY: &str = "ToolboxPreview.dll";
/// The class of the library, as in `preview/src/lib.rs`.
const CLASS: &str = "{6F1D3C52-7A0E-4B69-9D3B-2F0C5A8E4417}";
/// Whoever shows a preview is entered under this.
const PREVIEWS: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";
/// The process of Windows, with few rights, that such libraries run in.
const HOST: &str = "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}";
const LIST: &str = r"Microsoft\Windows\CurrentVersion\PreviewHandlers";
const NAME: &str = "Power Explorer";
/// Each key that was written, with what it said before.
const BEFORE: &str = r"Windows Toolbox Preview\Before";
const OWN: &str = "Windows Toolbox Preview";

/// The pane shows the small picture of these large, without a preview of anybody.
const SEEN: [&str; 18] = ["jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "bmp", "dib", "tif", "tiff", "ico", "webp", "heic", "heif", "hif", "avif", "jxl"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reach {
    Nothing,
    /// The files that Windows shows nothing for.
    Gaps,
    All,
}

/// What it shows there now, wherever this program lies.
pub fn reach() -> Reach {
    reach_in("")
}

pub fn turn(to: Reach) -> Result<(), String> {
    // From the start each time, so that what is noted is never something of our own.
    take_out("");
    let done = match to {
        Reach::Nothing => {
            crate::pages::viewer::pane::forget();
            Ok(())
        }
        _ => library().ok_or_else(|| "The part for File Explorer is missing. Install the program again.".to_owned()).and_then(|library| {
            // Windows may remember its answers until it is told.
            tell();
            put_in("", &library, to, &Windows)
        }),
    };
    if done.is_err() {
        take_out("");
    }
    tell();
    done
}

fn tell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// When the program is removed. The library is gone by then, so only what was entered tells whether there is something to take back.
pub fn forget() {
    if is_entered("") {
        let _ = turn(Reach::Nothing);
    }
}

fn is_entered(corner: &str) -> bool {
    win::has_own_key(&format!("{corner}{OWN}"))
}

fn library() -> Option<PathBuf> {
    let file = std::env::current_exe().ok()?.with_file_name(LIBRARY);
    file.is_file().then_some(file)
}

/// All endings that the Viewer shows. Films and music are left to Windows, which plays them there itself.
fn endings() -> Vec<&'static str> {
    use kind::*;
    let lists: [&[&'static str]; 14] = [&PICTURES, &RAWS, &PAPERS, TEXTS, &LETTERS, &BOOKS, &SLIDES, &BASES, &MODELS, &NOVELS, &COMICS, &SITES, &ARCHIVED, &MAILS];
    let mut all: Vec<&str> = lists.into_iter().flatten().chain(&FONTS).copied().filter(|e| is_for_viewer(&format!("a.{e}"))).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What Windows knows of a kind of file.
trait Knows {
    /// The class that shows its preview now.
    fn shows(&self, ending: &str) -> Option<String>;
    /// The name under which the program that opens it is entered.
    fn program(&self, ending: &str) -> Option<String>;
}

struct Windows;

impl Knows for Windows {
    fn shows(&self, ending: &str) -> Option<String> {
        ask(ASSOCSTR_SHELLEXTENSION, ending, Some(PREVIEWS))
    }

    fn program(&self, ending: &str) -> Option<String> {
        ask(ASSOCSTR_PROGID, ending, None)
    }
}

fn ask(what: ASSOCSTR, ending: &str, more: Option<&str>) -> Option<String> {
    let (of, more) = (wide(&format!(".{ending}")), more.map(wide));
    let (mut text, mut long) = ([0u16; 512], 512);
    let more = more.as_ref().map_or(PCWSTR::null(), |m| PCWSTR(m.as_ptr()));
    unsafe { AssocQueryStringW(ASSOCF_INIT_DEFAULTTOSTAR, what, PCWSTR(of.as_ptr()), more, Some(PWSTR(text.as_mut_ptr())), &mut long) }.ok().ok()?;
    Some(win::from_wide(&text)).filter(|t| !t.is_empty())
}

fn reach_in(corner: &str) -> Reach {
    let is_there = win::own_string(&format!(r"{corner}Classes\CLSID\{CLASS}\InprocServer32"), "").is_some_and(|l| Path::new(&l).is_file());
    match win::own_string(&format!("{corner}{OWN}"), "Reach") {
        Some(all) if is_there && all == "All" => Reach::All,
        Some(_) if is_there => Reach::Gaps,
        _ => Reach::Nothing,
    }
}

fn put_in(corner: &str, library: &Path, to: Reach, windows: &impl Knows) -> Result<(), String> {
    let set = |key: &str, name: &str, value: &str| win::set_own_string(&format!("{corner}{key}"), name, Some(value)).then_some(()).ok_or_else(|| "Windows did not allow the change.".to_owned());
    let class = format!(r"Classes\CLSID\{CLASS}");
    set(OWN, "Reach", if to == Reach::All { "All" } else { "Gaps" })?;
    set(&class, "", NAME)?;
    set(&class, "AppID", HOST)?;
    set(&format!(r"{class}\InprocServer32"), "", &library.to_string_lossy())?;
    set(&format!(r"{class}\InprocServer32"), "ThreadingModel", "Apartment")?;
    set(LIST, CLASS, NAME)?;
    let is_ours = |now: Option<String>| now.is_some_and(|n| n.eq_ignore_ascii_case(CLASS));
    for ending in endings() {
        if to == Reach::Gaps && (SEEN.contains(&ending) || windows.shows(ending).is_some()) {
            continue;
        }
        let write = |of: &str| {
            let key = format!(r"Classes\{of}\shellex\{PREVIEWS}");
            // First the note, so that nothing is ever lost.
            set(BEFORE, &key, &win::own_string(&format!("{corner}{key}"), "").unwrap_or_default())?;
            set(&key, "", CLASS)
        };
        write(&format!(".{ending}"))?;
        // The program that opens it goes before that, and what Windows itself has may, too.
        if !is_ours(windows.shows(ending)) {
            if let Some(program) = windows.program(ending).filter(|p| is_plain(p)) {
                write(&program)?;
            }
            if !is_ours(windows.shows(ending)) {
                write(&format!(r"SystemFileAssociations\.{ending}"))?;
            }
        }
    }
    Ok(())
}

/// An entry that programs make for themselves. Those of the Store are made by Windows, and are not touched.
fn is_plain(program: &str) -> bool {
    !program.contains('\\') && !program.starts_with("AppX") && !program.eq_ignore_ascii_case("Unknown")
}

fn take_out(corner: &str) {
    let note = format!("{corner}{BEFORE}");
    for key in win::own_names(&note) {
        // Only what was written here, whatever stands in the note.
        if !key.starts_with(r"Classes\") || !key.ends_with(PREVIEWS) {
            continue;
        }
        let whole = format!("{corner}{key}");
        // What someone else has written meanwhile stays.
        if win::own_string(&whole, "").as_deref() == Some(CLASS) {
            let old = win::own_string(&note, &key).filter(|o| !o.is_empty());
            win::set_own_string(&whole, "", old.as_deref());
        }
        // Then the empty keys, from the inside. One with something in it stays.
        let mut path = whole.as_str();
        for _ in 0..3 {
            win::drop_empty_own_key(path);
            path = path.rsplit_once('\\').map_or("", |p| p.0);
        }
    }
    win::set_own_string(&format!("{corner}{LIST}"), CLASS, None);
    win::drop_own_key(&format!(r"{corner}Classes\CLSID\{CLASS}"));
    win::drop_own_key(&format!("{corner}{OWN}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::ending;

    /// As a computer where Windows shows PDFs, and a program that opens tables shows them, too.
    struct Known(String);

    impl Known {
        fn read(&self, of: &str) -> Option<String> {
            win::own_string(&format!(r"{}Classes\{of}\shellex\{PREVIEWS}", self.0), "")
        }
    }

    impl Knows for Known {
        fn shows(&self, ending: &str) -> Option<String> {
            let program = self.program(ending).and_then(|p| self.read(&p));
            program.or_else(|| self.read(&format!(".{ending}"))).or_else(|| (ending == "pdf").then(|| "{pdf}".into()))
        }

        fn program(&self, ending: &str) -> Option<String> {
            match ending {
                "xlsx" => Some("Table.12".into()),
                "txt" => Some("AppXabc".into()),
                _ => None,
            }
        }
    }

    /// In a corner of the registry of its own.
    #[test]
    fn the_preview_of_windows_is_taken_and_given_back() {
        let corner = format!(r"Power Explorer test preview {}\", std::process::id());
        let known = Known(corner.clone());
        let library = std::env::current_exe().unwrap();
        let key = |of: &str| format!(r"{corner}Classes\{of}\shellex\{PREVIEWS}");
        win::set_own_string(&key("Table.12"), "", Some("{tables}"));
        win::set_own_string(&key(".svg"), "", Some("{drawings}"));
        win::set_own_string(&format!(r"{corner}Classes\.md"), "", Some("mine"));

        put_in(&corner, &library, Reach::Gaps, &known).unwrap();
        assert_eq!(reach_in(&corner), Reach::Gaps);
        for ours in [".docx", ".md", ".stl", ".rs", ".epub"] {
            assert_eq!(known.read(ours).as_deref(), Some(CLASS), "{ours}");
        }
        for other in [".pdf", ".xlsx", ".jpg", ".mp4", ".mp3", ".m3u", ".zip"] {
            assert_eq!(known.read(other), None, "{other}");
        }
        assert_eq!(known.read(".svg").as_deref(), Some("{drawings}"));
        let class = format!(r"{corner}Classes\CLSID\{CLASS}");
        assert_eq!(win::own_string(&class, "AppID").as_deref(), Some(HOST));
        assert_eq!(win::own_string(&format!(r"{class}\InprocServer32"), "").as_deref(), library.to_str());
        assert!(win::own_string(&format!("{corner}{LIST}"), CLASS).is_some());
        take_out(&corner);
        assert_eq!((reach_in(&corner), known.read(".docx"), is_entered(&corner)), (Reach::Nothing, None, false));

        // The program is removed, and its library with it: nothing is shown any more, but there is still something to take back.
        put_in(&corner, &library.with_file_name("gone.dll"), Reach::Gaps, &known).unwrap();
        assert_eq!((reach_in(&corner), is_entered(&corner)), (Reach::Nothing, true));
        take_out(&corner);
        assert_eq!((known.read(".docx"), is_entered(&corner)), (None, false));

        put_in(&corner, &library, Reach::All, &known).unwrap();
        assert_eq!(reach_in(&corner), Reach::All);
        for ending in ["pdf", "xlsx", "svg", "jpg"] {
            assert_eq!(known.shows(ending).as_deref(), Some(CLASS), "{ending}");
        }
        assert_eq!(known.read("AppXabc"), None, "an entry of the Store is not touched");
        // Another program takes one meanwhile.
        win::set_own_string(&key(".jpg"), "", Some("{newer}"));
        take_out(&corner);
        assert_eq!(known.read("Table.12").as_deref(), Some("{tables}"));
        assert_eq!(known.read(".svg").as_deref(), Some("{drawings}"));
        assert_eq!(known.read(".jpg").as_deref(), Some("{newer}"));
        assert_eq!(win::own_string(&format!(r"{corner}Classes\.md"), "").as_deref(), Some("mine"));
        for gone in [r"Classes\.pdf", r"Classes\.md\shellex", r"Classes\.docx", OWN] {
            assert!(!win::has_own_key(&format!("{corner}{gone}")), "{gone}");
        }
        assert!(!win::has_own_key(&class));
        assert_eq!(win::own_string(&format!("{corner}{LIST}"), CLASS), None);
        // Once more does no harm.
        take_out(&corner);
        win::drop_own_key(corner.trim_end_matches('\\'));
    }

    #[test]
    fn films_and_music_are_left_to_windows() {
        let all = endings();
        assert!(all.len() > 150 && ["pdf", "docx", "glb", "sqlite", "txt"].iter().all(|e| all.contains(e)));
        assert!(!all.iter().any(|e| crate::media::library::is_media(&format!("a.{e}")) || ending(&format!("a.{e}")) != *e));
    }
}
