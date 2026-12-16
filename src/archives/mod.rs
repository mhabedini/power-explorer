//! Archives: opening, unpacking, making, changing, testing and mending them.
//!
//! An archive comes from strangers, so everything that reads one runs in a process of its own, see
//! [`worker`]. The window only sees lists, progress and questions, see [`queue`].

pub mod arrivals;
pub mod beside;
pub mod cli;
pub mod menu;
pub mod seven;
pub mod names;
pub mod open;
pub mod make;
pub mod queue;
pub mod rar;
pub mod settings;
pub mod shell;
pub mod sums;
pub mod stream;
pub mod unpack;
pub mod worker;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Why something did not work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Trouble {
    /// There is no such file.
    Gone,
    NotAnArchive,
    Damaged,
    /// It ends too early, as when a download broke off.
    CutOff,
    WrongPassword,
    /// It has one, and none was given.
    NeedsPassword,
    /// Packed in a way that is not known here.
    Method(String),
    /// A part of an archive in several parts is not there.
    PartMissing(String),
    NoRoom,
    Stopped,
    /// The library that opens archives is not there.
    NoEngine,
    /// The process that worked on it ended by itself.
    Crashed,
    /// This kind of archive cannot do that.
    Cannot,
    /// What Windows says.
    Windows(String),
}

impl Trouble {
    pub fn of(e: &std::io::Error) -> Self {
        match e.raw_os_error() {
            Some(2 | 3) => Self::Gone,
            // The drive is full, or the space of this user.
            Some(39 | 112 | 1295) => Self::NoRoom,
            Some(_) => Self::Windows(plain(&e.to_string())),
            None if e.kind() == std::io::ErrorKind::Interrupted => Self::Stopped,
            None => Self::Windows(e.to_string()),
        }
    }

    /// In simple words, for [`crate::i18n::tr`].
    pub fn text(&self) -> String {
        match self {
            Self::Gone => "The file is not there any more.".into(),
            Self::NotAnArchive => "This is not an archive, or it is badly damaged.".into(),
            Self::Damaged => "The archive is damaged.".into(),
            Self::CutOff => "The archive ends too early. It may not have been downloaded completely.".into(),
            Self::WrongPassword => "The password is wrong.".into(),
            Self::NeedsPassword => "The archive has a password.".into(),
            Self::Method(_) => "It is packed in a way that is not known here.".into(),
            Self::PartMissing(name) => format!("A part is missing: {name}"),
            Self::NoRoom => "There is not enough room on the drive.".into(),
            Self::Stopped => "Stopped.".into(),
            Self::NoEngine => "The files of 7-Zip are missing. Install the program again.".into(),
            Self::Crashed => "The archive could not be read. It may be damaged on purpose.".into(),
            Self::Cannot => "This kind of archive cannot do that.".into(),
            Self::Windows(text) => text.clone(),
        }
    }
}

impl From<std::io::Error> for Trouble {
    fn from(e: std::io::Error) -> Self {
        Self::of(&e)
    }
}

/// Without the number that Rust puts behind.
fn plain(text: &str) -> String {
    text.split(" (os error").next().unwrap_or(text).trim().to_owned()
}

pub type Result<T> = std::result::Result<T, Trouble>;

/// What the work asks while it runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Question {
    /// `again`: the last one was wrong.
    Password { archive: String, again: bool },
    /// A file is there already. The sizes and times are of the old and the new one.
    Exists { path: PathBuf, old: (u64, u64), new: (Option<u64>, Option<u64>) },
    /// It unpacks to much more than it is itself. `bytes` is unknown when only the end would tell.
    Grows { packed: u64, bytes: Option<u64>, files: u64 },
    /// The drive has less room than it needs.
    Room { needs: u64, free: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Password(String),
    /// What to do with this file, and whether with all others too.
    Same(Same, bool),
    Yes,
    No,
}

/// What happens to a file that is there already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Same {
    #[default]
    Ask,
    Replace,
    Skip,
    /// The new one gets a number behind its name.
    Both,
}

/// How the work talks to whoever started it.
pub trait Talk: Send + Sync {
    /// Waits while it is paused. `false` when it is to stop.
    fn goes_on(&self) -> bool;
    /// Bytes that are done, of how many.
    fn progress(&self, done: u64, all: u64);
    /// The file that is worked on now.
    fn at(&self, name: &str);
    fn ask(&self, what: Question) -> Answer;
}

/// One file or folder in an archive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its number in the archive.
    pub index: u32,
    /// With `\` between the folders, as the archive has it.
    pub path: String,
    #[serde(default, skip_serializing_if = "not")]
    pub dir: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed: Option<u64>,
    /// When it was changed, as Windows counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc: Option<u32>,
    #[serde(default, skip_serializing_if = "not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub method: String,
    /// Where a link leads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    #[serde(skip)]
    pub(crate) attributes: u32,
    #[serde(skip)]
    pub(crate) block: Option<u64>,
}

fn not(b: &bool) -> bool {
    !b
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Link {
    /// Leads from the folder of the link.
    Soft(String),
    /// Another name of a file in the same archive.
    Hard(String),
}

/// What an archive holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// From the outside to the inside, as "gzip" and "tar".
    pub formats: Vec<String>,
    /// The files it is made of.
    pub parts: Vec<PathBuf>,
    /// The size of all of them.
    pub size: u64,
    pub solid: bool,
    /// The names are hidden, too.
    pub hidden: bool,
    pub comment: String,
    /// Files can be added, deleted and renamed.
    pub changes: bool,
    /// It opened, though something is wrong with it.
    pub trouble: Option<Trouble>,
    /// The password that opened it.
    pub password: Option<String>,
    /// It came from the internet.
    pub from_web: bool,
}

impl Listing {
    pub fn bytes(&self) -> u64 {
        self.entries.iter().filter_map(|e| e.size).sum()
    }

    pub fn files(&self) -> usize {
        self.entries.iter().filter(|e| !e.dir).count()
    }
}

/// The passwords to try, in this order, before the user is asked.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keys {
    pub given: Option<String>,
    #[serde(default)]
    pub saved: Vec<String>,
}

/// Tries one password after the other until `works` says it is right. `works` gets `None` first.
pub(crate) fn unlock<T>(archive: &Path, keys: &Keys, talk: &Arc<dyn Talk>, mut works: impl FnMut(Option<&str>) -> Result<T>) -> Result<(T, Option<String>)> {
    let locked = |t: &Trouble| matches!(t, Trouble::WrongPassword | Trouble::NeedsPassword);
    match works(keys.given.as_deref()) {
        Err(t) if locked(&t) => {}
        done => return done.map(|d| (d, keys.given.clone())),
    }
    for saved in keys.saved.iter().filter(|s| keys.given.as_ref() != Some(s)) {
        if !talk.goes_on() {
            return Err(Trouble::Stopped);
        }
        match works(Some(saved)) {
            Err(t) if locked(&t) => {}
            done => return done.map(|d| (d, Some(saved.clone()))),
        }
    }
    let name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut again = keys.given.is_some();
    loop {
        let Answer::Password(password) = talk.ask(Question::Password { archive: name.clone(), again }) else {
            return Err(if !talk.goes_on() { Trouble::Stopped } else if again { Trouble::WrongPassword } else { Trouble::NeedsPassword });
        };
        match works(Some(&password)) {
            Err(t) if locked(&t) => again = true,
            done => return done.map(|d| (d, Some(password))),
        }
    }
}

#[cfg(test)]
mod tests;
