//! The way from a browser to the downloads. An extension hands over a link with what the site needs to
//! know. The browser starts this program for each message, which gives it to the one that runs.

use crate::media::links;
use crate::tray::{self, Ask, Handed};
use crate::{places, songs, win};
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const HOST: &str = "com.windowstoolbox.downloads";
/// The extension has this name in every browser, by the key in its manifest.
const ORIGIN: &str = "chrome-extension://pmkckflcinoophegfdlojajndfbjhobf/";
/// The same for Firefox, which names it in its manifest.
const FIREFOX: &str = "downloads@windows-toolbox";
/// Where browsers look for a program that an extension may speak to. Others look where Chrome does.
const BROWSERS: [&str; 4] = [r"Google\Chrome", r"Microsoft\Edge", r"BraveSoftware\Brave-Browser", "Chromium"];
/// What an extension sends at most: all posts of a profile, with where their files lie.
pub const MOST: u32 = 48 << 20;

macro_rules! files {
    ($($name:literal)*) => { [$(($name, include_bytes!(concat!("../assets/browser/", $name)).as_slice())),*] };
}

const FILES: [(&str, &[u8]); 14] = files!(
    "background.js" "renew.js" "pointed.js" "seen.js" "songs.js" "scroll.js" "popup.html" "popup.js" "icon16.png" "icon32.png" "icon48.png" "icon128.png"
    "_locales/en/messages.json" "_locales/fa/messages.json"
);

/// What differs: each kind of browser has a folder of its own.
const KINDS: [(Kind, &[u8]); 2] = [
    (Kind::Chrome, include_bytes!("../assets/browser/manifest.json")),
    (Kind::Firefox, include_bytes!("../assets/browser/firefox.json")),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// And Edge, Brave and the others that are made from it.
    Chrome,
    Firefox,
}

fn home() -> PathBuf {
    places::browser()
}

/// The folder that the user gives to the browser.
pub fn folder(kind: Kind) -> PathBuf {
    home().join(if kind == Kind::Firefox { "Firefox" } else { "Extension" })
}

pub fn is_set_up() -> bool {
    folder(Kind::Chrome).join("manifest.json").exists()
}

fn host_file(kind: Kind) -> PathBuf {
    home().join(if kind == Kind::Firefox { "firefox-host.json" } else { "host.json" })
}

fn write_files() -> std::io::Result<()> {
    for (kind, manifest) in KINDS {
        for (name, bytes) in FILES.into_iter().chain([("manifest.json", manifest)]) {
            let file = folder(kind).join(name);
            if std::fs::read(&file).is_ok_and(|old| old == bytes) {
                continue;
            }
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            std::fs::write(file, bytes)?;
        }
        let mut about = serde_json::json!({
            "name": HOST,
            "description": "Power Explorer",
            "path": std::env::current_exe()?,
            "type": "stdio",
        });
        match kind {
            Kind::Chrome => about["allowed_origins"] = [ORIGIN].into(),
            Kind::Firefox => about["allowed_extensions"] = [FIREFOX].into(),
        }
        places::write_safely(&host_file(kind), &serde_json::to_vec_pretty(&about)?)?;
    }
    Ok(())
}

/// Writes the extension to a folder, and lets the browsers find this program.
pub fn set_up() -> Result<(), String> {
    write_files().map_err(|e| format!("The files of the extension could not be saved: {e}"))?;
    if places::is_apart() || cfg!(test) {
        return Ok(());
    }
    let tell = |browser: &str, kind| {
        win::set_own_string(&format!(r"{browser}\NativeMessagingHosts\{HOST}"), "", Some(&host_file(kind).to_string_lossy()))
    };
    let all = BROWSERS.iter().all(|b| tell(b, Kind::Chrome)) & tell("Mozilla", Kind::Firefox);
    all.then_some(()).ok_or_else(|| "Windows did not let the program be entered for the browsers.".into())
}

/// After an update of the program the extension is the new one too.
pub fn refresh() {
    if is_set_up() {
        let _ = set_up();
    }
}

pub fn forget_in_windows() {
    for browser in BROWSERS.into_iter().chain(["Mozilla"]) {
        win::drop_own_key(&format!(r"{browser}\NativeMessagingHosts\{HOST}"));
    }
}

// --- As the browser starts it ---

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    /// Only asks whether anyone is there.
    hello: bool,
    /// A stretch of a song that has no link. It comes before the page that it belongs to.
    part: Option<songs::Part>,
    /// What a page has, for the small window in which the user chooses.
    page: Option<Page>,
    #[serde(flatten)]
    what: Handed,
}

/// What the extension found on a page.
#[derive(Clone, Debug, Default, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Page {
    pub title: String,
    /// The first is what was clicked, if it can be fetched.
    pub things: Vec<Thing>,
    /// The posts of someone on Instagram, whose name is the title.
    pub profile: bool,
    /// The posts come in parts with this word in common, while the extension scrolls, and more of them follow.
    pub run: String,
    pub more: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Thing {
    #[serde(flatten)]
    pub what: Handed,
    /// `film`, `sound`, `stream`, or empty for a link.
    pub kind: String,
    pub size: Option<u64>,
    pub song: Song,
}

/// What the page says of a sound.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Song {
    pub name: String,
    /// Without a link: the pieces that the page had when it was asked, and how long the whole is, if known.
    pub pieces: bool,
    pub length: f64,
}

/// Whether the browser started this program for an extension.
pub fn is_call(args: &[&str]) -> bool {
    args.first().is_some_and(|a| a.starts_with("chrome-extension://")) || is_firefox(args)
}

/// Firefox gives the file that names this program, and then the extension.
fn is_firefox(args: &[&str]) -> bool {
    matches!(args, [file, FIREFOX, ..] if file.ends_with(".json"))
}

/// Answers until the browser closes the line.
pub fn serve(args: &[&str]) {
    if args.first() != Some(&ORIGIN) && !is_firefox(args) {
        return;
    }
    let (mut from, mut to) = (std::io::stdin().lock(), std::io::stdout().lock());
    while let Some(text) = next(&mut from) {
        let done = serde_json::from_slice(&text).is_ok_and(take);
        if tell(&mut to, done).is_err() {
            return;
        }
    }
}

/// A message is its length, then so many bytes.
fn next(from: &mut impl Read) -> Option<Vec<u8>> {
    let mut size = [0; 4];
    from.read_exact(&mut size).ok()?;
    let size = u32::from_ne_bytes(size);
    if size > MOST {
        return None;
    }
    let mut text = vec![0; size as usize];
    from.read_exact(&mut text).ok()?;
    Some(text)
}

fn tell(to: &mut impl Write, ok: bool) -> std::io::Result<()> {
    let text = format!("{{\"ok\":{ok}}}");
    to.write_all(&(text.len() as u32).to_ne_bytes())?;
    to.write_all(text.as_bytes())?;
    to.flush()
}

/// A page must not make the program open a file of this computer.
fn is_fine(what: &Handed) -> bool {
    songs::is_here(&what.link) || links::is_link(&what.link) && !what.link.contains(['\r', '\n'])
}

/// Some sites play a film in slices of one file, and write into the address which one. A slice alone cannot be played, so
/// this is the address of the whole file. An older extension still sends them.
fn whole_link(link: &str) -> String {
    let host = reqwest::Url::parse(link).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    let Some((front, words)) = link.split_once('?').filter(|_| [".cdninstagram.com", ".fbcdn.net", ".googlevideo.com"].iter().any(|h| host.ends_with(h))) else { return link.to_owned() };
    let slice = |w: &&str| !["bytestart=", "byteend=", "range=", "rn=", "rbuf="].iter().any(|s| w.starts_with(s));
    format!("{front}?{}", words.split('&').filter(slice).collect::<Vec<_>>().join("&"))
}

/// Each thing once, and whole.
fn tidy(page: &mut Page) {
    page.things.retain(|t| is_fine(&t.what));
    let mut seen = std::collections::HashSet::new();
    for t in &mut page.things {
        let link = whole_link(&t.what.link);
        if link != t.what.link {
            (t.what.link, t.size) = (link, None);
        }
    }
    page.things.retain(|t| seen.insert(t.what.link.clone()));
    page.things.truncate(if page.profile { crate::gather::PART } else { 40 });
}

fn take(mut message: Message) -> bool {
    if message.hello {
        return true;
    }
    if let Some(part) = message.part {
        return songs::take(&part).is_some();
    }
    if let Some(mut page) = message.page {
        tidy(&mut page);
        let open = |page: &Page| serde_json::to_vec(page).is_ok_and(|text| run(&["--catch"], Some(&text)));
        return if page.run.is_empty() { open(&page) } else { crate::gather::take(page, open, give) };
    }
    if !is_fine(&message.what) {
        return false;
    }
    message.what.link = whole_link(&message.what.link);
    let ask = Ask::Download(message.what);
    give(&ask)
}

/// Gives it to the program that runs, or starts it first.
pub fn give(ask: &Ask) -> bool {
    if tray::hand_over(ask) {
        return true;
    }
    // It does not run yet. It starts near the clock, and opens its window if it has to ask.
    if !run(&["--background"], None) {
        return false;
    }
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(150));
        if tray::hand_over(ask) {
            return true;
        }
    }
    false
}

/// Starts this program beside the browser, which would otherwise end it with itself. `text` is what it can read.
fn run(words: &[&str], text: Option<&[u8]>) -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    /// The browser ends what belongs to its own group of programs.
    const APART: u32 = 0x0100_0000;
    let Ok(exe) = std::env::current_exe() else { return false };
    win::keep_own_pipes();
    let begin = |flags| {
        let mut command = std::process::Command::new(&exe);
        if places::is_apart() {
            command.arg("--apart").arg(places::data());
        }
        command.args(words).stdin(if text.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags);
        let Ok(mut child) = command.spawn() else { return false };
        // Not as words of the command, which other programs can see: there may be cookies in it.
        match (text, child.stdin.take()) {
            (Some(text), Some(mut to)) => to.write_all(text).is_ok(),
            _ => true,
        }
    };
    begin(APART) || begin(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_read_and_answered() {
        let mut sent = Vec::new();
        for text in [r#"{"hello":true}"#, r#"{"link":"https://a.example/f.zip","cookies":"a=b"}"#] {
            sent.extend((text.len() as u32).to_ne_bytes());
            sent.extend(text.as_bytes());
        }
        sent.extend([255, 255, 255, 255, 1]);
        let mut from = &sent[..];
        let first: Message = serde_json::from_slice(&next(&mut from).unwrap()).unwrap();
        assert!(first.hello);
        let second: Message = serde_json::from_slice(&next(&mut from).unwrap()).unwrap();
        assert!(!second.hello && second.what.link == "https://a.example/f.zip" && second.what.cookies == "a=b");
        assert!(next(&mut from).is_none(), "far too long");
        let mut out = Vec::new();
        tell(&mut out, true).unwrap();
        assert_eq!(out, [&11u32.to_ne_bytes()[..], b"{\"ok\":true}"].concat());
    }

    #[test]
    fn each_browser_is_known() {
        assert!(is_call(&[ORIGIN, "--parent-window=0"]) && is_call(&[r"C:\a b\firefox-host.json", FIREFOX]));
        assert!(!is_call(&[]) && !is_call(&[r"C:\film.mkv", FIREFOX]) && !is_call(&[r"C:\a.json", "other@x"]));
    }

    #[test]
    fn only_links_come_from_a_browser() {
        let fine = |link: &str| is_fine(&Handed { link: link.into(), ..Default::default() });
        assert!(fine("https://a.example/f.zip") && fine("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"));
        for bad in ["", "file:///C:/x.torrent", r"C:\x.torrent", r"\\server\x.torrent", "javascript:1", "https://a.example/\nhttps://b.example/"] {
            assert!(!fine(bad), "{bad}");
        }
    }

    #[test]
    fn slices_become_the_whole_film() {
        let slice = |n: u32| format!("https://scontent-x.cdninstagram.com/o1/v/t16/AQ.mp4?_nc_cat=1&efg=eyJ2%3D&oh=0a&oe=6B&bytestart={n}&byteend={}", n + 500);
        let thing = |link: String| Thing { what: Handed { link, ..Default::default() }, kind: "film".into(), size: Some(501), ..Default::default() };
        let other = "https://a.example/f.mp4?range=1&bytestart=2";
        let mut page = Page { things: vec![thing(slice(943)), thing(slice(1444)), thing(other.into()), thing("file:///C:/x".into())], ..Default::default() };
        tidy(&mut page);
        assert_eq!(page.things.iter().map(|t| (&*t.what.link, t.size)).collect::<Vec<_>>(), [("https://scontent-x.cdninstagram.com/o1/v/t16/AQ.mp4?_nc_cat=1&efg=eyJ2%3D&oh=0a&oe=6B", None), (other, Some(501))]);
    }

    #[test]
    fn the_extension_is_whole() {
        let all: std::collections::HashMap<&str, &[u8]> = FILES.into_iter().collect();
        let [chrome, firefox] = KINDS.map(|(_, manifest)| serde_json::from_slice::<serde_json::Value>(manifest).unwrap());
        assert!(chrome["key"].is_string() && all.contains_key(chrome["background"]["service_worker"].as_str().unwrap()));
        assert!(all.contains_key(firefox["background"]["scripts"][0].as_str().unwrap()));
        assert_eq!(firefox["browser_specific_settings"]["gecko"]["id"], FIREFOX);
        assert_eq!((&chrome["version"], &chrome["permissions"]), (&firefox["version"], &firefox["permissions"]));
        let texts = |l: &str| -> std::collections::BTreeMap<String, serde_json::Value> { serde_json::from_slice(all[&*format!("_locales/{l}/messages.json")]).unwrap() };
        assert!(texts("en").keys().eq(texts("fa").keys()));
        assert!(std::str::from_utf8(all["background.js"]).unwrap().contains(HOST) && std::str::from_utf8(all["popup.js"]).unwrap().contains(HOST));
    }
}
