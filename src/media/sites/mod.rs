//! Sites whose links lead to a page with a film in it, not to the film: YouTube and Instagram. What
//! they show to a visitor who is not signed in is looked up, and nothing is done to get at more.
//!
//! A link is brought to one form, and what the user chose of it stands behind a `#`:
//! `https://www.youtube.com/watch?v=ID#1080p`, `...#sound`, `https://www.instagram.com/p/CODE/#2`.

mod insta;
mod youtube;

use super::web;
use reqwest::header::{HeaderName, HeaderValue};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const VIDEO: &str = "https://www.youtube.com/watch?v=";
const LIST: &str = "https://www.youtube.com/playlist?list=";
const POST: &str = "https://www.instagram.com/p/";
pub const SOUND: &str = "sound";
/// A page is not asked for again so soon. The addresses in it hold longer than this.
const FRESH: Duration = Duration::from_secs(20 * 60);
/// One that the browser gave cannot be asked for again here. Its addresses hold for days.
const GIVEN: Duration = Duration::from_secs(24 * 60 * 60);
/// An answer is no larger.
const MOST: usize = 24 << 20;

/// What a link leads to.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    Video(String),
    List(String),
    Post(String),
}

impl Place {
    fn link(&self) -> String {
        match self {
            Place::Video(id) => format!("{VIDEO}{id}"),
            Place::List(id) => format!("{LIST}{id}"),
            Place::Post(code) => format!("{POST}{code}/"),
        }
    }
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn place(address: &str) -> Option<Place> {
    let rest = address.split_once("//")?.1.split('#').next()?;
    let (host, path) = rest.split_once('/')?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let host = host.to_ascii_lowercase();
    let host = ["www.", "m.", "music."].iter().find_map(|s| host.strip_prefix(s)).unwrap_or(&host);
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let asked = |name: &str| query.split('&').find_map(|q| q.strip_prefix(name)?.strip_prefix('=')).filter(|v| is_word(v));
    let video = |id: &str| (id.len() == 11 && is_word(id)).then(|| Place::Video(id.to_owned()));
    match (host, &parts[..]) {
        ("youtube.com", ["watch"]) => video(asked("v")?),
        ("youtube.com", ["playlist"]) => Some(Place::List(asked("list")?.to_owned())),
        ("youtube.com" | "youtube-nocookie.com", ["shorts" | "live" | "embed" | "v", id, ..]) => video(id),
        ("youtu.be", [id]) => video(id),
        ("instagram.com", ["p" | "reel" | "reels" | "tv", code, ..] | [_, "p" | "reel" | "tv", code, ..]) => {
            (is_word(code) && *code != "audio").then(|| Place::Post((*code).to_owned()))
        }
        _ => None,
    }
}

/// The one form of a link to such a page, with what was chosen of it. `None` for other links.
pub fn tidy(address: &str) -> Option<String> {
    let place = place(address)?;
    let chosen = address.split_once('#').map(|a| a.1).filter(|c| match place {
        Place::Video(_) => *c == SOUND || height_in(c).is_some(),
        Place::Post(_) => c.parse::<usize>().is_ok_and(|n| n > 0),
        Place::List(_) => false,
    });
    Some(match chosen {
        Some(chosen) => format!("{}#{chosen}", place.link()),
        None => place.link(),
    })
}

pub fn is_site(link: &str) -> bool {
    [VIDEO, LIST, POST].iter().any(|s| link.starts_with(s)) && tidy(link).as_deref() == Some(link)
}

pub fn is_youtube(link: &str) -> bool {
    link.starts_with(VIDEO) && is_site(link)
}

/// It leads to several things, of which the user may want some.
pub fn is_list(link: &str) -> bool {
    link.starts_with(LIST) && is_site(link)
}

/// Without what was chosen.
pub fn plain(link: &str) -> &str {
    if is_site(link) { link.split('#').next().unwrap_or(link) } else { link }
}

pub fn with(link: &str, chosen: &str) -> String {
    if chosen.is_empty() { plain(link).to_owned() } else { format!("{}#{chosen}", plain(link)) }
}

pub fn chosen(link: &str) -> &str {
    link.split_once('#').map_or("", |a| a.1)
}

pub fn wants_sound(link: &str) -> bool {
    chosen(link) == SOUND && is_youtube(link)
}

/// "1080p" is at most so high. 0 is the best there is.
pub fn height_in(chosen: &str) -> Option<u32> {
    if chosen == "best" { Some(0) } else { chosen.strip_suffix('p')?.parse().ok() }
}

/// What the user likes best: the height, 0 for the best, and the language of subtitles.
static HEIGHT: AtomicU32 = AtomicU32::new(1080);
static TITLES: Mutex<String> = Mutex::new(String::new());

pub fn set_liking(height: u32, titles: &str) {
    HEIGHT.store(height, Relaxed);
    *lock(&TITLES) = titles.to_owned();
}

pub fn liked_titles() -> String {
    lock(&TITLES).clone()
}

/// What has to be looked at before one knows what it plays: a playlist, or a post.
pub fn is_many(link: &str) -> bool {
    is_list(link) || link.starts_with(POST) && is_site(link) && chosen(link).is_empty()
}

/// The part of the link for a height.
pub fn height_word(height: u32) -> String {
    if height == 0 { "best".into() } else { format!("{height}p") }
}

/// The link that a player opens: with a choice, and with the one that is saved already.
pub fn to_play(link: &str, sound: bool) -> String {
    if !is_youtube(link) || !chosen(link).is_empty() {
        return link.to_owned();
    }
    if sound {
        return with(link, SOUND);
    }
    let saved = web::store().saved().into_iter().filter(|s| plain(&s.url) == link && !wants_sound(&s.url));
    saved.max_by_key(|s| s.done).map_or_else(|| with(link, &height_word(HEIGHT.load(Relaxed))), |s| s.url)
}

/// One of the files that a site has of a film.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// What the site calls it.
    pub tag: String,
    pub address: String,
    /// The end of its name.
    pub end: String,
    pub codec: String,
    pub size: u64,
    /// As people say it: 1080 for a film of 1920 to 1080, and for one of 1080 to 1920.
    pub height: u32,
    pub frames: u32,
    pub bits: u64,
    /// In brighter colours than most screens show.
    pub bright: bool,
}

/// Subtitles in one language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Titles {
    pub code: String,
    pub name: String,
    pub address: String,
    /// Written by a machine that listened.
    pub heard: bool,
}

/// One thing of a post, or one film of a playlist.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub link: String,
    pub name: String,
    pub address: String,
    pub film: bool,
    pub picture: String,
}

/// What stands on a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// Its link, without a choice.
    pub link: String,
    pub title: String,
    pub author: String,
    pub seconds: u64,
    /// The address of a small picture of it.
    pub picture: String,
    pub films: Vec<Piece>,
    pub sounds: Vec<Piece>,
    pub titles: Vec<Titles>,
    /// For a post or a playlist.
    pub parts: Vec<Part>,
    /// A broadcast that goes on: the address of its list of pieces.
    pub live: Option<String>,
    /// The same for a film that also comes as files.
    pub stream: Option<String>,
    /// The files are given only in part, so the stream is to be taken.
    pub cut: bool,
    /// The browser gave it, where the user is signed in.
    pub given: bool,
}

/// One quality to choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// What stands behind the link for it.
    pub word: String,
    /// "1080p60"
    pub name: String,
    pub size: u64,
}

impl Page {
    /// Each height with the size of it all, the largest first.
    pub fn choices(&self) -> Vec<Choice> {
        let mut heights: Vec<u32> = self.films.iter().map(|f| f.height).collect();
        heights.sort_unstable_by(|a, b| b.cmp(a));
        heights.dedup();
        let choice = |height| {
            let files = self.files_for(&height_word(height));
            let film = files.first()?;
            let name = if film.frames > 30 { format!("{height}p{}", film.frames) } else { format!("{height}p") };
            Some(Choice { word: height_word(height), name, size: files.iter().map(|f| f.size).sum() })
        };
        heights.into_iter().filter_map(choice).collect()
    }

    pub fn sound(&self) -> Option<Choice> {
        let size = self.files_for(SOUND).first()?.size;
        Some(Choice { word: SOUND.into(), name: String::new(), size })
    }

    /// The subtitles for a language, or for its nearest kin. Written ones go before those of a
    /// machine that listened.
    pub fn titles_in(&self, language: &str) -> Option<&Titles> {
        let kin = |code: &str| code.split('-').next().map(str::to_owned);
        let near = self.titles.iter().filter(|t| !language.is_empty() && kin(&t.code) == kin(language));
        near.min_by_key(|t| (t.code != language, t.heard))
    }

    /// The choice for a link that says how high it may be: the highest up to that.
    pub fn nearest(&self, word: &str) -> Option<Choice> {
        let most = height_in(word)?;
        let all = self.choices();
        let height = |c: &Choice| height_in(&c.word).unwrap_or(0);
        all.iter().find(|c| most == 0 || height(c) <= most).or(all.last()).cloned()
    }

    /// The film and its sound, or the sound alone.
    pub fn files_for(&self, word: &str) -> Vec<Piece> {
        // The best sound that goes into the same kind of file.
        let sound = |end: &str| {
            let fits = self.sounds.iter().filter(|s| s.end == end).max_by_key(|s| s.bits);
            fits.or_else(|| self.sounds.iter().max_by_key(|s| s.bits)).cloned()
        };
        if word == SOUND {
            return sound("mp4").into_iter().collect();
        }
        let most = height_in(word).unwrap_or(HEIGHT.load(Relaxed));
        let fits = |f: &&Piece| most == 0 || f.height <= most;
        let height = self.films.iter().filter(fits).map(|f| f.height).max().or_else(|| self.films.iter().map(|f| f.height).min());
        // H.264 plays everywhere, and above 1080p VP9 is what most graphics cards know.
        let worth = |f: &&Piece| (!f.bright, ["av01", "vp", "avc1"].iter().position(|c| f.codec.starts_with(c)), f.bits);
        let film = self.films.iter().filter(|f| Some(f.height) == height).max_by_key(worth).cloned();
        let sound = film.as_ref().and_then(|f| sound(&f.end));
        film.into_iter().chain(sound).collect()
    }

    /// What the file of a choice is called.
    pub fn name_for(&self, link: &str) -> String {
        let clean = |name: &str, or: &str| Some(web::clean_name(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| or.to_owned());
        if !is_youtube(link) {
            return self.part(link).map(|p| p.name.clone()).unwrap_or_else(|| clean(&self.title, "Instagram"));
        }
        let title = clean(&self.title, "YouTube");
        let files = self.files_for(chosen(link));
        match &files[..] {
            _ if wants_sound(link) => format!("{title}.m4a"),
            [] => format!("{title}.mp4"),
            // The sound of a stream does not go into a file of the kind "webm".
            all if self.cut => format!("{title}.{}", if all[0].height > 1080 { "mkv" } else { "mp4" }),
            all if all.iter().all(|f| f.end == all[0].end) => format!("{title}.{}", all[0].end),
            _ => format!("{title}.mkv"),
        }
    }

    /// The part of a post that a link means. Without a number it is the first film.
    pub fn part(&self, link: &str) -> Option<&Part> {
        match chosen(link).parse::<usize>() {
            Ok(n) => self.parts.get(n.checked_sub(1)?),
            Err(_) => self.parts.iter().find(|p| p.film).or(self.parts.first()),
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The pages that were looked at.
static PAGES: Mutex<Option<HashMap<String, (Instant, Arc<Page>)>>> = Mutex::new(None);

/// What is known of a page without asking.
pub fn known(link: &str) -> Option<Arc<Page>> {
    lock(&PAGES).as_ref()?.get(plain(link)).map(|p| p.1.clone())
}

pub fn keep(page: Page) -> Arc<Page> {
    let page = Arc::new(page);
    lock(&PAGES).get_or_insert_default().insert(page.link.clone(), (Instant::now(), page.clone()));
    page
}

/// Looks at a page. `anew` when the addresses that it gave have run out.
pub async fn page(link: &str, anew: bool) -> Result<Arc<Page>, String> {
    let link = plain(link);
    let kept = lock(&PAGES).as_ref().and_then(|p| p.get(link).cloned());
    if let Some((at, page)) = kept
        && (cfg!(test) || !anew && at.elapsed() < if page.given { GIVEN } else { FRESH })
    {
        return Ok(page);
    }
    let page = match place(link).ok_or("There is nothing at this link any more.")? {
        Place::Video(id) => youtube::video(&id).await?,
        Place::List(id) => youtube::list(&id).await?,
        Place::Post(code) => insta::post(&code).await?,
    };
    Ok(keep_as(link, page))
}

fn keep_as(link: &str, page: Page) -> Arc<Page> {
    let parts = page.parts.into_iter().map(|p| Part { name: without_pictures(&p.name), ..p }).collect();
    keep(Page { link: link.to_owned(), title: without_pictures(&page.title), parts, ..page })
}

/// Takes what the browser saw of a post, where the user is signed in.
pub fn take_given(link: &str, post: Option<&Value>) {
    let Some(link) = tidy(link) else { return };
    if let (Some(post), Some(Place::Post(code))) = (post, place(&link))
        && let Ok(page) = insta::given(post, &code)
    {
        keep_as(plain(&link), page);
    }
}

/// Where a file of a post lies that only the browser saw. The program cannot ask for it again by itself.
pub fn given_address(link: &str) -> Option<String> {
    let page = known(link).filter(|p| p.given)?;
    page.part(link).map(|p| p.address.clone())
}

/// A name without the small pictures that people put between words: the letters of this program do
/// not have them, and in the name of a file they are in the way.
fn without_pictures(name: &str) -> String {
    let kept: String = name.chars().filter(|c| !matches!(*c as u32, 0x1F000..=0x1FBFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0xE0000..=0xE007F)).collect();
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ").replace(" .", ".");
    if kept.is_empty() { name.to_owned() } else { kept }
}

pub fn look(link: &str, stop: &AtomicBool) -> Result<Arc<Page>, String> {
    web::runtime().block_on(web::unless(|| stop.load(Relaxed), page(link, false)))
}

/// The value of a word in a line of such a list.
fn value(line: &str, key: &str) -> Option<String> {
    let rest = line.split_once(&format!("{key}="))?.1;
    let end = |c: char| if rest.starts_with('"') { c == '"' } else { c == ',' };
    Some(rest.trim_start_matches('"').split(end).next()?.to_owned())
}

/// Where the list of the sound alone is: the best of the first language.
pub fn sound_list(list: &str) -> Option<String> {
    let sounds = list.lines().filter(|l| l.starts_with("#EXT-X-MEDIA:") && value(l, "TYPE").as_deref() == Some("AUDIO"));
    sounds.max_by_key(|l| (l.contains("DEFAULT=YES"), value(l, "GROUP-ID").and_then(|g| g.parse::<u32>().ok()))).and_then(|l| value(l, "URI"))
}

/// The list of a broadcast with one quality left in it, the one that the link asks for. FFmpeg
/// looks into each before it begins, which takes long.
pub fn one_quality(list: &str, link: &str) -> String {
    let most = height_in(chosen(link)).unwrap_or(HEIGHT.load(Relaxed));
    let lines: Vec<&str> = list.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let films: Vec<(usize, u32, bool, u64)> = lines.iter().enumerate().filter(|l| l.1.starts_with("#EXT-X-STREAM-INF:")).filter_map(|(i, line)| {
        lines.get(i + 1).filter(|l| !l.starts_with('#'))?;
        let size = value(line, "RESOLUTION")?;
        let (w, h) = size.split_once('x')?;
        let height = w.parse::<u32>().ok()?.min(h.parse().ok()?);
        Some((i, height, value(line, "CODECS").is_some_and(|c| c.contains("avc1")), value(line, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0)))
    }).collect();
    let fits = |f: &&(usize, u32, bool, u64)| most == 0 || f.1 <= most;
    let best = films.iter().filter(fits).max_by_key(|f| (f.1, f.2, f.3)).or(films.iter().min_by_key(|f| f.1));
    let Some(&(at, ..)) = best else { return list.to_owned() };
    let sound = value(lines[at], "AUDIO");
    let keep = |(i, line): (usize, &&str)| match () {
        _ if i == at || i == at + 1 => true,
        _ if line.starts_with("#EXT-X-MEDIA:") => sound.is_some() && value(line, "GROUP-ID") == sound && value(line, "TYPE").as_deref() == Some("AUDIO"),
        _ => line.starts_with('#') && !line.starts_with("#EXT-X-STREAM-INF:") && !line.starts_with("#EXT-X-I-FRAME"),
    };
    let kept: Vec<&str> = lines.iter().enumerate().filter(|l| keep(*l)).map(|l| *l.1).collect();
    kept.join("\n") + "\n"
}

/// The browser that such an address is given to.
pub fn agent(link: &str) -> &'static str {
    if link.starts_with(POST) { insta::AGENT } else { youtube::AGENT }
}

/// The name of the file that a link leads to, as far as it is known.
pub fn file_name(link: &str) -> String {
    if let Some(saved) = web::store().find(link) {
        return saved.name;
    }
    if let Some(page) = known(link) {
        return page.name_for(link);
    }
    match () {
        _ if wants_sound(link) => "YouTube.m4a".into(),
        _ if link.starts_with(POST) => "Instagram.mp4".into(),
        _ => "YouTube.mp4".into(),
    }
}

/// The name without its end, once it is known.
pub fn title(link: &str) -> Option<String> {
    is_site(link).then_some(())?;
    let name = web::store().find(link).map(|s| s.name).or_else(|| known(link).map(|p| p.name_for(link)))?;
    Some(name.rsplit_once('.').map_or(name.clone(), |n| n.0.to_owned()))
}

/// Where a small picture of what a link leads to lies, as far as it is known.
pub fn poster(link: &str) -> Option<String> {
    if let Some(page) = known(link) {
        return Some(page.part(link).map_or(&page.picture, |p| &p.picture).clone()).filter(|p| !p.is_empty());
    }
    Some(format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", plain(link).strip_prefix(VIDEO)?)).filter(|_| is_youtube(link))
}

/// The bytes of a small picture.
pub fn picture(address: &str) -> Option<Vec<u8>> {
    let get = async { Ok(ask(web::client().get(address), "The site").await?.0) };
    web::runtime().block_on(web::unless(|| false, get)).ok()
}

/// Subtitles as the text of an SRT file.
pub async fn words(titles: &Titles) -> Option<String> {
    let address = format!("{}&fmt=json3", titles.address);
    let (text, _) = ask(web::client().get(address).header(HeaderName::from_static("user-agent"), youtube::AGENT), "YouTube").await.ok()?;
    youtube::srt(&serde_json::from_slice(&text).ok()?)
}

/// The bytes of an answer, and where it came from in the end.
async fn ask(request: reqwest::RequestBuilder, site: &str) -> Result<(Vec<u8>, String), String> {
    let silent = || format!("{site} could not be reached. Check your internet connection.");
    let get = async {
        let mut answer = request.send().await.map_err(|_| silent())?;
        match answer.status().as_u16() {
            200..=299 => {}
            404 | 410 => return Err("There is nothing at this link any more.".into()),
            429 => return Err(format!("{site} gets too many requests from your internet address. Try again in some minutes.")),
            code => return Err(format!("The site answered with an error: {code}")),
        }
        let from = answer.url().to_string();
        let mut all = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|_| silent())? {
            all.extend_from_slice(&chunk);
            if all.len() > MOST {
                return Err(silent());
            }
        }
        Ok((all, from))
    };
    tokio::time::timeout(Duration::from_secs(30), get).await.unwrap_or_else(|_| Err(silent()))
}

fn headers(mut request: reqwest::RequestBuilder, all: &[(&'static str, &str)]) -> reqwest::RequestBuilder {
    for (name, value) in all {
        if let Ok(value) = HeaderValue::from_str(value) {
            request = request.header(HeaderName::from_static(name), value);
        }
    }
    request
}

// --- Reading JSON ---

fn text(of: &Value) -> String {
    of.as_str().unwrap_or("").trim().to_owned()
}

/// Sites write numbers also as text.
fn number(of: &Value) -> u64 {
    of.as_u64().or_else(|| of.as_f64().map(|n| n.max(0.0) as u64)).or_else(|| of.as_str()?.parse().ok()).unwrap_or(0)
}

/// Everything that has this name, however deep it lies.
fn all_named<'a>(of: &'a Value, name: &str, found: &mut Vec<&'a Value>) {
    match of {
        Value::Object(map) => {
            for (key, value) in map {
                if key == name {
                    found.push(value);
                } else {
                    all_named(value, name, found);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| all_named(v, name, found)),
        _ => {}
    }
}

fn named<'a>(of: &'a Value, name: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    all_named(of, name, &mut found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_come_to_one_form() {
        let video = Some("https://www.youtube.com/watch?v=aqz-KE-bpKQ".to_owned());
        for link in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "http://youtube.com/watch?feature=share&v=aqz-KE-bpKQ&t=20s",
            "https://m.youtube.com/watch?v=aqz-KE-bpKQ&list=PLabc",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ#t=3",
            "https://youtu.be/aqz-KE-bpKQ?si=x_y",
            "https://www.youtube.com/shorts/aqz-KE-bpKQ",
            "https://www.youtube.com/live/aqz-KE-bpKQ?feature=share",
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ",
        ] {
            assert_eq!(tidy(link), video, "{link}");
        }
        let post = Some("https://www.instagram.com/p/Chunk8-jurw/".to_owned());
        for link in [
            "https://www.instagram.com/reel/Chunk8-jurw/?igsh=abc==",
            "https://instagram.com/p/Chunk8-jurw",
            "https://www.instagram.com/some.one/reel/Chunk8-jurw/",
            "https://www.instagram.com/tv/Chunk8-jurw/#x",
        ] {
            assert_eq!(tidy(link), post, "{link}");
        }
        assert_eq!(tidy("https://youtube.com/playlist?list=PLab_c&x=1").unwrap(), "https://www.youtube.com/playlist?list=PLab_c");
        for other in [
            "https://www.youtube.com/",
            "https://www.youtube.com/@name",
            "https://www.youtube.com/watch?v=short",
            "https://www.instagram.com/instagram/",
            "https://www.instagram.com/reels/audio/123/",
            "https://notyoutube.com/watch?v=aqz-KE-bpKQ",
            "https://a.example/watch?v=aqz-KE-bpKQ",
            "magnet:?xt=urn:btih:00",
        ] {
            assert_eq!(tidy(other), None, "{other}");
        }
    }

    #[test]
    fn what_was_chosen_stays_with_the_link() {
        let link = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        for word in ["1080p", "best", "sound"] {
            let chosen = with(link, word);
            assert_eq!(tidy(&chosen).as_ref(), Some(&chosen));
            assert!(is_site(&chosen) && plain(&chosen) == link && to_play(&chosen, true) == chosen);
        }
        assert_eq!(with(&with(link, "720p"), "sound"), format!("{link}#sound"));
        assert!(wants_sound(&to_play(link, true)) && to_play(link, false).ends_with("#1080p"));
        assert!(!is_site("https://youtu.be/aqz-KE-bpKQ") && !is_site("https://a.example/f.mp4#1080p"));
        assert_eq!(plain("https://a.example/f#x"), "https://a.example/f#x");
        assert_eq!(tidy("https://www.instagram.com/p/abc/#2").unwrap(), "https://www.instagram.com/p/abc/#2");
    }

    #[test]
    fn names_have_no_small_pictures() {
        assert_eq!(without_pictures("Surprise! 🎉 Swipe ❤️ left 1.mp4"), "Surprise! Swipe left 1.mp4");
        assert_eq!(without_pictures("می‌روم 100% – 日本 🎵"), "می‌روم 100% – 日本");
        assert_eq!(without_pictures("🎉🎉"), "🎉🎉");
    }

    #[test]
    fn a_broadcast_has_one_quality_left() {
        let list = "#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n\
            #EXT-X-MEDIA:URI=\"https://a/1\",TYPE=AUDIO,GROUP-ID=\"1\",NAME=\"Default\"\n#EXT-X-MEDIA:URI=\"https://a/2\",TYPE=AUDIO,GROUP-ID=\"2\",NAME=\"Default\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=300,CODECS=\"avc1.4D,mp4a\",RESOLUTION=640x360,AUDIO=\"1\"\nhttps://a/360\n\
            #EXT-X-STREAM-INF:BANDWIDTH=900,CODECS=\"vp09,mp4a\",RESOLUTION=1280x720,AUDIO=\"1\"\nhttps://a/720v\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800,CODECS=\"avc1.4D,mp4a\",RESOLUTION=1280x720,AUDIO=\"2\"\nhttps://a/720\n";
        let one = |word: &str| one_quality(list, &with("https://www.youtube.com/watch?v=aqz-KE-bpKQ", word));
        assert!(one("best").ends_with("AUDIO=\"2\"\nhttps://a/720\n") && one("best").contains("https://a/2\"") && !one("best").contains("https://a/1\""), "{}", one("best"));
        assert_eq!(one("best").matches("STREAM-INF").count(), 1);
        assert!(one("480p").ends_with("https://a/360\n") && one("144p").ends_with("https://a/360\n"));
        assert_eq!(sound_list(list).as_deref(), Some("https://a/2"));
        assert_eq!(one_quality("#EXTM3U\n#EXTINF:5\na.ts\n", ""), "#EXTM3U\n#EXTINF:5\na.ts\n");
    }

    #[test]
    fn a_choice_takes_what_goes_together() {
        let film = |tag: &str, codec: &str, end: &str, height, size| Piece {
            tag: tag.into(), codec: codec.into(), end: end.into(), height, size, frames: 60, bits: size, ..Default::default()
        };
        let sound = |tag: &str, end: &str, bits| Piece { tag: tag.into(), end: end.into(), bits, size: bits, ..Default::default() };
        let page = Page {
            title: "A: film?".into(),
            films: vec![
                film("315", "vp9", "webm", 2160, 900),
                film("401", "av01.0", "mp4", 2160, 500),
                Piece { bright: true, ..film("337", "vp9.2", "webm", 2160, 950) },
                film("303", "vp9", "webm", 1080, 200),
                film("299", "avc1.64", "mp4", 1080, 300),
                film("134", "avc1.4d", "mp4", 360, 20),
            ],
            sounds: vec![sound("139", "mp4", 1), sound("140", "mp4", 3), sound("251", "webm", 4)],
            ..Default::default()
        };
        let tags = |word: &str| page.files_for(word).into_iter().map(|f| f.tag).collect::<Vec<_>>();
        assert_eq!(tags("best"), ["315", "251"]);
        assert_eq!(tags("1440p"), ["299", "140"]);
        assert_eq!(tags("144p"), ["134", "140"], "nothing is so small");
        assert_eq!(tags("sound"), ["140"]);
        let all: Vec<_> = page.choices().into_iter().map(|c| (c.word, c.name, c.size)).collect();
        assert_eq!(all[0], ("2160p".into(), "2160p60".into(), 904));
        assert_eq!((all.len(), &*page.nearest("720p").unwrap().word), (3, "360p"));
        let link = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        let name = |word| page.name_for(&with(link, word));
        assert_eq!([name("best"), name("1080p"), name("sound")], ["A  film.webm", "A  film.mp4", "A  film.m4a"]);
    }

    /// `TOOLBOX_LINK=https://... cargo test looks_at_a_page -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn which_files_are_given() {
        // Each page anew, and the first bytes of every file of it.
        for link in std::env::var("TOOLBOX_LINK").unwrap().split(' ') {
            for _ in 0..2 {
                lock(&PAGES).get_or_insert_default().clear();
                let page = look(&tidy(link).unwrap(), &AtomicBool::new(false)).unwrap();
                let all: Vec<_> = page.films.iter().filter(|f| ["299", "303", "160"].contains(&&*f.tag)).chain(&page.sounds).collect();
                let asked = all.iter().map(|p| async {
                    let ask = web::client().get(&p.address).header("range", "bytes=0-999").header("user-agent", youtube::AGENT);
                    format!("{}:{}", p.tag, ask.send().await.map_or(0, |a| a.status().as_u16()))
                });
                let mut said = Vec::new();
                for a in asked {
                    said.push(web::runtime().block_on(a));
                }
                println!("{} {} spc {}", page.link, said.join(" "), all[0].address.split("spc=").nth(1).unwrap_or("").split('&').next().unwrap().len());
            }
        }
    }

    #[test]
    #[ignore]
    fn looks_at_a_page() {
        for link in std::env::var("TOOLBOX_LINK").unwrap().split(' ') {
            let link = tidy(link).unwrap();
            let start = Instant::now();
            match look(&link, &AtomicBool::new(false)) {
                Ok(p) => {
                    println!("{} by {}, {} s, after {:.1?}, live: {}, picture {:?}", p.title, p.author, p.seconds, start.elapsed(), p.live.is_some(), picture(&p.picture).map(|b| b.len()));
                    p.choices().iter().chain(&p.sound()).for_each(|c| println!("  {} {} {} MB {:?}", c.word, c.name, c.size >> 20, p.files_for(&c.word).iter().map(|f| (&*f.tag, &*f.codec)).collect::<Vec<_>>()));
                    p.titles.iter().for_each(|t| println!("  {} {} {}", t.code, t.name, t.heard));
                    p.parts.iter().take(4).for_each(|t| println!("  {} {} {}", t.link, t.name, t.film));
                    println!("  {} parts", p.parts.len());
                }
                Err(why) => println!("{link}: {why}"),
            }
        }
    }
}
