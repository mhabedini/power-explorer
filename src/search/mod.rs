//! Instant search: any file or app by its name, while it is typed.
//!
//! The service keeps the names of all drives and answers ([`keeper`]). The bar ([`bar`]) is a small
//! program of its own that waits for its keys, asks, and shows.

pub mod bar;
mod folder;
mod journal;
pub mod keeper;
mod names;
pub mod sums;
pub mod text;
pub mod things;

use serde::{Deserialize, Serialize};

/// A file or folder that was found.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    /// With the drive.
    pub folder: String,
    pub is_folder: bool,
    /// Lower is better.
    pub score: u32,
}

impl File {
    pub fn path(&self) -> String {
        if self.folder.ends_with('\\') { format!("{}{}", self.folder, self.name) } else { format!("{}\\{}", self.folder, self.name) }
    }
}

/// How the reading of a drive is going.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DriveState {
    pub letter: char,
    pub names: u64,
    pub reading: bool,
    /// The number that Windows gives for what went wrong.
    pub problem: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct State {
    pub on: bool,
    pub drives: Vec<DriveState>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub files: Vec<File>,
    /// Some could not be looked at in time. Asking again helps.
    pub more: bool,
    pub state: State,
}
