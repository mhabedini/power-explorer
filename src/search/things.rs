//! What can be found beside files: the apps of the Start menu, what the computer can be told to
//! do, and what was opened before. All of it is the user's own, and never leaves this program.

use super::text::{Query, folded};
use crate::media::tags;
use crate::{places, win};
use eframe::egui::ColorImage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{HSTRING, PCWSTR, PWSTR};

// --- Apps ---

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// What Windows knows it by.
    pub id: String,
}

/// The thread that asks for apps and icons needs this once.
pub fn prepare_thread() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// Everything that is in "All apps" of the Start menu, but no links to websites and no removers.
pub fn apps() -> Vec<App> {
    let list = || -> windows::core::Result<Vec<App>> {
        let mut all = Vec::new();
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                let _ = items.Next(&mut one, None);
                let Some(item) = one[0].take() else { break };
                let text = |how| item.GetDisplayName(how).ok().map(take);
                if let (Some(name), Some(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                    all.push(App { name, id });
                }
            }
        }
        Ok(all)
    };
    let mut all = list().unwrap_or_default();
    all.retain(|a| is_wanted(&a.name, &a.id));
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all.dedup_by(|a, b| a.name == b.name && a.id == b.id);
    all
}

fn is_wanted(name: &str, id: &str) -> bool {
    let (name, id) = (name.to_lowercase(), id.to_lowercase());
    let ends = |list: &[&str]| list.iter().any(|e| id.ends_with(e));
    !name.contains("uninstall") && !name.starts_with("remove ") && !id.starts_with("http") && !ends(&[".url", ".htm", ".html", ".txt", ".pdf", ".chm", ".rtf"])
}

fn take(text: PWSTR) -> String {
    let own = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0 as _)) };
    own
}

pub fn start_app(id: &str) -> Result<(), String> {
    win::shell_open(&format!("shell:AppsFolder\\{id}"))
}

// --- Icons ---

/// Whose icon is wanted.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    App(String),
    /// By the ending alone, so that no file is touched.
    Ending(String),
    Folder,
}

pub fn icon(of: &Look) -> Option<ColorImage> {
    match of {
        Look::App(id) => unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?;
            let bitmap = item.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
            let image = tags::pixels(bitmap);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            image
        },
        // 48 pixels wide, enough for a sharp picture at every scale but the largest.
        Look::Ending(end) => by_name(&format!("a.{end}"), false, SHIL_EXTRALARGE),
        Look::Folder => by_name("folder", true, SHIL_EXTRALARGE),
    }
}

/// The icon that files of this name have, from one of the lists of Windows. The file need not exist.
pub fn by_name(name: &str, folder: bool, list: u32) -> Option<ColorImage> {
    let name = win::wide(name);
    let mut about = SHFILEINFOW::default();
    unsafe {
        let size = size_of::<SHFILEINFOW>() as u32;
        let flags = SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES;
        let attributes = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        if SHGetFileInfoW(PCWSTR(name.as_ptr()), attributes, Some(&mut about), size, flags) == 0 {
            return None;
        }
        let list: IImageList = SHGetImageList(list as i32).ok()?;
        let icon = list.GetIcon(about.iIcon, ILD_TRANSPARENT.0).ok()?;
        let image = picture_of(icon);
        let _ = DestroyIcon(icon);
        image
    }
}

fn picture_of(icon: HICON) -> Option<ColorImage> {
    let mut parts = ICONINFO::default();
    unsafe {
        GetIconInfo(icon, &mut parts).ok()?;
        let image = tags::pixels(parts.hbmColor).map(trimmed);
        for part in [parts.hbmColor, parts.hbmMask] {
            let _ = DeleteObject(HGDIOBJ(part.0));
        }
        image
    }
}

/// Windows puts an icon that comes in small sizes only into the corner of an empty picture.
fn trimmed(image: ColorImage) -> ColorImage {
    let [w, h] = image.resolution();
    let filled = |x: usize, y: usize| image.pixels()[y * w + x].a() > 0;
    let side = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| filled(*x, *y)).map(|(x, y)| x.max(y) + 1).max().unwrap_or(0);
    let side = side.next_multiple_of(16);
    if side == 0 || side >= w.min(h) { image } else { image.region_by_pixels([0, 0], [side, side]) }
}

// --- What the computer can be told ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Do {
    ShutDown,
    Restart,
    Sleep,
    Lock,
    Dark,
    EmptyBin,
    Screenshot,
    Settings,
    /// An app of Power Explorer, by the word that opens it.
    Ours(&'static str),
}

pub struct Deed {
    pub what: Do,
    pub name: &'static str,
    /// Other words that people use for it.
    pub also: &'static str,
    pub glyph: char,
}

pub const DEEDS: [Deed; 18] = [
    Deed { what: Do::ShutDown, name: "Shut down the computer", also: "turn power off خاموش", glyph: '\u{E7E8}' },
    Deed { what: Do::Restart, name: "Restart the computer", also: "reboot ریستارت", glyph: '\u{E777}' },
    Deed { what: Do::Sleep, name: "Put the computer to sleep", also: "خواب", glyph: '\u{E708}' },
    Deed { what: Do::Lock, name: "Lock the computer", also: "sign قفل", glyph: '\u{E72E}' },
    Deed { what: Do::Dark, name: "Switch between light and dark", also: "mode theme black white night تاریک روشن", glyph: '\u{E793}' },
    Deed { what: Do::EmptyBin, name: "Empty the Recycle Bin", also: "trash delete سطل زباله", glyph: '\u{E74D}' },
    Deed { what: Do::Screenshot, name: "Take a screenshot", also: "screen shot snip capture picture عکس صفحه", glyph: '\u{E7C5}' },
    Deed { what: Do::Settings, name: "Windows Settings", also: "options control panel تنظیمات", glyph: '\u{E713}' },
    Deed { what: Do::Ours("files"), name: "Files", also: "explorer folders فایل پوشه", glyph: '\u{E8B7}' },
    Deed { what: Do::Ours("music"), name: "Music player", also: "songs audio موزیک آهنگ", glyph: '\u{EC4F}' },
    Deed { what: Do::Ours("video"), name: "Video player", also: "films movies فیلم", glyph: '\u{E714}' },
    Deed { what: Do::Ours("downloads"), name: "Download manager", also: "downloads torrent دانلود", glyph: '\u{E896}' },
    Deed { what: Do::Ours("archives"), name: "Archives", also: "zip rar 7z unpack extract compress آرشیو فشرده", glyph: '\u{F012}' },
    Deed { what: Do::Ours("viewer"), name: "Viewer", also: "pictures photos pdf documents عکس تصویر", glyph: '\u{E8B9}' },
    Deed { what: Do::Ours("island"), name: "Island", also: "timer notch تایمر", glyph: '\u{E916}' },
    Deed { what: Do::Ours("wallpaper"), name: "Wallpapers", also: "background desktop picture پس زمینه", glyph: '\u{E771}' },
    Deed { what: Do::Ours("space"), name: "Free up space", also: "big large repeated duplicate copies files drive full clean حجیم تکراری", glyph: '\u{EDA2}' },
    Deed { what: Do::Ours("check"), name: "PC check", also: "laptop computer hardware battery health test buy sell used لپتاپ", glyph: '\u{E9D9}' },
];

impl Do {
    /// What cannot be taken back, or closes programs, is asked about first.
    pub fn is_grave(self) -> bool {
        matches!(self, Do::ShutDown | Do::Restart | Do::EmptyBin)
    }

    pub fn run(self) -> Result<(), String> {
        match self {
            Do::ShutDown => win::rest_computer(true),
            Do::Restart => {
                std::process::Command::new("shutdown.exe").args(["/r", "/t", "0"]).spawn().map_err(|e| e.to_string())?;
            }
            Do::Sleep => win::rest_computer(false),
            Do::Lock => unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.map_err(|e| e.message())?,
            Do::Dark => win::set_dark(!win::prefers_dark()),
            Do::EmptyBin => {
                let how = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
                // An empty one is refused, which is fine.
                let _ = unsafe { SHEmptyRecycleBinW(Some(HWND::default()), PCWSTR::null(), how) };
            }
            Do::Screenshot => win::shell_open("ms-screenclip:")?,
            Do::Settings => win::shell_open("ms-settings:")?,
            Do::Ours(word) => own(&["--open", word])?,
        }
        Ok(())
    }
}

/// Starts this program with these words. It gives them to the window that is open.
pub fn own(words: &[&str]) -> Result<(), String> {
    let mut command = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    if places::is_apart() {
        command.arg("--apart").arg(places::data());
    }
    command.args(words).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// --- What was opened before ---

/// Something that was opened from here.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Known {
    App { id: String, name: String },
    File { folder: String, name: String, is_folder: bool },
}

impl Known {
    pub fn name(&self) -> &str {
        match self {
            Known::App { name, .. } | Known::File { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Use {
    what: Known,
    times: u32,
    last: u64,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Past {
    uses: Vec<Use>,
    /// What was chosen for the same letters the last time.
    chosen: HashMap<String, Known>,
}

const KEPT: usize = 300;

impl Past {
    fn file() -> std::path::PathBuf {
        places::data().join("search.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = places::write_safely(&Self::file(), text.as_bytes());
        }
    }

    pub fn note(&mut self, typed: &str, what: &Known, now: u64) {
        match self.uses.iter_mut().find(|u| u.what == *what) {
            Some(u) => (u.times, u.last) = (u.times.saturating_add(1), now),
            None => self.uses.push(Use { what: what.clone(), times: 1, last: now }),
        }
        let typed = folded(typed.trim());
        if !typed.is_empty() && typed.len() <= 40 {
            self.chosen.insert(typed, what.clone());
        }
        if self.uses.len() > KEPT {
            self.uses.sort_by_key(|u| std::cmp::Reverse(u.last));
            self.uses.truncate(KEPT);
        }
        let uses = &self.uses;
        self.chosen.retain(|_, w| uses.iter().any(|u| u.what == *w));
    }

    /// It is not there any more.
    pub fn forget(&mut self, what: &Known) {
        self.uses.retain(|u| u.what != *what);
        self.chosen.retain(|_, w| w != what);
    }

    /// The last ones, the newest first.
    pub fn recent(&self, most: usize) -> Vec<Known> {
        let mut all: Vec<&Use> = self.uses.iter().collect();
        all.sort_by_key(|u| std::cmp::Reverse(u.last));
        all.into_iter().take(most).map(|u| u.what.clone()).collect()
    }

    pub fn chosen_for(&self, typed: &str) -> Option<&Known> {
        self.chosen.get(&folded(typed.trim()))
    }

    /// How many points it is better for having been opened often and lately.
    pub fn bonus(&self, what: &Known, now: u64) -> u32 {
        let Some(u) = self.uses.iter().find(|u| u.what == *what) else { return 0 };
        let days = now.saturating_sub(u.last) / 86_400;
        let often = 40 + 30 * u.times.min(64).ilog2();
        match days {
            0..=3 => often,
            4..=30 => often / 2,
            _ => often / 4,
        }
    }

    /// Those that have the words that were typed.
    pub fn matching(&self, query: &Query) -> Vec<(u32, Known)> {
        self.uses.iter().filter_map(|u| query.score(&folded(u.what.name())).map(|s| (s, u.what.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Known {
        Known::File { folder: r"D:\Films".into(), name: name.into(), is_folder: false }
    }

    #[test]
    fn what_is_opened_often_and_lately_goes_first() {
        let mut past = Past::default();
        const DAY: u64 = 86_400;
        past.note("hol", &file("holiday.mkv"), 100 * DAY);
        for _ in 0..5 {
            past.note("rep", &file("report.pdf"), 101 * DAY);
        }
        let now = 102 * DAY;
        assert!(past.bonus(&file("report.pdf"), now) > past.bonus(&file("holiday.mkv"), now));
        assert!(past.bonus(&file("report.pdf"), now + 60 * DAY) < past.bonus(&file("report.pdf"), now));
        assert_eq!(past.bonus(&file("other"), now), 0);
        assert_eq!(past.recent(1), [file("report.pdf")]);
        assert_eq!(past.chosen_for(" HOL"), Some(&file("holiday.mkv")));
        assert_eq!(past.matching(&Query::new("rep")).len(), 1);
        past.forget(&file("holiday.mkv"));
        assert!(past.chosen_for("hol").is_none() && past.recent(9).len() == 1);
        // It is kept as text and comes back.
        let back: Past = serde_json::from_str(&serde_json::to_string(&past).unwrap()).unwrap();
        assert_eq!(back.recent(9), past.recent(9));
        for i in 0..400 {
            past.note("", &file(&format!("{i}")), now + i);
        }
        assert_eq!(past.recent(1000).len(), KEPT);
    }

    #[test]
    fn removers_and_websites_are_no_apps() {
        assert!(is_wanted("Firefox", "308046B0AF4A39CB"));
        assert!(!is_wanted("Uninstall Tool", "x") && !is_wanted("Help", r"C:\a\Help.chm") && !is_wanted("Site", "https://a.b"));
    }

    #[test]
    fn small_icons_lose_their_empty_ground() {
        let mut image = ColorImage::filled([48, 48], eframe::egui::Color32::TRANSPARENT);
        image.pixels_mut()[14 * 48 + 15] = eframe::egui::Color32::RED;
        assert_eq!(trimmed(image.clone()).resolution(), [16, 16]);
        image.pixels_mut()[40 * 48 + 2] = eframe::egui::Color32::RED;
        assert_eq!(trimmed(image).resolution(), [48, 48]);
    }

    /// The Start menu of this computer, and icons of three kinds.
    #[test]
    fn this_computer_has_apps_and_icons() {
        prepare_thread();
        let all = apps();
        assert!(all.len() > 5, "{}", all.len());
        for look in [Look::Folder, Look::Ending("txt".into()), Look::App(all[0].id.clone())] {
            let image = icon(&look).unwrap_or_else(|| panic!("no icon for {look:?}"));
            assert!(image.width() >= 32 && image.pixels().iter().any(|p| p.a() > 200), "{look:?}");
        }
    }
}
