//! What the Viewer shows, without its window: what a file is, and how it is read. Files come from strangers, so
//! that is done in a process of its own, see `worker`.

pub mod arrange;
pub mod base;
pub mod colour;
pub mod comic;
pub mod fold;
pub mod kept;
pub mod font;
pub mod kind;
pub mod mail;
pub mod model;
pub mod novel;
pub mod offer;
pub mod office;
pub mod page;
pub mod paper;
pub mod pdf;
pub mod picture;
pub mod reader;
pub mod reading;
pub mod shot;
pub mod site;
pub mod table;
pub mod text;
pub mod web;
pub mod worker;
pub mod writing;

pub use kind::{ending, is_base, is_font, is_for_viewer, is_mail, is_model, is_novel, is_office, is_paper, is_picture, is_shown, is_text, is_written};

use serde::{Deserialize, Serialize};

/// Why something cannot be shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Trouble {
    Missing,
    Denied,
    /// Nothing that the Viewer knows.
    Unknown,
    Damaged,
    Empty,
    /// Windows has no codec for it.
    NoCodec(kind::Kind),
    TooLarge,
    TooLong,
    /// It wants a password, or another one.
    Locked,
    /// It is locked in a way that is not known here.
    Lock,
    /// Whoever sold it has locked it.
    Protected,
    /// All that would be seen is in other files, which are not there.
    Parts,
    /// It is packed in a way that is not known here.
    Packed,
    /// It brought down the process that read it.
    Crashed,
}

pub type Result<T> = std::result::Result<T, Trouble>;

impl Trouble {
    pub fn text(&self) -> &'static str {
        match self {
            Self::Missing => "The file is not there any more.",
            Self::Denied => "Windows does not let this file be read.",
            Self::Unknown => "The Viewer does not know this kind of file.",
            Self::Damaged => "The file is damaged, or not what its name says.",
            Self::Empty => "The file is empty.",
            Self::NoCodec(kind::Kind::Heif) => "Windows lacks the add-on for pictures of phones. It is in the Microsoft Store as HEIF Image Extensions.",
            Self::NoCodec(kind::Kind::Raw) => "Windows lacks the add-on for this camera. It is in the Microsoft Store as Raw Image Extension.",
            Self::NoCodec(_) => "Windows lacks the add-on for this kind of picture.",
            Self::TooLarge => "It is too large to be shown.",
            Self::Locked => "The file is locked with a password.",
            Self::Lock => "The file is locked in a way that the Viewer does not know.",
            Self::Protected => "This book has copy protection. Only the program of its shop can open it.",
            Self::Parts => "Other files that belong to this one are not there.",
            Self::Packed => "It is packed in a way that the Viewer does not know.",
            Self::TooLong => "It took too long to read.",
            Self::Crashed => "The file could not be read. Nothing else was harmed.",
        }
    }

    pub fn of(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidFilename => Self::Missing,
            std::io::ErrorKind::PermissionDenied => Self::Denied,
            // Another program has it for itself alone.
            _ if matches!(e.raw_os_error(), Some(32 | 33)) => Self::Denied,
            _ => Self::Missing,
        }
    }
}
