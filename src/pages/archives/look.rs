//! What a file in an archive is, by its name.

use crate::downloads::Kind;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Picture,
    Text,
    Else(Kind),
}

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

impl Look {
    pub fn of(name: &str) -> Self {
        match ending(name).as_str() {
            _ if crate::viewer::is_picture(name) => Self::Picture,
            // In an archive this is code more often than a film.
            "ts" => Self::Text,
            _ if crate::viewer::is_text(name) => Self::Text,
            _ => Self::Else(Kind::of(name)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Picture => "Picture",
            Self::Text => "Text",
            Self::Else(Kind::Video) => "Video",
            Self::Else(Kind::Music) => "Music",
            Self::Else(Kind::Documents) => "Document",
            Self::Else(Kind::Programs) => "Program",
            Self::Else(Kind::Archives) => "Archive",
            Self::Else(Kind::Other) => "File",
        }
    }

    pub fn glyph(self) -> char {
        match self {
            Self::Picture => '\u{E8B9}',
            Self::Text => '\u{E8A5}',
            Self::Else(kind) => kind.glyph(),
        }
    }
}

/// Windows would run it, and not only show it.
pub fn is_program(name: &str) -> bool {
    [
        "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "cpl", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "reg", "lnk", "url", "jar", "msc", "inf", "chm", "application", "gadget", "msp",
        "appinstaller", "settingcontent-ms",
    ]
    .contains(&ending(name).as_str())
}

/// It does not work alone.
pub fn needs_others(name: &str) -> bool {
    ["exe", "msi", "bat", "cmd", "html", "htm"].contains(&ending(name).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_apart() {
        assert_eq!((Look::of("a.JPG"), Look::of("read me.txt"), Look::of("x.mkv")), (Look::Picture, Look::Text, Look::Else(Kind::Video)));
        assert_eq!(Look::of("no ending").name(), "File");
        assert!(is_program("holiday.jpg.EXE") && is_program("x.lnk") && !is_program("a.pdf") && !is_program("exe"));
        assert!(needs_others("setup.EXE") && !needs_others("a.pdf"));
    }
}
