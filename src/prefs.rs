//! Language and theme, kept in a small file in the user's program data.

use crate::{places, win};
use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Language {
    English,
    Farsi,
    Spanish,
    French,
    German,
    Turkish,
    Russian,
    Arabic,
    Chinese,
    Italian,
    Portuguese,
    Japanese,
    Korean,
    Hindi,
}

impl Language {
    /// In the order of the list to choose from: by their own names, letters like the English ones first.
    pub const ALL: [Language; 14] = [
        Language::German, Language::English, Language::Spanish, Language::French, Language::Italian, Language::Portuguese, Language::Turkish,
        Language::Russian, Language::Arabic, Language::Farsi, Language::Hindi, Language::Korean, Language::Japanese, Language::Chinese,
    ];

    /// As those who speak it call it. Never translated.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Farsi => "فارسی",
            Language::Spanish => "Español",
            Language::French => "Français",
            Language::German => "Deutsch",
            Language::Turkish => "Türkçe",
            Language::Russian => "Русский",
            Language::Arabic => "العربية",
            Language::Chinese => "简体中文",
            Language::Italian => "Italiano",
            Language::Portuguese => "Português",
            Language::Japanese => "日本語",
            Language::Korean => "한국어",
            Language::Hindi => "हिन्दी",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Farsi => "fa",
            Language::Spanish => "es",
            Language::French => "fr",
            Language::German => "de",
            Language::Turkish => "tr",
            Language::Russian => "ru",
            Language::Arabic => "ar",
            Language::Chinese => "zh",
            Language::Italian => "it",
            Language::Portuguese => "pt",
            Language::Japanese => "ja",
            Language::Korean => "ko",
            Language::Hindi => "hi",
        }
    }

    /// Where Windows takes the names of days and months from.
    pub fn place(self) -> &'static str {
        match self {
            Language::English => "en-GB",
            Language::Farsi => "fa-IR",
            Language::Spanish => "es-ES",
            Language::French => "fr-FR",
            Language::German => "de-DE",
            Language::Turkish => "tr-TR",
            Language::Russian => "ru-RU",
            // The months as most Arabic countries call them, in the calendar that a computer goes by.
            Language::Arabic => "ar-EG",
            Language::Chinese => "zh-CN",
            Language::Italian => "it-IT",
            Language::Portuguese => "pt-BR",
            Language::Japanese => "ja-JP",
            Language::Korean => "ko-KR",
            Language::Hindi => "hi-IN",
        }
    }

    pub fn is_rtl(self) -> bool {
        matches!(self, Language::Farsi | Language::Arabic)
    }

    /// The one that Windows itself is shown in, or English.
    fn of_windows() -> Self {
        // The lower ten bits of the number that Windows has for it. The rest tells the country.
        match unsafe { GetUserDefaultUILanguage() } & 0x3FF {
            0x01 => Language::Arabic,
            0x04 => Language::Chinese,
            0x07 => Language::German,
            0x0A => Language::Spanish,
            0x0C => Language::French,
            0x10 => Language::Italian,
            0x11 => Language::Japanese,
            0x12 => Language::Korean,
            0x16 => Language::Portuguese,
            0x19 => Language::Russian,
            0x1F => Language::Turkish,
            0x29 => Language::Farsi,
            0x39 => Language::Hindi,
            _ => Language::English,
        }
    }

    /// The one whose code is among the words of a picture tour.
    pub fn of_words(words: &[&str]) -> Self {
        Self::ALL.into_iter().find(|l| words.contains(&l.code())).unwrap_or(Language::English)
    }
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
        Self { language: Language::of_windows(), theme: Theme::System }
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
