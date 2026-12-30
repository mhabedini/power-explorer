//! What a tab shows: Home, a folder, or a place of the shell such as the Recycle Bin.

use super::{device, folder_of, last_name};
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
pub const NETWORK: &str = "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Place {
    #[default]
    Home,
    /// Of a drive, or shared by another computer.
    Folder(String),
    /// By the name that Windows finds it with, and how it is called.
    Shell(String, String),
}

/// What was meant by a text that was typed.
#[derive(Debug, PartialEq)]
pub enum Meant {
    Place(Place),
    File(String),
    /// A page or another address, for Windows.
    Other(String),
    Nothing,
}

impl Place {
    pub fn pc() -> Self {
        Self::Shell(PC.into(), "This PC".into())
    }

    pub fn bin() -> Self {
        Self::Shell(BIN.into(), "Recycle Bin".into())
    }

    pub fn network() -> Self {
        Self::Shell(NETWORK.into(), "Network".into())
    }

    /// Of something in a list.
    pub fn of(path: &str, name: &str) -> Self {
        if is_path(path) { Self::Folder(tidy(path)) } else { Self::Shell(path.into(), name.into()) }
    }

    pub fn is_bin(&self) -> bool {
        matches!(self, Self::Shell(p, _) if p.eq_ignore_ascii_case(BIN))
    }

    pub fn folder(&self) -> Option<&str> {
        match self {
            Self::Folder(path) => Some(path),
            _ => None,
        }
    }

    /// Where files can be put.
    pub fn takes_files(&self) -> bool {
        matches!(self, Self::Folder(_))
    }

    /// As shown on a tab, in the language of the program.
    pub fn name(&self) -> String {
        match self {
            Self::Home => tr("Home"),
            Self::Folder(path) => drive_name(path).unwrap_or_else(|| last_name(path).to_owned()),
            Self::Shell(path, name) if [PC, BIN, NETWORK].contains(&path.as_str()) => tr(name),
            Self::Shell(_, name) => name.clone(),
        }
    }

    pub fn above(&self) -> Option<Self> {
        match self {
            Self::Home => None,
            Self::Folder(path) => Some(match folder_of(path) {
                Some(above) => Self::Folder(tidy(&above)),
                None if path.starts_with(r"\\") => Self::network(),
                None => Self::pc(),
            }),
            Self::Shell(path, _) if [PC, BIN, NETWORK].contains(&path.as_str()) => Some(Self::Home),
            // A computer, and what it shares.
            Self::Shell(path, _) if path.starts_with(r"\\") || path.starts_with(NETWORK) => Some(Self::network()),
            Self::Shell(path, _) if device::is_one(path) => Some(Self::pc()),
            // A folder of a phone has a number there, and another name for people.
            Self::Shell(path, _) => Some(path.rsplit_once('\\').filter(|(a, _)| *a != PC && a.contains('\\')).map_or_else(Self::pc, |(above, _)| {
                Self::Shell(above.into(), device::called(above).unwrap_or_else(|| last_name(above).into()))
            })),
        }
    }

    /// The way from the top to this one.
    pub fn way(&self) -> Vec<Self> {
        let mut way = vec![self.clone()];
        while let Some(above) = way.last().and_then(Self::above) {
            if above == Self::Home || way.len() > 200 {
                break;
            }
            way.push(above);
        }
        way.reverse();
        way
    }

    /// What stands in the field for the address.
    pub fn address(&self) -> String {
        match self {
            Self::Home => String::new(),
            Self::Folder(path) => path.clone(),
            Self::Shell(..) => self.name(),
        }
    }
}

/// "C:" for the top of a drive.
fn drive_name(path: &str) -> Option<String> {
    let mut letters = path.chars();
    match (letters.next(), letters.next(), letters.as_str()) {
        (Some(letter), Some(':'), "" | "\\") => Some(format!("{letter}:")),
        _ => None,
    }
}

/// Whether it names a file or folder, and not another thing of the shell.
pub fn is_path(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() > 1 && b[1] == b':' && b[0].is_ascii_alphabetic() || text.starts_with(r"\\") && !text.starts_with(r"\\?\") || text.starts_with(r"\\?\UNC")
}

/// Without a stroke at the end, but with one after a drive.
pub fn tidy(path: &str) -> String {
    // Windows ends a drive in quotes with \", which then reads as a quote.
    let path = path.trim().trim_matches('"').replace('/', "\\");
    let short = path.trim_end_matches('\\');
    if short.len() == 2 && short.ends_with(':') { format!("{}\\", short.to_uppercase()) } else { short.to_owned() }
}

/// Fills in names such as %appdata%.
fn filled(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else { break };
        out.push_str(&rest[..start]);
        match std::env::var(&after[..end]) {
            Ok(value) if end > 0 => out.push_str(&value),
            _ => out.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    out + rest
}

/// Reads an address. A name without a drive is looked for in the folder that is shown.
pub fn read(typed: &str, from: &Place) -> Meant {
    let text = filled(typed.trim().trim_matches('"').trim());
    if text.is_empty() {
        return Meant::Nothing;
    }
    let same = |name: &str| text.eq_ignore_ascii_case(name) || text == tr(name);
    for (place, name) in [(Place::Home, "Home"), (Place::pc(), "This PC"), (Place::bin(), "Recycle Bin"), (Place::network(), "Network")] {
        if same(name) && !matches!(from, Place::Folder(f) if Path::new(f).join(name).exists()) {
            return Meant::Place(place);
        }
    }
    let web = text.contains("://") || text.to_lowercase().starts_with("ms-settings:") || text.to_lowercase().starts_with("shell:") || text.starts_with("::");
    if web {
        return Meant::Other(text);
    }
    let path = tidy(&text);
    let whole = match from {
        // "\Users" is on the same drive.
        Place::Folder(folder) if !is_path(&path) => Path::new(folder).join(&path).to_string_lossy().into_owned(),
        _ => path,
    };
    // Also takes out "..".
    let whole = std::path::absolute(&whole).map_or(whole, |p| p.to_string_lossy().into_owned());
    match std::fs::metadata(&whole) {
        _ if !is_path(&whole) => Meant::Nothing,
        Ok(about) if about.is_dir() => Meant::Place(Place::Folder(tidy(&whole))),
        Ok(_) => Meant::File(whole),
        // The list of what another computer shares is no folder.
        Err(_) if whole.starts_with(r"\\") && whole.trim_start_matches('\\').trim_end_matches('\\').split('\\').count() == 1 => {
            let host = whole.trim_end_matches('\\');
            Meant::Place(Place::Shell(host.into(), host.trim_start_matches('\\').into()))
        }
        Err(_) => Meant::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_way_down_to_a_folder() {
        let place = Place::Folder(r"C:\Users\me".into());
        let way: Vec<String> = place.way().iter().map(Place::name).collect();
        assert_eq!(way, ["This PC", "C:", "Users", "me"]);
        assert_eq!(Place::Folder(r"C:\".into()).above(), Some(Place::pc()));
        assert_eq!(Place::pc().above(), Some(Place::Home));
        assert_eq!(Place::Home.above(), None);
        assert_eq!(Place::Folder(r"\\pc\share".into()).above(), Some(Place::network()));
        assert_eq!(Place::Shell(r"\\pc".into(), "pc".into()).above(), Some(Place::network()));
        let phone = format!(r"{PC}\\\?\usb#a phone#{{1}}");
        device::remember(&phone, "Phone", &Default::default());
        device::remember(&format!(r"{phone}\SID-{{10001,,5}}"), "Storage", &Default::default());
        let photos = Place::Shell(format!(r"{phone}\SID-{{10001,,5}}\{{0E}}"), "DCIM".into());
        assert_eq!(photos.way().iter().map(Place::name).collect::<Vec<_>>(), ["This PC", "Phone", "Storage", "DCIM"]);
    }

    #[test]
    fn an_address_is_understood() {
        let folder = Scratch::new("explorer place");
        std::fs::create_dir(folder.join("inside")).unwrap();
        std::fs::write(folder.join("a.txt"), "a").unwrap();
        let here = Place::Folder(folder.to_string_lossy().into_owned());
        let inside = folder.join("inside").to_string_lossy().into_owned();
        assert_eq!(read("inside", &here), Meant::Place(Place::Folder(inside.clone())));
        assert_eq!(read(&format!("\"{inside}\\\""), &Place::Home), Meant::Place(Place::Folder(inside.clone())));
        assert_eq!(read("a.txt", &here), Meant::File(folder.join("a.txt").to_string_lossy().into_owned()));
        assert_eq!(read(r"inside\..", &here), Meant::Place(here.clone()));
        assert_eq!(read("not there", &here), Meant::Nothing);
        assert_eq!(read("%SystemRoot%", &here), Meant::Place(Place::Folder(tidy(&std::env::var("SystemRoot").unwrap()))));
        assert_eq!(read("this pc", &here), Meant::Place(Place::pc()));
        assert_eq!(read("https://example.com", &here), Meant::Other("https://example.com".into()));
        assert_eq!(read("  ", &here), Meant::Nothing);
    }

    #[test]
    fn what_windows_makes_of_a_drive_in_quotes() {
        assert_eq!(tidy("C:\""), r"C:\");
        assert_eq!(tidy(r"c:\"), r"C:\");
        assert_eq!(tidy(r"C:\a b\"), r"C:\a b");
        assert_eq!(filled("%nothing here% 5%"), "%nothing here% 5%");
    }
}
