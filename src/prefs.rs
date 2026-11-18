//! Language and theme, kept in a small file in the user's program data.

use crate::{places, win};
use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Language {
    English,
    Farsi,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Theme {
    /// As Windows has it.
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Prefs {
    pub language: Language,
    pub theme: Theme,
}

impl Default for Prefs {
    fn default() -> Self {
        const FARSI: u16 = 0x29;
        let primary = unsafe { GetUserDefaultUILanguage() } & 0x3FF;
        let language = if primary == FARSI { Language::Farsi } else { Language::English };
        Self { language, theme: Theme::System }
    }
}

impl Theme {
    pub fn is_dark(self) -> bool {
        match self {
            Theme::System => win::prefers_dark(),
            Theme::Light => false,
            Theme::Dark => true,
        }
    }
}

impl Prefs {
    pub fn load() -> Self {
        std::fs::read_to_string(places::settings()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// When it cannot be written, the choice only has to be made again next time.
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(places::data());
        if let Ok(text) = serde_json::to_string(self) {
            let _ = std::fs::write(places::settings(), text);
        }
    }
}
