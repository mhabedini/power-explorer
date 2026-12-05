//! The small window that opens when somebody asks for a download in the browser: what the page has, the quality, the
//! name and the folder. It is a program of its own, so it opens whatever the main window does, or when that is closed.

use crate::browser::{self, Page, Thing};
use crate::downloads::{Kind, folder_name, folder_name_of};
use crate::files::size_text;
use crate::gather::{self, Stand};
use crate::fluent::{self, Words, line, within};
use crate::i18n::{self, tr};
use crate::media::sites;
use crate::media::web::{self, Access, Glance};
use crate::model::Status;
use crate::pages::player::clock;
use crate::prefs::{Language, Prefs, Theme};
use crate::songs::{self, Ready};
use crate::tray::{Ask, Handed};
use crate::{ui, win};
use eframe::egui::{self, Align, Align2, Frame, Key, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, ViewportCommand, vec2};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const SIZE: egui::Vec2 = vec2(560.0, 470.0);
const MOST: u64 = browser::MOST as u64;

/// What was found out about one of them.
enum Known {
    Looking,
    Link(Glance),
    /// Of a video from YouTube: what stands behind the link, the name and the size.
    Choices(String, Vec<(String, String, u64)>),
    /// A song without a link. Its bytes are here already.
    Song(Ready),
    /// One of a post or playlist. All that is to be known of it stands there.
    Part,
    Not(String),
}

enum Answer {
    /// What a post or playlist has in it.
    Parts(usize, Result<Arc<sites::Page>, String>),
    Song(usize, Result<Ready, String>),
    /// The songs without a link are where they belong, or why not.
    Saved(Result<Option<PathBuf>, String>),
    Glance(usize, Result<Glance, String>),
    Choices(usize, Result<(String, Vec<(String, String, u64)>), String>),
    Given(bool),
}

/// The picture tour of it.
struct Pictures {
    folder: PathBuf,
    at: usize,
    since: Instant,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

struct Catch {
    page: Page,
    known: HashMap<usize, Known>,
    /// Which are ticked, and the quality of those that have several.
    chosen: Vec<bool>,
    quality: HashMap<usize, usize>,
    name: String,
    /// The user wrote it, so it stays.
    named: bool,
    folder: PathBuf,
    own_folder: bool,
    tell: Sender<Answer>,
    answers: Receiver<Answer>,
    giving: bool,
    failed: bool,
    /// Why a song could not be saved, or where it lies now.
    trouble: String,
    saved: Option<PathBuf>,
    pictures: Option<Pictures>,
    raised: bool,
    /// More posts of the profile may come, and when it last looked for them.
    more: bool,
    looked: Instant,
}

/// `--catch`, with the page on its input.
pub fn run(tour: Option<(&str, &[&str])>) -> Result<(), Box<dyn std::error::Error>> {
    let page = match tour {
        Some(_) => made_up(),
        None => {
            let mut text = Vec::new();
            std::io::stdin().take(MOST).read_to_end(&mut text)?;
            serde_json::from_slice(&text)?
        }
    };
    let window = egui::ViewportBuilder::default().with_title("Power Explorer").with_inner_size(SIZE).with_min_inner_size(vec2(460.0, 360.0)).with_always_on_top();
    let prefs = match tour {
        Some((_, words)) => Prefs { language: if words.contains(&"fa") { Language::Farsi } else { Language::English }, theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light } },
        None => Prefs::load(),
    };
    let folder = tour.map(|t| PathBuf::from(t.0));
    let run = page.run.clone();
    let done = eframe::run_native("Power Explorer download", crate::options(window), Box::new(move |cc| Ok(Box::new(Catch::new(&cc.egui_ctx, page, prefs, folder)))));
    // However it was closed, the browser may stop now, unless the downloads have begun.
    gather::leave(&run);
    Ok(done?)
}

const PICTURE: &str = "picture";

fn tidy_title(title: &str) -> String {
    crate::together::room::tidy(title, 150)
}

/// One film or picture of a post on Instagram, of which nothing more is to be found out.
fn is_part(thing: &Thing) -> bool {
    !thing.kind.is_empty() && !sites::is_youtube(&thing.what.link) && sites::is_site(&thing.what.link) && !sites::is_many(&thing.what.link)
}

/// The films and pictures of a post or playlist.
fn things_of(page: &sites::Page, from: &Handed) -> Vec<Thing> {
    let thing = |part: &sites::Part| {
        let youtube = sites::is_youtube(&part.link);
        let name = if youtube { format!("{}.mp4", part.name) } else { part.name.clone() };
        Thing { what: Handed { link: part.link.clone(), name, ..from.clone() }, kind: if part.film || youtube { "film" } else { PICTURE }.into(), ..Default::default() }
    };
    page.parts.iter().map(thing).collect()
}

/// Puts the films and pictures of each post in its place, where the browser said already what is in it.
fn opened(mut page: Page) -> Page {
    let single = page.things.len() == 1;
    let mut things = Vec::new();
    for thing in std::mem::take(&mut page.things) {
        let seen = thing.what.post.as_ref().and_then(|post| {
            let link = sites::tidy(&thing.what.link)?;
            sites::take_given(&link, Some(post));
            sites::known(&link).filter(|p| p.given)
        });
        match seen {
            Some(post) => {
                if single && !page.profile {
                    page.title.clone_from(&post.title);
                }
                things.extend(things_of(&post, &thing.what));
            }
            None => things.push(thing),
        }
    }
    Page { things, ..page }
}

/// Films and pictures of posts that came after the user had pressed Download. They go into the same group.
pub fn rest(page: Page, group: &str) -> Vec<Handed> {
    // What the page did not tell of a post cannot be asked for here, one after the other, while the browser waits.
    let mut all: Vec<Handed> = opened(page).things.into_iter().filter(is_part).map(|t| t.what).collect();
    in_order(&mut all, group);
    all
}

/// Puts them into their group, with a name of its own for each.
fn in_order(all: &mut [Handed], group: &str) {
    let (mut told, mut names, mut next) = (HashSet::new(), HashSet::new(), HashMap::<String, usize>::new());
    for h in all {
        h.group = group.to_owned();
        // What the browser saw of a post goes along once, as it can be long.
        if h.post.is_some() && !told.insert(sites::plain(&h.link).to_owned()) {
            h.post = None;
        }
        // Several films of one page get its title, and a number.
        if !h.name.is_empty() && !names.insert(h.name.to_lowercase()) {
            let (stem, end) = h.name.rsplit_once('.').map_or((h.name.clone(), String::new()), |(s, e)| (s.to_owned(), format!(".{e}")));
            let n = next.entry(h.name.to_lowercase()).or_insert(2);
            h.name = loop {
                let name = format!("{stem} {n}{end}");
                *n += 1;
                if names.insert(name.to_lowercase()) {
                    break name;
                }
            };
        }
    }
}

fn is_single_site(link: &str) -> bool {
    sites::is_youtube(link) && !sites::is_many(link)
}

/// The end of a name, for a kind of file. Names of pages have none.
fn ending(kind: &str, link: &str, stream: bool) -> &'static str {
    let path = link.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    match kind.split(';').next().unwrap_or("").trim() {
        _ if stream => "mkv",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/quicktime" => "mov",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        k if k.starts_with("video/") => "mp4",
        k if k.starts_with("audio/") => "mp3",
        _ if path.ends_with(".mp3") => "mp3",
        _ => "",
    }
}

impl Catch {
    fn new(ctx: &egui::Context, page: Page, prefs: Prefs, tour: Option<PathBuf>) -> Self {
        let mut page = opened(page);
        i18n::set_farsi(prefs.language == Language::Farsi);
        let dark = prefs.theme.is_dark();
        ui::install(ctx, dark);
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
        page.title = tidy_title(&page.title);
        let (tell, answers) = channel();
        let count = page.things.len();
        let mut catch = Self {
            // Of a page with many things it is the first one, and of posts all that is in them.
            chosen: (0..count).map(|i| i == 0 || page.profile || is_part(&page.things[i])).collect(), known: HashMap::new(), quality: HashMap::new(), name: String::new(), named: false,
            folder: PathBuf::new(), own_folder: page.profile, more: !page.run.is_empty() && page.more, looked: Instant::now(), page, tell, answers, giving: false, failed: false, trouble: String::new(), saved: None, pictures: tour.map(|folder| Pictures { folder, at: 0, since: Instant::now(), asked: false, saved: Arc::default() }), raised: false,
        };
        let settings = crate::downloads::settings_on_disk();
        catch.folder = settings.folder_for(catch.page.things.first().map_or(Kind::Other, |t| if t.kind == "sound" { Kind::Music } else if t.kind.is_empty() && !is_single_site(&t.what.link) { Kind::of(&t.what.link) } else { Kind::Video }));
        for i in 0..count {
            if is_part(&catch.page.things[i]) {
                catch.known.insert(i, Known::Part);
            } else if i < 12 && !catch.page.profile {
                catch.look(ctx, i);
            }
        }
        if catch.pictures.is_some() {
            catch.known.insert(0, Known::Link(Glance { size: None, kind: "application/x-mpegurl".into(), name: None, stream: true, locked: false, piece: false }));
            catch.known.insert(1, Known::Link(Glance { size: Some(734_003_200), kind: "video/mp4".into(), name: None, stream: false, locked: false, piece: false }));
        }
        catch.look_on(ctx);
        catch.set_name();
        catch
    }

    /// Asks the site what stands there, beside the window.
    fn look(&mut self, ctx: &egui::Context, i: usize) {
        self.known.insert(i, Known::Looking);
        if self.pictures.is_some() {
            return;
        }
        let pieces = self.page.things[i].song.pieces;
        let (what, tell, wake) = (self.page.things[i].what.clone(), self.tell.clone(), ctx.clone());
        // Many posts after each other are too much for Instagram when they come fast.
        let pause = if self.page.profile { Duration::from_secs(3) } else { Duration::ZERO };
        std::thread::spawn(move || {
            std::thread::sleep(pause);
            let answer = if songs::is_made(&what.link) {
                Answer::Song(i, songs::look(&what.link, pieces))
            } else if is_single_site(&what.link) {
                Answer::Choices(i, sites::look(&what.link, &AtomicBool::new(false)).map(|page| {
                    let mut all: Vec<_> = page.choices().into_iter().map(|c| (c.word, c.name, c.size)).collect();
                    all.extend(page.sound().map(|c| (c.word, "Sound only".to_owned(), c.size)));
                    (page.title.clone(), all)
                }))
            } else if let Some(link) = sites::tidy(&what.link) {
                // What the browser sees goes before what a visitor is shown.
                sites::take_given(&link, what.post.as_ref());
                Answer::Parts(i, sites::look(&link, &AtomicBool::new(false)))
            } else if !crate::media::links::is_web(&what.link) {
                // Magnet links and the like are looked into later.
                Answer::Parts(i, Ok(Arc::default()))
            } else {
                Answer::Glance(i, web::glance(&what.link, &Access { referer: what.referer.clone(), cookies: what.cookies.clone(), agent: what.agent.clone(), ..Default::default() }))
            };
            let _ = tell.send(answer);
            wake.request_repaint();
        });
    }

    fn hear(&mut self, ctx: &egui::Context) {
        while let Ok(answer) = self.answers.try_recv() {
            match answer {
                Answer::Glance(i, Ok(glance)) => {
                    // A link to another page is no download, unless it is all there is.
                    if glance.kind.starts_with("text/html") {
                        self.known.insert(i, Known::Not("This link leads to a web page, not to a file.".into()));
                        self.untick(i);
                    } else if glance.locked {
                        self.known.insert(i, Known::Not("Copy-protected. It plays only in the browser.".into()));
                        self.untick(i);
                    } else if glance.piece {
                        self.known.insert(i, Known::Not("Only a piece out of the middle of a film.".into()));
                        self.untick(i);
                    } else {
                        self.known.insert(i, Known::Link(glance));
                    }
                }
                Answer::Choices(i, Ok((title, all))) => {
                    // The quality that the user likes stands first.
                    let liked = crate::downloads::settings_on_disk().height;
                    let at = all.iter().position(|c| sites::height_in(&c.0).is_some_and(|h| h <= liked)).unwrap_or(0);
                    self.quality.insert(i, at);
                    self.known.insert(i, Known::Choices(title, all));
                }
                Answer::Parts(i, Ok(page)) => self.list(i, &page),
                Answer::Song(i, Ok(ready)) => {
                    self.known.insert(i, Known::Song(ready));
                }
                Answer::Saved(Ok(None)) => ctx.send_viewport_cmd(ViewportCommand::Close),
                Answer::Saved(Ok(at)) => (self.giving, self.saved) = (false, at),
                Answer::Saved(Err(why)) => (self.giving, self.trouble) = (false, why),
                Answer::Song(i, Err(why)) | Answer::Glance(i, Err(why)) | Answer::Choices(i, Err(why)) | Answer::Parts(i, Err(why)) => {
                    // When Instagram does not want to be asked, the other posts are not asked for either.
                    if self.page.profile {
                        for other in (0..self.page.things.len()).filter(|n| *n != i && !self.known.contains_key(n)).collect::<Vec<_>>() {
                            self.known.insert(other, Known::Not(why.clone()));
                            self.chosen[other] = false;
                        }
                    }
                    self.known.insert(i, Known::Not(why));
                    self.untick(i);
                }
                Answer::Given(true) => ctx.send_viewport_cmd(ViewportCommand::Close),
                Answer::Given(false) => (self.giving, self.failed) = (false, true),
            }
            self.look_on(ctx);
            self.set_name();
        }
    }

    /// Posts of a profile whose files the page did not tell are looked up one after the other, as a visitor.
    fn look_on(&mut self, ctx: &egui::Context) {
        if self.page.profile && self.pictures.is_none() && !self.known.values().any(|k| matches!(k, Known::Looking))
            && let Some(next) = (0..self.page.things.len()).find(|n| !self.known.contains_key(n))
        {
            self.look(ctx, next);
        }
    }

    /// Adds the posts that the browser has found meanwhile.
    fn gather(&mut self, ctx: &egui::Context) {
        if !self.more || self.pictures.is_some() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        if self.looked.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.looked = Instant::now();
        let (things, ended) = gather::news(&self.page.run);
        self.more = !ended;
        self.add(things);
        self.look_on(ctx);
    }

    fn add(&mut self, things: Vec<Thing>) {
        // Who has unticked them all wants only what they tick themselves.
        let ticked = self.chosen.is_empty() || self.chosen.contains(&true);
        for thing in opened(Page { things, profile: true, ..Default::default() }).things {
            if is_part(&thing) {
                self.known.insert(self.page.things.len(), Known::Part);
            }
            self.page.things.push(thing);
            self.chosen.push(ticked);
        }
    }

    /// Puts the films and pictures of a post or playlist in the place of its link.
    fn list(&mut self, i: usize, page: &sites::Page) {
        self.known.insert(i, Known::Part);
        if page.parts.is_empty() {
            return;
        }
        let from = self.page.things[i].what.clone();
        if self.page.things.len() == 1 {
            self.page.title = tidy_title(&page.title);
            // Pictures have a folder of their own.
            let settings = crate::downloads::settings_on_disk();
            if self.folder == settings.folder_for(Kind::Video) && page.parts.iter().all(|p| !p.film && !sites::is_youtube(&p.link)) {
                self.folder = settings.folder_for(Kind::of(&page.parts[0].name));
            }
        }
        for (n, thing) in things_of(page, &from).into_iter().enumerate() {
            // The others keep their places, as more may still be found out about them.
            if n == 0 {
                self.page.things[i] = thing;
            } else {
                self.known.insert(self.page.things.len(), Known::Part);
                self.page.things.push(thing);
                self.chosen.push(self.chosen[i]);
            }
        }
    }

    /// The next one that can be fetched takes its place.
    fn untick(&mut self, i: usize) {
        if std::mem::take(&mut self.chosen[i])
            && !self.chosen.contains(&true)
            && let Some(next) = (0..self.chosen.len()).find(|n| !matches!(self.known.get(n), Some(Known::Not(_))))
        {
            self.chosen[next] = true;
        }
    }

    fn only(&self) -> Option<usize> {
        let mut ticked = (0..self.chosen.len()).filter(|&i| self.chosen[i]);
        ticked.next().filter(|_| ticked.next().is_none())
    }

    fn set_name(&mut self) {
        if !self.named && let Some(i) = self.only() {
            self.name = self.name_of(i);
        }
    }

    /// The name that a file gets: what the site says, or else the title of the page, as addresses are seldom names.
    fn name_of(&self, i: usize) -> String {
        let thing = &self.page.things[i];
        if let Some(Known::Choices(title, _)) = self.known.get(&i) {
            return title.clone();
        }
        // What plays there says its name to the browser.
        let title = if thing.song.name.is_empty() { &self.page.title } else { &thing.song.name };
        let title = title.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], " ").trim().to_owned();
        if let Some(Known::Song(ready)) = self.known.get(&i) {
            return format!("{}.{}", if title.is_empty() { "song" } else { &title }, ready.ending);
        }
        let (sent, kind, stream) = match self.known.get(&i) {
            Some(Known::Link(g)) => (g.name.clone(), g.kind.as_str(), g.stream),
            _ => (None, "", thing.kind == "stream"),
        };
        let sent = sent.filter(|_| thing.song.name.is_empty());
        if let Some(name) = sent.or_else(|| Some(thing.what.name.clone()).filter(|n| !n.is_empty())) {
            return name;
        }
        let own = crate::media::links::file_name(&thing.what.link);
        let ending = ending(kind, &thing.what.link, stream);
        // Files on a page are named after it. A link that was clicked has a name of its own.
        if !thing.kind.is_empty() && !title.is_empty() && !ending.is_empty() {
            return format!("{title}.{ending}");
        }
        own
    }

    /// Where the files go: into the folder, or into a new one there under the name of the film or the page.
    fn goes_to(&self) -> PathBuf {
        if !self.own_folder {
            return self.folder.clone();
        }
        let name = match self.only().filter(|_| self.page.run.is_empty()) {
            Some(i) => match self.known.get(&i) {
                Some(Known::Choices(title, _)) => folder_name(title),
                _ => folder_name_of(&self.name),
            },
            None => folder_name(&self.page.title),
        };
        self.folder.join(name)
    }

    fn handed(&self) -> Vec<Handed> {
        let only = self.only();
        let one = |i: usize| {
            let mut what = self.page.things[i].what.clone();
            if let (Some(Known::Choices(_, all)), Some(at)) = (self.known.get(&i), self.quality.get(&i))
                && let Some(choice) = all.get(*at)
            {
                what.link = sites::with(&what.link, &choice.0);
            } else {
                what.name = if only == Some(i) { self.name.trim().to_owned() } else { self.name_of(i) };
            }
            what
        };
        let mut all: Vec<Handed> = (0..self.chosen.len()).filter(|&i| self.chosen[i] && !songs::is_made(&self.page.things[i].what.link)).map(one).collect();
        let group = if self.own_folder && (all.len() > 1 || !self.page.run.is_empty()) { folder_name(&self.page.title) } else { String::new() };
        in_order(&mut all, &group);
        all
    }

    fn give(&mut self, ctx: &egui::Context, ask: Ask) {
        (self.giving, self.failed) = (true, false);
        let (tell, wake) = (self.tell.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(Answer::Given(browser::give(&ask)));
            wake.request_repaint();
        });
    }

    /// Saves the songs that have no link. All others go to the downloads.
    fn save(&mut self, ctx: &egui::Context, folder: PathBuf) {
        let only = self.only();
        let name = |i: usize| if only == Some(i) { self.name.trim().to_owned() } else { self.name_of(i) };
        let made: Vec<(Ready, String)> = (0..self.chosen.len()).filter(|&i| self.chosen[i]).filter_map(|i| match self.known.get(&i) {
            Some(Known::Song(ready)) => Some((ready.clone(), name(i))),
            _ => None,
        }).collect();
        let rest = self.handed();
        if made.is_empty() {
            return self.give(ctx, Ask::Fetch(rest, folder));
        }
        (self.giving, self.failed) = (true, false);
        self.trouble.clear();
        let (tell, wake) = (self.tell.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut at = Ok(None);
            for (ready, name) in made {
                at = songs::save(&ready, &folder, &name).map(Some);
                if at.is_err() {
                    break;
                }
            }
            let _ = tell.send(match at {
                Ok(_) if !rest.is_empty() && !browser::give(&Ask::Fetch(rest, folder)) => Answer::Given(false),
                at => Answer::Saved(at),
            });
            wake.request_repaint();
        });
    }

    fn page(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let whole = ui.max_rect();
        let foot = whole.with_min_y(whole.bottom() - 68.0);
        ui.painter().rect_filled(foot, 0.0, p.card);
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, fluent::edge(0.0)));
        let body = whole.with_max_y(foot.top()).shrink2(vec2(22.0, 16.0));
        let title = if self.page.title.is_empty() { Words::ours("Download") } else { Words::Name(self.page.title.clone()) };
        line(ui, Rect::from_min_size(body.min, vec2(body.width(), 28.0)), &title, 19.0, true, p.ink);
        let nothing = self.page.things.is_empty();
        let note = match (nothing, self.page.things.len()) {
            (true, _) if self.page.profile => "No post of this profile was seen yet. Open the profile in the browser, scroll down past the posts that you want, then try again. If that does not help, reload the page there first.",
            _ if self.more => "The browser scrolls on, and what it finds is added here. You can press Download now: the rest follows by itself.",
            _ if !self.page.run.is_empty() => "These are all posts that the browser found.",
            _ if self.page.profile => "These are the posts that you have seen on the page. For more, scroll further down there, then try again.",
            (true, _) => "Nothing was found on this page yet. Play the film or sound for a moment, then try again.",
            (_, 1) => "Choose where it goes.",
            _ => "Found on this page. Choose what you want.",
        };
        within(ui, body.with_min_y(body.top() + 32.0), ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui::text(ui, note, 13.5, false, p.muted);
            if nothing {
                return;
            }
            ui.add_space(4.0);
            // Those that are no files cannot be chosen.
            let good: Vec<usize> = (0..self.chosen.len()).filter(|i| !matches!(self.known.get(i), Some(Known::Not(_)))).collect();
            if good.len() > 1 {
                let on = good.iter().filter(|&&i| self.chosen[i]).count();
                if let Some(all) = ui::tick_all(ui, on, good.len(), &format!("{on} of {} files", good.len())) {
                    good.iter().for_each(|&i| self.chosen[i] = all);
                    self.named = false;
                    self.set_name();
                }
            }
            let room = (ui.available_height() - if self.only().is_some() { 134.0 } else { 82.0 }).max(80.0);
            ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                (0..self.page.things.len()).for_each(|i| self.thing(ui, i));
                // The whole reason, when there is nothing else.
                if let (1, Some(Known::Not(why))) = (self.page.things.len(), self.known.get(&0)) {
                    ui.add_space(4.0);
                    ui::paragraph(ui, why);
                }
            });
            ui.add_space(8.0);
            let only = self.only().filter(|i| !matches!(self.known.get(i), Some(Known::Choices(..))));
            if only.is_some() {
                ui::text(ui, "Name", 12.5, true, p.ink);
                let field = TextEdit::singleline(&mut self.name).align(Align2([ui::near(), Align::Center])).margin(Margin::symmetric(10, 6)).desired_width(f32::INFINITY);
                self.named |= ui.add(field).changed();
            }
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            within(ui, row, ui::from_far(), |ui| {
                if ui::quiet(ui, None, "Change the folder", "").clicked() && let Some(folder) = win::pick_folder("Change the folder") {
                    self.folder = folder.into();
                }
                let rest = ui.available_rect_before_wrap();
                line(ui, rest.with_min_y(rest.center().y - 9.0), &Words::Name(self.goes_to().to_string_lossy().into_owned()), 12.5, false, p.muted);
            });
            let many = self.chosen.iter().filter(|c| **c).count() > 1;
            ui::tick(ui, &mut self.own_folder, if many { "In a folder of their own" } else { "In a folder of its own" });
        });
        within(ui, foot.shrink2(vec2(22.0, 0.0)), ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if self.giving {
                let (spot, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                ui::spinner_at(ui, spot.center(), 18.0);
                ui::text(ui, "Starting…", 13.5, false, p.ink);
                return;
            }
            if let Some(at) = self.saved.clone() {
                if ui::primary(ui, "Close").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui::secondary(ui, "Show in folder").clicked() {
                    let _ = crate::explorer::reveal(&at.to_string_lossy());
                }
                ui::text(ui, "Saved", 13.5, false, p.ink);
                return;
            }
            let any = self.chosen.contains(&true);
            if nothing || !any {
                if ui::primary(ui, "Close").clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                return;
            }
            // Enter does what the first button says.
            let enter = !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Enter));
            if ui::primary(ui, "Download").clicked() || enter {
                let folder = self.goes_to();
                if !self.page.run.is_empty() {
                    let group = if self.own_folder { folder_name(&self.page.title) } else { String::new() };
                    let last = gather::decide(&self.page.run, Stand::Goes(folder.clone(), group));
                    self.add(last);
                    self.more = false;
                }
                self.save(&ctx, folder);
            }
            let plays = self.only().is_some_and(|i| !songs::is_made(&self.page.things[i].what.link)) && self.only().is_some_and(|i| self.page.things[i].kind != PICTURE && !self.page.things[i].kind.is_empty() || sites::is_site(&self.page.things[i].what.link));
            if plays && ui::secondary(ui, "Play while downloading").clicked() {
                self.give(&ctx, Ask::Play(self.handed().into_iter().map(|h| h.link).collect()));
            }
            if ui::quiet(ui, None, "Cancel", "").clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if self.failed {
                ui::text(ui, "Power Explorer does not answer.", 13.0, false, p.fail);
            }
            if !self.trouble.is_empty() {
                ui::text(ui, &self.trouble, 13.0, false, p.fail);
            }
        });
    }

    /// One of the things: its tick, what it is, how large, and its qualities.
    fn thing(&mut self, ui: &mut Ui, i: usize) {
        let p = ui::c();
        let link = self.page.things[i].what.link.clone();
        let (kind, size) = (self.page.things[i].kind.clone(), self.page.things[i].size);
        let lost = matches!(self.known.get(&i), Some(Known::Not(_)));
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), if lost { Sense::hover() } else { Sense::click() });
        // A profile has many that are not to be seen.
        if !ui.is_rect_visible(rect) {
            return;
        }
        let lit = ui.ctx().animate_bool(response.id, response.hovered() && !lost);
        ui.painter().rect(rect, 6.0, ui::mix(p.card, p.card_hover, lit), Stroke::new(1.0, if self.chosen[i] { p.accent } else { fluent::edge(0.0) }), StrokeKind::Inside);
        if response.has_focus() {
            ui::focus_ring(ui, rect);
        }
        if response.clicked() {
            self.chosen[i] = !self.chosen[i];
            self.named = false;
            self.set_name();
        }
        if !lost {
            ui::tick_box(ui, ui::part(rect, 14.0, 18.0).center(), self.chosen[i], false);
        } else {
            ui::paint_mark(ui, ui::part(rect, 14.0, 18.0).center(), ui::Mark::Status(Status::Skipped));
        }
        let words = ui::part(rect, 46.0, rect.width() - 60.0);
        let name = match self.known.get(&i) {
            Some(Known::Choices(title, _)) => title.clone(),
            _ if !self.page.things[i].song.name.is_empty() => self.page.things[i].song.name.clone(),
            Some(Known::Song(_)) => self.name_of(i),
            _ if songs::is_made(&link) => self.page.title.clone(),
            _ if !self.page.things[i].what.name.is_empty() => self.page.things[i].what.name.clone(),
            _ => crate::media::links::file_name(&link),
        };
        line(ui, words.with_min_y(rect.top() + 8.0), &Words::Name(if name.is_empty() { link.clone() } else { name }), 13.5, true, if lost { p.muted } else { p.ink });
        let what = match kind.as_str() {
            "stream" => "Film in pieces",
            "film" => "Film",
            "sound" => "Sound",
            PICTURE => "Picture",
            _ => "Link",
        };
        let note = match self.known.get(&i) {
            Some(Known::Not(_)) if self.page.things.len() == 1 => tr("This cannot be downloaded"),
            Some(Known::Not(why)) => tr(why),
            // The page has only what was played so far, and a little more.
            Some(Known::Song(r)) if self.page.things[i].song.length > r.length + 5.0 => format!("{} {} / {}. {}", tr("Only so far:"), clock(r.length), clock(self.page.things[i].song.length), tr("Let it play to its end for all of it.")),
            Some(Known::Song(r)) => format!("{}, {}, {}", tr("Sound"), clock(r.length), tr(&size_text(r.size))),
            Some(Known::Looking) => tr("Looking at the link…"),
            Some(Known::Link(g)) if g.size.or(size).is_some() => format!("{}, {}", tr(if kind.is_empty() { "File" } else { what }), tr(&size_text(g.size.or(size).unwrap_or(0)))),
            Some(Known::Link(g)) if g.stream => tr("Film in pieces"),
            _ => tr(what),
        };
        line(ui, words.with_min_y(rect.top() + 28.0), &Words::Name(note.clone()), 12.0, false, p.muted);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, !lost, self.chosen[i], &note));
        ui::tip(response, if songs::is_made(&link) { "The page made this sound itself." } else { &link });
        if let Some(Known::Choices(_, all)) = self.known.get(&i) {
            let mut at = self.quality.get(&i).copied().unwrap_or(0);
            for (n, (_, name, size)) in all.iter().enumerate() {
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(row, 4.0, p.ink.gamma_multiply(0.05));
                }
                let spot = ui::part(row, 48.0, 14.0).center();
                ui.painter().circle_stroke(spot, 7.0, Stroke::new(1.0, p.muted));
                if at == n {
                    ui.painter().circle_filled(spot, 4.0, p.accent);
                }
                let place = row.with_min_y(row.top() + 6.0);
                line(ui, ui::part(place, 72.0, 200.0), &Words::ours(name.clone()), 13.0, false, p.ink);
                fluent::line_far(ui, ui::part(place, 280.0, place.width() - 294.0), &Words::ours(size_text(*size)), 13.0, false, p.muted);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, at == n, name));
                if response.clicked() {
                    at = n;
                }
            }
            self.quality.insert(i, at);
        }
    }

    fn picture(&mut self, ctx: &egui::Context) {
        let Some(shots) = &mut self.pictures else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        if !shots.asked && shots.since.elapsed() > Duration::from_millis(500) {
            shots.asked = true;
            let (saved, path) = (shots.saved.clone(), shots.folder.join(format!("catch-{}.png", shots.at)));
            ctx.request_screenshot(move |image| {
                let _ = crate::tour::write_png(&path, &image);
                saved.fetch_add(1, Relaxed);
            });
        }
        if shots.saved.load(Relaxed) <= shots.at {
            return;
        }
        (shots.at, shots.asked, shots.since) = (shots.at + 1, false, Instant::now());
        match shots.at {
            1 => {
                let all = [("1080", "1080p60", 734_003_200), ("720", "720p", 292_480_667), ("sound", "Sound only", 9_830_400)].map(|c| (c.0.to_owned(), c.1.to_owned(), c.2));
                self.page.things.truncate(1);
                self.chosen.truncate(1);
                self.own_folder = true;
                self.known.insert(0, Known::Choices(self.page.title.clone(), all.to_vec()));
            }
            2 => {
                let part = |n: usize, film| sites::Part { link: format!("https://www.instagram.com/p/abc/#{n}"), name: format!("a.friend - Our day {n}.{}", if film { "mp4" } else { "jpg" }), film, ..Default::default() };
                (self.own_folder, self.known) = (true, HashMap::new());
                self.list(0, &sites::Page { title: "a.friend - Our day".into(), parts: vec![part(1, true), part(2, false), part(3, false), part(4, true)], ..Default::default() });
                self.set_name();
            }
            3 => {
                self.page.things.truncate(1);
                self.chosen = vec![false];
                self.known.insert(0, Known::Not("Instagram shows this post only to those who are signed in. Open it in your browser, and press the button of the Power Explorer extension there.".into()));
            }
            4 => (self.page, self.chosen) = (Page { title: self.page.title.clone(), ..Default::default() }, Vec::new()),
            5 => {
                (self.page, self.chosen, self.known) = (Page { title: "a.friend".into(), profile: true, ..Default::default() }, Vec::new(), HashMap::new());
                for n in 1..=60 {
                    let (film, code) = (n % 3 == 1, format!("P{n}"));
                    let what = Handed { link: format!("https://www.instagram.com/p/{code}/"), name: format!("a.friend - Our day {n}.{}", if film { "mp4" } else { "jpg" }), ..Default::default() };
                    self.page.things.push(Thing { what, kind: if film { "film" } else { PICTURE }.into(), ..Default::default() });
                    self.chosen.push(true);
                    self.known.insert(n - 1, Known::Part);
                }
                (self.own_folder, self.name) = (true, String::new());
            }
            6 => (self.page.run, self.more) = ("tour".into(), true),
            7 => (self.page.run, self.more, self.page.things, self.chosen, self.known) = (String::new(), false, Vec::new(), Vec::new(), HashMap::new()),
            _ => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }
}

impl eframe::App for Catch {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.hear(&ctx);
        self.gather(&ctx);
        if !std::mem::replace(&mut self.raised, true) {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        // For the test of the whole way, in a copy that runs apart.
        if crate::places::is_apart() && !self.giving && matches!(self.known.get(&0), Some(Known::Link(_))) && std::env::var_os("TOOLBOX_CATCH").is_some() {
            let folder = self.folder.clone();
            self.give(&ctx, Ask::Fetch(self.handed(), folder));
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        egui::CentralPanel::no_frame().frame(Frame::new().fill(ui::c().ground)).show(ui, |ui| self.page(ui));
        self.picture(&ctx);
    }
}

/// For the picture tour.
fn made_up() -> Page {
    let thing = |link: &str, kind: &str, size| Thing { what: Handed { link: link.into(), ..Default::default() }, kind: kind.into(), size, ..Default::default() };
    Page {
        title: "The Garden: a short film".into(),
        things: vec![
            thing("https://video.example.com/garden/master.m3u8", "stream", None),
            thing("https://video.example.com/garden/trailer.mp4", "film", Some(734_003_200)),
            thing("https://cdn.example.com/sound/theme.mp3", "sound", Some(4_194_304)),
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_get_names_that_say_what_they_are() {
        let mut catch = Catch::new(&egui::Context::default(), made_up(), Prefs::default(), Some(std::env::temp_dir()));
        assert_eq!(catch.name, "The Garden  a short film.mkv");
        let folder = catch.folder.clone();
        assert_eq!(catch.goes_to(), folder);
        catch.own_folder = true;
        assert_eq!(catch.goes_to(), folder.join("The Garden  a short film"));
        catch.known.insert(0, Known::Not(String::new()));
        catch.untick(0);
        catch.set_name();
        assert_eq!((catch.only(), catch.name.as_str()), (Some(1), "The Garden  a short film.mp4"));
        catch.name = "Mine.mp4".into();
        assert_eq!(catch.goes_to(), folder.join("Mine"));
        assert_eq!(catch.handed()[0].name, "Mine.mp4");
        catch.chosen[2] = true;
        assert_eq!(catch.goes_to(), folder.join("The Garden  a short film"), "several of one page are called as the page");
        assert_eq!(catch.handed().iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["The Garden  a short film.mp4", "The Garden  a short film.mp3"]);
        // A post is listed with all that is in it, and what the browser saw of it goes along once.
        let mut post = made_up();
        post.things.truncate(1);
        post.things[0].what = Handed { link: "https://www.instagram.com/reel/abc/?igsh=x".into(), post: Some(serde_json::json!({})), ..Default::default() };
        let mut listed = Catch::new(&egui::Context::default(), post, Prefs::default(), Some(std::env::temp_dir()));
        let part = |n: usize, film| sites::Part { link: format!("https://www.instagram.com/p/abc/#{n}"), name: format!("One {n}.jpg"), film, ..Default::default() };
        listed.list(0, &sites::Page { title: "One".into(), parts: vec![part(1, true), part(2, false), part(3, false)], ..Default::default() });
        listed.chosen[0] = false;
        listed.set_name();
        let handed = listed.handed();
        assert_eq!(handed.iter().map(|h| (h.link.as_str(), h.name.as_str(), h.post.is_some())).collect::<Vec<_>>(), [("https://www.instagram.com/p/abc/#2", "One 2.jpg", true), ("https://www.instagram.com/p/abc/#3", "One 3.jpg", false)]);
        listed.own_folder = true;
        assert_eq!(listed.goes_to(), listed.folder.join("One"));
        // All posts of a profile: each with what is in it, all ticked, in a folder and group of their own.
        let file = |end: &str| serde_json::json!([{ "url": format!("https://scontent-x.cdninstagram.com/v/{end}"), "width": 1080, "height": 1080 }]);
        let one = |n: usize| serde_json::json!({ "image_versions2": { "candidates": file(&format!("{n}.jpg")) }, "video_versions": if n == 1 { file("1.mp4") } else { serde_json::json!([]) } });
        let mut two = serde_json::json!({ "user": { "username": "a.friend" }, "caption": { "text": "Our day" }, "carousel_media": [one(1), one(2)] });
        let thing = |code: &str, post: &serde_json::Value| Thing { what: Handed { link: format!("https://www.instagram.com/p/{code}/"), post: Some(post.clone()), ..Default::default() }, ..Default::default() };
        let mut things = vec![thing("PROFILE1", &two)];
        two["carousel_media"] = serde_json::json!([]);
        two["image_versions2"] = one(3)["image_versions2"].clone();
        things.extend([thing("PROFILE2", &two), thing("PROFILE3", &two)]);
        let page = Page { title: "a.friend".into(), profile: true, things, ..Default::default() };
        let all = Catch::new(&egui::Context::default(), page, Prefs::default(), Some(std::env::temp_dir()));
        assert_eq!(all.chosen, [true; 4]);
        assert_eq!(all.goes_to(), all.folder.join("a.friend"));
        let handed = all.handed();
        assert_eq!(handed.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["a.friend - Our day 1.mp4", "a.friend - Our day 2.jpg", "a.friend - Our day.jpg", "a.friend - Our day 3.jpg"]);
        assert_eq!(handed.iter().map(|h| h.post.is_some()).collect::<Vec<_>>(), [true, false, true, true]);
        assert!(handed.iter().all(|h| h.group == "a.friend"));
        // Two of one kind do not get the same name.
        catch.known.insert(0, Known::Link(Glance { size: None, kind: "video/mp4".into(), name: None, stream: false, locked: false, piece: false }));
        catch.chosen[0] = true;
        assert_eq!(catch.handed().iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["The Garden  a short film.mp4", "The Garden  a short film 2.mp4", "The Garden  a short film.mp3"]);
    }
}
