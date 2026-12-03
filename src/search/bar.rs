//! The search bar: a small program of its own that waits until its keys are pressed. Its window is made once and only shown, so it is there at once, and whatever is
//! typed goes to a thread that asks the service, so that a letter never waits for anything.

mod list;
mod window;

pub use window::{keys_work, open, run};

use crate::{places, service, win};
use serde::{Deserialize, Serialize};

/// The keys that open the bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Keys {
    #[default]
    AltSpace,
    CtrlSpace,
    CtrlShiftSpace,
}

impl Keys {
    pub const ALL: [Keys; 3] = [Keys::AltSpace, Keys::CtrlSpace, Keys::CtrlShiftSpace];

    /// As they are printed on the keys, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Keys::AltSpace => "Alt + Space",
            Keys::CtrlSpace => "Ctrl + Space",
            Keys::CtrlShiftSpace => "Ctrl + Shift + Space",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub keys: Keys,
}

const RUN: &str = r"Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Windows Toolbox Search";

impl Settings {
    fn file() -> std::path::PathBuf {
        places::data().join("search-settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save(self) {
        if let Ok(text) = serde_json::to_string(&self) {
            let _ = places::write_safely(&Self::file(), text.as_bytes());
        }
    }
}

/// Turns the search on or off: its keys, its start with Windows, and the names in the service.
/// Returns whether the service took it.
pub fn turn(on: bool) -> bool {
    Settings { on, ..Settings::load() }.save();
    if !places::is_apart() {
        let exe = std::env::current_exe().unwrap_or_default();
        let command = format!("\"{}\" --search", exe.display());
        win::set_own_string(RUN, RUN_NAME, on.then_some(&command));
    }
    if on { start() } else { window::end() }
    service::set_search(on).is_some_and(|s| s.on == on)
}

pub fn set_keys(keys: Keys) {
    Settings { keys, ..Settings::load() }.save();
    window::reload();
}

/// Starts the bar when it is turned on and does not run, as after an update.
pub fn start() {
    if Settings::load().on && !window::runs() {
        let _ = super::things::own(&["--search"]);
    }
}

/// Takes out what Windows was told, for when the program is removed.
pub fn forget_in_windows() {
    win::set_own_string(RUN, RUN_NAME, None);
}
