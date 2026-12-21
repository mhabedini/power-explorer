//! What the user chose for the explorer.

use super::columns::Table;
use super::list::{By, Group};
use super::lock;
use super::place::Place;
use crate::{places, win};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum How {
    Details,
    List,
    /// Pictures, so many points wide.
    Icons(u16),
}

/// How a folder is shown.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub how: How,
    pub by: By,
    pub down: bool,
    pub group: Group,
}

impl Default for View {
    fn default() -> Self {
        Self { how: How::Details, by: By::Name, down: false, group: Group::None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Shows hidden files.
    pub hidden: bool,
    /// Shows the ends of names, such as ".txt".
    pub endings: bool,
    /// Films, music, archives and torrents open in tabs of this program.
    pub ours: bool,
    /// The folders of the last time open again.
    pub again: bool,
    pub tabs: Vec<Place>,
    pub preview: bool,
    pub side: bool,
    /// The columns with details, and how wide they are. Empty until one is changed.
    pub table: Vec<(By, f32)>,
    /// Of single folders, by their path.
    pub views: BTreeMap<String, View>,
    /// Of all others.
    pub view: View,
}

impl Default for Settings {
    fn default() -> Self {
        // As the user had it in Explorer.
        let had = |name| win::own_number(r"Microsoft\Windows\CurrentVersion\Explorer\Advanced", name);
        Self {
            hidden: had("Hidden") == Some(1),
            endings: had("HideFileExt") == Some(0),
            ours: true,
            again: false,
            tabs: Vec::new(),
            preview: false,
            side: true,
            table: Vec::new(),
            views: BTreeMap::new(),
            view: View::default(),
        }
    }
}

const MOST_VIEWS: usize = 500;

fn file() -> std::path::PathBuf {
    crate::scratch::home("archives").unwrap_or_else(places::data).join("explorer.json")
}

fn shelf() -> &'static Mutex<Settings> {
    static SHELF: OnceLock<Mutex<Settings>> = OnceLock::new();
    SHELF.get_or_init(|| {
        let read: Settings = std::fs::read(file()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Mutex::new(read)
    })
}

pub fn get() -> Settings {
    lock(shelf()).clone()
}

/// What each picture of the window asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub hidden: bool,
    pub endings: bool,
    pub ours: bool,
    pub preview: bool,
    pub side: bool,
    /// None until the user has changed something of them.
    pub table: Option<Table>,
    pub view: View,
}

pub fn face() -> Face {
    let s = lock(shelf());
    Face { hidden: s.hidden, endings: s.endings, ours: s.ours, preview: s.preview, side: s.side, table: (!s.table.is_empty()).then(|| Table::of(&s.table)), view: s.view }
}

/// Changes something. When it cannot be saved, it only lasts until the end.
pub fn change(how: impl FnOnce(&mut Settings)) {
    let mut settings = lock(shelf());
    let before = settings.clone();
    how(&mut settings);
    if settings.views.len() > MOST_VIEWS {
        settings.views.pop_first();
    }
    if *settings != before
        && let Ok(text) = serde_json::to_vec(&*settings)
    {
        let _ = places::write_safely(&file(), &text);
    }
}

fn key(place: &Place) -> Option<String> {
    match place {
        Place::Home => None,
        Place::Folder(path) => Some(path.to_lowercase()),
        Place::Shell(path, _) => Some(path.clone()),
    }
}

/// How this folder was shown last, when it was changed for it.
pub fn view_of(place: &Place) -> Option<View> {
    lock(shelf()).views.get(&key(place)?).copied()
}

pub fn keep_view(place: &Place, view: View) {
    if let Some(key) = key(place) {
        change(|s| {
            s.views.insert(key, view);
        });
    }
}
