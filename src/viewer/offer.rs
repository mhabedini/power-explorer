//! The Viewer as a choice for its files in Windows: in "Open with", and in the settings of Windows. Only when the user turns it
//! on, and only for that user. What opens a file stays their choice.

use super::kind::{self, is_for_viewer};
use crate::win;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

pub const PROGRAM: &str = "Power Viewer";
const ABOUT: &str = "Power Explorer Viewer";
const LIST: &str = "RegisteredApplications";

/// Windows starts these, or gives them to a program that does. As files of the Viewer they would only be looked at.
const RUN: [&str; 11] = ["bat", "cmd", "reg", "vbs", "js", "ps1", "inf", "url", "ahk", "py", "pyw"];

/// The kinds, as Windows names them in its lists of files.
const KINDS: [(&str, &str, &[&[&str]]); 9] = [
    ("Picture", "Picture", &[&kind::PICTURES, &kind::RAWS]),
    ("Document", "Document", &[&kind::PAPERS, &kind::LETTERS, &kind::BOOKS, &kind::SLIDES]),
    ("Book", "Book", &[&kind::NOVELS, &kind::COMICS]),
    ("Web", "Web page", &[&kind::SITES, &kind::ARCHIVED]),
    ("Mail", "Mail", &[&kind::MAILS]),
    ("Font", "Font", &[&kind::FONTS]),
    ("Model", "3D model", &[&kind::MODELS]),
    ("Base", "Database", &[&kind::BASES]),
    // The last, as pages of the web are texts too.
    ("Text", "Text", &[kind::TEXTS]),
];

/// Each ending once, with the entry it belongs to. Those of films and music belong to the players.
fn endings() -> Vec<(&'static str, String)> {
    let mut all: Vec<(&str, String)> = Vec::new();
    for (word, _, lists) in KINDS {
        for e in lists.iter().copied().flatten().copied() {
            if is_for_viewer(&format!("a.{e}")) && !RUN.contains(&e) && !all.iter().any(|a| a.0 == e) {
                all.push((e, id(word)));
            }
        }
    }
    all
}

fn id(word: &str) -> String {
    format!("PowerExplorer.Viewer.{word}")
}

pub fn is_on() -> bool {
    win::own_string(LIST, PROGRAM).is_some()
}

pub fn turn(on: bool) -> Result<(), String> {
    let done = if on {
        std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| put_in("", &exe.to_string_lossy()))
    } else {
        take_out("");
        Ok(())
    };
    if done.is_err() {
        take_out("");
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    done
}

/// When the program is removed.
pub fn forget() {
    if is_on() {
        let _ = turn(false);
    }
}

/// `corner` is a place of its own in the registry, for tests.
fn put_in(corner: &str, exe: &str) -> Result<(), String> {
    let put = |path: &str, name: &str, value: &str| win::set_own_string(&format!("{corner}{path}"), name, Some(value)).then_some(()).ok_or_else(|| "Windows did not allow the change.".to_owned());
    let can = format!(r"{ABOUT}\Capabilities");
    // The number of its icon in the program, see `build.rs`.
    let icon = format!("{exe},-5");
    let about = |key: &str| {
        put(key, "ApplicationName", PROGRAM)?;
        put(key, "ApplicationDescription", "Shows pictures, documents, books and more, and changes nothing.")?;
        put(key, "ApplicationIcon", &icon)
    };
    about(&can)?;
    for (word, name, _) in KINDS {
        let class = format!(r"Classes\{}", id(word));
        about(&format!(r"{class}\Application"))?;
        put(&class, "", name)?;
        put(&format!(r"{class}\DefaultIcon"), "", &icon)?;
        put(&format!(r"{class}\shell\open\command"), "", &format!("\"{exe}\" --view \"%1\""))?;
    }
    for (e, id) in endings() {
        put(&format!(r"{can}\FileAssociations"), &format!(".{e}"), &id)?;
        put(&format!(r"Classes\.{e}\OpenWithProgids"), &id, "")?;
    }
    // The last, as this is what tells that it is on.
    put(LIST, PROGRAM, &format!(r"Software\{corner}{can}"))
}

fn take_out(corner: &str) {
    win::set_own_string(&format!("{corner}{LIST}"), PROGRAM, None);
    win::drop_own_key(&format!("{corner}{ABOUT}"));
    for (word, ..) in KINDS {
        win::drop_own_key(&format!(r"{corner}Classes\{}", id(word)));
    }
    for (e, id) in endings() {
        let key = format!(r"{corner}Classes\.{e}");
        win::set_own_string(&format!(r"{key}\OpenWithProgids"), &id, None);
        // Only when nothing else is in them.
        win::drop_empty_own_key(&format!(r"{key}\OpenWithProgids"));
        win::drop_empty_own_key(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a corner of the registry of its own.
    #[test]
    fn the_viewer_is_offered_and_taken_back() {
        let corner = format!(r"Power Explorer test offer {}\", std::process::id());
        let read = |path: &str, name: &str| win::own_string(&format!("{corner}{path}"), name);
        win::set_own_string(&format!(r"{corner}Classes\.png\OpenWithProgids"), "Other.Program", Some(""));
        win::set_own_string(&format!(r"{corner}Classes\.md"), "", Some("mine"));
        put_in(&corner, r"C:\x\WindowsToolbox.exe").unwrap();
        for (e, word) in [("png", "Picture"), ("cr2", "Picture"), ("pdf", "Document"), ("docx", "Document"), ("epub", "Book"), ("cbz", "Book"), ("html", "Web"), ("eml", "Mail"), ("ttf", "Font"), ("stl", "Model"), ("sqlite", "Base"), ("md", "Text")] {
            assert!(read(&format!(r"Classes\.{e}\OpenWithProgids"), &id(word)).is_some(), "{e}");
        }
        assert_eq!(read(r"Classes\PowerExplorer.Viewer.Picture\shell\open\command", "").as_deref(), Some(r#""C:\x\WindowsToolbox.exe" --view "%1""#));
        assert_eq!(read(r"Classes\.png", ""), None, "the choice of the user is not touched");
        let can = read(LIST, PROGRAM).unwrap();
        let can = format!(r"{}\FileAssociations", can.strip_prefix(r"Software\").unwrap());
        assert_eq!(win::own_string(&can, ".pdf"), Some(id("Document")));

        take_out(&corner);
        assert!(read(LIST, PROGRAM).is_none() && read(r"Classes\PowerExplorer.Viewer.Picture", "").is_none());
        assert!(!win::has_own_key(&format!(r"{corner}Classes\.pdf")), "nothing is left behind");
        // What others have there stays.
        assert!(read(r"Classes\.png\OpenWithProgids", "Other.Program").is_some());
        assert_eq!(read(r"Classes\.md", "").as_deref(), Some("mine"));
        win::drop_own_key(corner.trim_end_matches('\\'));
    }

    #[test]
    fn it_is_not_offered_for_what_windows_starts_or_the_players_play() {
        let all = endings();
        assert!(all.len() > 200);
        assert!(!all.iter().any(|(e, _)| RUN.contains(e) || crate::media::library::is_media(&format!("a.{e}"))));
    }
}
