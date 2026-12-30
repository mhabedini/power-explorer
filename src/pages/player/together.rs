//! Watch Together in the video player: the panel with the room, the people and the chat, and the
//! part that keeps this player where the room is. The room itself is in `src/together/`.

use super::faces::Faces;
use super::view::hint;
use super::*;
use crate::fluent::{self, Words, icon_button, line, within};
use crate::i18n::{rtl, tr, whole};
use crate::media::web::{self, Opened as Found};
use crate::media::{ffmpeg::Body, torrent};
use crate::together::door::{Asking, Finder};
use crate::together::give::{Giver, Opener, Taken};
use crate::together::room::{Film, Line, Person, Source, Stand, tidy};
use crate::together::{INTERNET, Secret, Together, clock as room_clock, print};
use crate::ui;
use eframe::egui::{Align, Align2, Margin, Rect, Sense, TextEdit, Ui, Vec2, pos2, vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

pub const PEOPLE: char = '\u{E716}';
const SEND: char = '\u{E724}';
const COPY: char = '\u{E8C8}';
const LEAVE: char = '\u{F3B1}';
const CLOCK: char = '\u{E916}';
const FILM: char = '\u{E8B2}';

/// Nearer than this is in step, in seconds.
const CLOSE: f64 = 0.04;
/// Farther than this it jumps, and otherwise it goes a little faster or slower.
const FAR: f64 = 1.5;
/// Between two jumps.
const REST: Duration = Duration::from_secs(3);
/// A line of the chat stands over the film for so long, when the panel is closed.
const SHOWN: u64 = 7000;

/// The same for a person on every device. White reads well on all of them.
const COLORS: [Color32; 8] = [
    Color32::from_rgb(0x0F, 0x6C, 0xBD),
    Color32::from_rgb(0x9A, 0x00, 0x89),
    Color32::from_rgb(0x0E, 0x70, 0x0E),
    Color32::from_rgb(0x8E, 0x56, 0x2E),
    Color32::from_rgb(0x5C, 0x2E, 0x91),
    Color32::from_rgb(0x00, 0x5E, 0x6A),
    Color32::from_rgb(0xA4, 0x26, 0x2C),
    Color32::from_rgb(0x4F, 0x5B, 0x66),
];

/// The film of the room as this player has it.
#[derive(Clone, PartialEq)]
struct Opened {
    id: String,
    path: String,
    /// `same`, `like`, `other`, or empty before it is known.
    fit: &'static str,
}

/// Something that is looked up beside the window.
struct Later<T> {
    of: String,
    stop: Arc<AtomicBool>,
    answer: Receiver<T>,
}

impl<T: Send + 'static> Later<T> {
    fn new(ctx: &egui::Context, of: &str, look: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> Self {
        let (tell, answer) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (halt, wake) = (stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(look(&halt));
            wake.request_repaint();
        });
        Self { of: of.to_owned(), stop, answer }
    }
}

impl<T> Drop for Later<T> {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Everything about the room in this player.
#[derive(Default)]
pub struct Side {
    pub open: bool,
    room: Option<Together>,
    /// The user's name for the others. `None` before it was read from its file.
    name: Option<String>,
    /// A room link that is being typed.
    link: String,
    note: Option<&'static str>,
    typed: String,
    write: bool,
    copied: Option<Instant>,
    opened: Option<Opened>,
    /// The next film that is loaded is that of the room.
    taking: Option<Film>,
    /// A film of one's own for everybody, once it is loaded.
    offer: Option<(String, bool)>,
    declined: Option<String>,
    /// The film of the room could not be opened.
    broken: bool,
    prints: HashMap<String, (u64, String)>,
    printing: Option<Later<Option<(u64, String)>>>,
    /// One's own copy of a film that a friend opened.
    copy: Option<Later<Option<String>>>,
    found: Option<(String, Option<String>)>,
    looking: Option<Later<Result<String, String>>>,
    /// Whether films go to others in the same home. `None` before it was read from its file.
    give: Option<bool>,
    giver: Option<Giver>,
    /// Whether others at home can find the room. `None` before it was read from its file.
    shown: Option<bool>,
    /// Looks for rooms at home while the user could join one.
    finder: Option<Finder>,
    /// The film that somebody in the home was asked for.
    asks: String,
    /// The film that comes from another device of the home.
    taken: Arc<Mutex<Option<Taken>>>,
    jumped: Option<Instant>,
    /// The speed that the engine was given.
    rate: f64,
    got: (Option<Instant>, i32),
    /// Lines up to this time were seen.
    seen: u64,
    pub(super) faces: Faces,
}

fn name_file() -> PathBuf {
    crate::places::data().join("together.json")
}

/// The addresses of a torrent that can be told to others. Those with a personal key in them stay here.
/// Those of the own network stay here too, but not in the tests with two copies on one computer, which are `apart`.
fn open_trackers(all: &[String], apart: bool) -> Vec<String> {
    let plain = |t: &&String| {
        let Some((kind, rest)) = t.split_once("://") else { return false };
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        matches!(kind, "udp" | "http" | "https") && matches!(path, "" | "announce") && (apart || is_outside(host)) && t.len() < 200
    };
    all.iter().filter(plain).take(8).cloned().collect()
}

/// A host on the internet, as far as its name tells, and not one in the own network.
fn is_outside(host: &str) -> bool {
    let name = host.rsplit_once('@').map_or(host, |h| h.1);
    let name = match name.strip_prefix('[') {
        Some(six) => six.split(']').next().unwrap_or(six),
        None => name.split(':').next().unwrap_or(name),
    };
    match name.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()),
        Ok(std::net::IpAddr::V6(ip)) => ip.segments()[0] & 0xE000 == 0x2000,
        // "router", "nas.local" and numbers written in other ways.
        Err(_) => name.contains('.') && !name.ends_with(".local") && !name.ends_with(".localhost") && !name.ends_with(".") && name.contains(|c: char| c.is_ascii_alphabetic()) && !name.starts_with("0x"),
    }
}

/// Opens a film to be read for somebody else in the home. What is still downloaded comes as it arrives.
fn opener(path: &str) -> Opener {
    let path = path.to_owned();
    Arc::new(move |stop| -> Option<Box<dyn Body>> {
        if let Some(file) = links::local(&path) {
            return Some(Box::new(std::fs::File::open(file).ok()?));
        }
        if links::is_torrent(&path) {
            return torrent::shelf().open(&path, stop).ok();
        }
        match web::store().open(&path, stop).ok()? {
            Found::File(body) => Some(body).filter(|b| b.size().is_some()),
            _ => None,
        }
    })
}

/// Whether a film is one file, which others can get from here.
fn can_give(path: &str) -> bool {
    !links::is_web(path) || links::local(path).is_some() || links::peek(path).is_some()
}

fn host_of(link: &str) -> &str {
    link.split("//").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("")
}

/// A web link as others may have it: without a name and password.
fn to_share(link: &str) -> String {
    let link = if sites::is_youtube(link) { sites::plain(link) } else { link };
    let host = host_of(link);
    match host.rsplit_once('@') {
        Some((_, bare)) => link.replacen(host, bare, 1),
        None => link.to_owned(),
    }
}

fn index_in(magnet: &str) -> usize {
    magnet.split(['?', '&']).find_map(|p| p.strip_prefix("so=")?.parse().ok()).unwrap_or(0)
}

/// How well a film fits, by its length alone.
fn by_length(own: Option<f64>, theirs: f64) -> &'static str {
    match own {
        Some(own) if theirs > 0.0 => if (own - theirs).abs() <= 2.0 { "like" } else { "other" },
        _ => "like",
    }
}

impl Player {
    // --- The room ---

    pub fn in_room(&self) -> bool {
        self.side.room.is_some()
    }

    /// The film that is open is the one of the room, so that everybody shares its buttons.
    fn shares(&self) -> bool {
        let Some(room) = &self.side.room else { return false };
        let Some(opened) = &self.side.opened else { return false };
        self.current() == Some(&opened.path) && room.room().stand.film.as_ref().is_some_and(|f| f.id == opened.id)
    }

    /// What was chosen before.
    fn kept(&self) -> serde_json::Value {
        std::fs::read_to_string(name_file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    fn keep(&mut self) {
        let what = serde_json::json!({"name": tidy(self.name(), 40), "give": self.may_give(), "shown": self.is_shown()});
        let _ = std::fs::create_dir_all(crate::places::data());
        let _ = std::fs::write(name_file(), what.to_string());
    }

    fn name(&mut self) -> &mut String {
        let kept = self.side.name.is_none().then(|| tidy(self.kept()["name"].as_str().unwrap_or(""), 40));
        self.side.name.get_or_insert_with(|| kept.unwrap_or_default())
    }

    fn may_give(&mut self) -> bool {
        let kept = self.side.give.unwrap_or_else(|| self.kept()["give"].as_bool().unwrap_or(false));
        *self.side.give.insert(kept)
    }

    fn is_shown(&mut self) -> bool {
        let kept = self.side.shown.unwrap_or_else(|| self.kept()["shown"].as_bool().unwrap_or(false));
        *self.side.shown.insert(kept)
    }

    fn show_room_at_home(&mut self, shown: bool) {
        self.side.shown = Some(shown);
        self.with_room(|r, _| r.door.set_open(shown));
        self.keep();
    }

    /// The film that is open comes from another device of the home.
    fn is_taken(&self, path: &str) -> bool {
        crate::together::lock(&self.side.taken).as_ref().is_some_and(|t| t.link == path)
    }

    /// Opens a room, or goes into one.
    fn enter_room(&mut self, ctx: &egui::Context, secret: Option<Secret>, near: Vec<std::net::SocketAddr>) {
        self.leave_room();
        self.keep();
        let name = tidy(self.name(), 40);
        let shown = if name.is_empty() { tr("Guest") } else { name };
        let wake = ctx.clone();
        let joins = secret.is_some();
        let room = Together::new(&shown, secret, near, move || wake.request_repaint());
        let wake = ctx.clone();
        self.side.faces.call = Some(room.call(move || wake.request_repaint()));
        self.side.room = Some(room);
        (self.side.note, self.side.seen, self.side.finder) = (None, room_clock(), None);
        let shown = self.is_shown();
        self.with_room(|r, _| r.door.set_open(shown));
        self.side.link.clear();
        // What is open already is for the others too, but who joins comes to watch theirs.
        if !joins && let Some(path) = self.current().map(str::to_owned) {
            self.side.offer = Some((path, self.playing()));
        }
    }

    /// The film stays open and goes on alone. For the others nothing changes.
    pub fn leave_room(&mut self) {
        // A film that comes from somebody in the home goes on too, as long as they give it.
        let taken = std::mem::take(&mut self.side.taken);
        self.side = Side { open: self.side.open, name: self.side.name.take(), give: self.side.give, shown: self.side.shown, taken, prints: std::mem::take(&mut self.side.prints), ..Default::default() };
        if let Some(engine) = self.engine() {
            engine.set_rate(self.rate);
        }
    }

    /// A room link that was clicked or pasted. It is joined after a press on Join. False when it is none.
    pub fn invited(&mut self, text: &str) -> bool {
        let Some(read) = Secret::read(text) else { return false };
        (self.side.open, self.drawer) = (true, false);
        let here = self.side.room.as_ref().map(|r| r.room().secret.link());
        match read {
            Err(why) => self.message = Some((Status::Warn, why.into())),
            Ok(secret) if here == Some(secret.link()) => {}
            Ok(_) if here.is_some() => self.message = Some((Status::Warn, "Leave this room first, then open the link of the other one.".into())),
            Ok(secret) => (self.side.link, self.side.note) = (secret.link_at(&Secret::near(text)), None),
        }
        true
    }

    // --- What the user does, for everybody ---

    /// Plays or pauses for everybody. False when no film is shared.
    pub(super) fn toggle_together(&mut self) -> bool {
        // At the end it begins anew, however short ago the last jump was.
        self.side.jumped = None;
        self.for_all(|room, now| {
            let on = !room.stand.plays(now);
            room.play(on, now);
        })
    }

    pub(super) fn seek_together(&mut self, seconds: f64) -> bool {
        self.side.jumped = None;
        self.for_all(|room, now| room.jump((seconds * 1000.0) as i64, now))
    }

    pub(super) fn rate_together(&mut self, rate: f64) -> bool {
        self.for_all(|room, now| room.set_speed(rate, now))
    }

    fn for_all(&mut self, act: impl FnOnce(&mut crate::together::room::Room, u64)) -> bool {
        if !self.shares() {
            return false;
        }
        if let Some(room) = &self.side.room {
            act(&mut room.room(), room_clock());
        }
        self.keep_step();
        true
    }

    /// Whether the room plays, for the buttons.
    pub(super) fn plays_together(&self) -> Option<bool> {
        self.shares().then(|| self.side.room.as_ref().is_some_and(|r| r.room().stand.plays(room_clock())))
    }

    /// A file was put into the engine: the one of the room, or a new one for everybody.
    pub(super) fn loaded_together(&mut self, path: &str, play: bool) {
        crate::together::lock(&self.side.taken).take_if(|t| t.link != path);
        if self.side.room.is_none() {
            return;
        }
        (self.side.rate, self.side.jumped, self.side.broken) = (0.0, None, false);
        let room = self.side.room.as_ref().map(|r| r.room().stand.clone()).unwrap_or_default();
        if let Some(film) = self.side.taking.take() {
            self.side.opened = Some(Opened { id: film.id, path: path.to_owned(), fit: "" });
            (self.play_when_loaded, self.resumed) = (false, None);
            self.go_to = Some(room.place(room_clock()) as f64 / 1000.0).filter(|t| *t > 1.0);
            return;
        }
        // The same film in another quality.
        if let Some(opened) = self.side.opened.as_mut().filter(|o| links::is_link(path) && links::key(&o.path) == links::key(path)) {
            opened.path = path.to_owned();
            self.play_when_loaded = false;
            return;
        }
        self.side.opened = None;
        self.side.offer = Some((path.to_owned(), play));
        self.play_when_loaded = false;
    }

    /// When a film ends, the one who chose it goes on to the next. The others are asked then.
    pub(super) fn may_go_on(&self) -> bool {
        !self.shares() || self.side.room.as_ref().is_some_and(|r| {
            let room = r.room();
            room.stand.film.as_ref().is_some_and(|f| f.by == room.me)
        })
    }

    // --- Every frame ---

    pub(super) fn tick_together(&mut self, ctx: &egui::Context) {
        if !self.side.open {
            self.side.finder = None;
        }
        if self.side.room.is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(if self.shares() { 100 } else { 500 }));
        self.look_after_call();
        self.take_answers(ctx);
        self.offer_own(ctx);
        let Some(together) = &self.side.room else { return };
        let (stand, me) = { let room = together.room(); (room.stand.clone(), room.me.clone()) };
        let Some(film) = &stand.film else {
            return together.room().report("", "", false, "", -1, 0, room_clock());
        };
        let shared = self.shares();
        if !shared && let Some(giver) = &self.side.giver && giver.gives().is_some() {
            giver.set(None);
            together.room().give_at(None);
        }
        if !shared && self.side.opened.as_ref().is_some_and(|o| o.id != film.id) {
            // The others go on to another film.
            self.side.opened = None;
            if self.side.offer.is_none() && let Some(engine) = self.engine() {
                engine.pause();
            }
        }
        if !shared {
            let why = if self.side.declined.as_ref() == Some(&film.id) { "no" } else if self.side.looking.is_some() { "load" } else { "choose" };
            if film.by != me {
                self.look_for_copy(ctx, film);
            }
            if let Some(room) = &self.side.room {
                room.room().report("", "", true, why, -1, 0, room_clock());
            }
            return;
        }
        self.see_how_it_fits(ctx, film, &me);
        self.give(&film.id);
        let (waits, time) = self.engine().map_or((true, 0.0), |e| (e.waits(), e.time()));
        let failed = self.side.broken || matches!(self.message, Some((Status::Fail, _))) && !self.loaded;
        self.side.broken = failed;
        let late = failed || !self.loaded || waits;
        let why = if failed { "no" } else if !self.loaded { "load" } else if waits { "net" } else { "" };
        if self.side.got.0.is_none_or(|t| t.elapsed() > Duration::from_millis(700)) {
            let share = self.current().filter(|p| links::is_link(p)).and_then(links::coming).map(|c| (c.share * 100.0) as i32);
            self.side.got = (Some(Instant::now()), share.unwrap_or(-1));
        }
        let fit = self.side.opened.as_ref().map_or("", |o| o.fit);
        let length = self.engine().and_then(Engine::duration).filter(|_| self.loaded);
        if let Some(room) = &self.side.room {
            let (mut room, now) = (room.room(), room_clock());
            room.report(&film.id, fit, late, why, self.side.got.1, (time * 1000.0) as i64, now);
            if let Some(length) = length {
                room.set_length(length, now);
            }
        }
        self.keep_step();
    }

    /// Lets the others in the home get this film from here, if the user wants that.
    fn give(&mut self, film: &str) {
        if self.side.got.0.is_some_and(|t| t.elapsed() > Duration::from_millis(100)) {
            return;
        }
        let path = self.current().map(str::to_owned).unwrap_or_default();
        let may = self.may_give() && self.loaded && !self.is_taken(&path) && can_give(&path);
        let Some(room) = &self.side.room else { return };
        // The one who gives it may have another address by now.
        if let (Some(taken), Some((_, ways))) = (&*crate::together::lock(&self.side.taken), room.room().giver()) {
            *crate::together::lock(&taken.ways) = ways;
        }
        if may && self.side.giver.is_none() {
            self.side.giver = Giver::new(&room.room().secret, crate::places::is_apart()).ok();
        }
        let Some(giver) = &self.side.giver else { return };
        if giver.gives().as_deref() != may.then_some(film) {
            giver.set(may.then(|| (film.to_owned(), opener(&path))));
        }
        // The addresses of this computer change with its networks.
        room.room().give_at(may.then_some(giver.port));
    }

    /// Gets the film from somebody in the same home.
    fn take_from(&mut self, ctx: &egui::Context, film: &Film, ways: Vec<std::net::SocketAddr>) {
        let Some(secret) = self.side.room.as_ref().map(|r| r.room().secret.clone()) else { return };
        (self.message, self.side.declined) = (None, None);
        let (id, name, slot) = (film.id.clone(), film.name.clone(), self.side.taken.clone());
        self.side.looking = Some(Later::new(ctx, &film.id, move |stop| {
            let taken = Taken::new(&secret, &id, &name, ways)?;
            if stop.load(Relaxed) {
                return Err(String::new());
            }
            let link = taken.link.clone();
            *crate::together::lock(&slot) = Some(taken);
            Ok(link)
        }));
    }

    /// Brings this player to where the room is.
    fn keep_step(&mut self) {
        if !self.shares() || !self.loaded {
            return;
        }
        let Some(stand) = self.side.room.as_ref().map(|r| r.room().stand.clone()) else { return };
        let (place, runs) = (stand.place(room_clock()) as f64 / 1000.0, stand.runs());
        let Some(engine) = self.engine() else { return };
        let (end, time) = (engine.duration(), engine.time());
        let over = end.is_some_and(|e| place >= e - 0.3);
        let mut rate = stand.speed;
        let mut jumped = None;
        // A broadcast has no places. It only plays and stops.
        if end.is_some() && !engine.waits() && !(over && engine.ended()) {
            let ahead = time - place;
            let rested = self.side.jumped.is_none_or(|j| j.elapsed() > REST);
            let far = if runs { FAR } else { 0.25 };
            if ahead.abs() > far && (rested || self.side.jumped.is_none()) {
                engine.seek(place);
                jumped = Some(Instant::now());
            } else if runs && ahead.abs() > CLOSE {
                rate *= 1.0 - (ahead * 0.25).clamp(-0.05, 0.05);
            }
        }
        if engine.paused() == runs && !(over && engine.ended()) {
            if runs { engine.play() } else { engine.pause() }
        }
        // Small steps are not worth stretching the sound anew.
        let change = (rate - self.side.rate).abs() > 0.004 || rate == stand.speed && self.side.rate != rate;
        if change {
            engine.set_rate(rate);
        }
        self.side.rate = if change { rate } else { self.side.rate };
        self.side.jumped = jumped.or(self.side.jumped);
        self.rate = stand.speed;
    }

    /// What was looked up beside the window.
    fn take_answers(&mut self, ctx: &egui::Context) {
        if let Some(printing) = &self.side.printing
            && let answer @ (Ok(_) | Err(TryRecvError::Disconnected)) = printing.answer.try_recv()
        {
            let of = printing.of.clone();
            self.side.prints.insert(of, answer.ok().flatten().unwrap_or_default());
            self.side.printing = None;
        }
        if let Some(copy) = &self.side.copy
            && let answer @ (Ok(_) | Err(TryRecvError::Disconnected)) = copy.answer.try_recv()
        {
            self.side.found = Some((copy.of.clone(), answer.ok().flatten()));
            self.side.copy = None;
        }
        let Some(looking) = &self.side.looking else { return };
        let answer = match looking.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            other => other.unwrap_or_else(|_| Err(String::new())),
        };
        let of = looking.of.clone();
        self.side.looking = None;
        match answer {
            Ok(path) => {
                let film = self.side.room.as_ref().and_then(|r| r.room().stand.film.clone());
                if let Some(film) = film.filter(|f| f.id == of) {
                    self.take_film(ctx, film, path);
                }
            }
            Err(why) if why.is_empty() => {}
            Err(why) => self.message = Some((Status::Fail, why)),
        }
    }

    fn print_of(&mut self, ctx: &egui::Context, path: &str) -> Option<(u64, String)> {
        if links::is_link(path) {
            return Some(Default::default());
        }
        if let Some(known) = self.side.prints.get(path) {
            return Some(known.clone());
        }
        if self.side.printing.is_none() {
            let file = PathBuf::from(path);
            self.side.printing = Some(Later::new(ctx, path, move |_| print::of(&file).ok()));
        }
        None
    }

    /// Tells the others of a film that was opened here, once its length is known.
    fn offer_own(&mut self, ctx: &egui::Context) {
        let Some((path, play)) = self.side.offer.clone() else { return };
        // An address of this computer is of no use to the others.
        if self.current() != Some(&path) || self.is_taken(&path) {
            self.side.offer = None;
            return;
        }
        if !self.loaded {
            return;
        }
        let Some((size, print)) = self.print_of(ctx, &path) else { return };
        let kind = if links::is_torrent(&path) { Source::Torrent } else if links::is_web(&path) { Source::Web } else { Source::File };
        let link = match kind {
            Source::File => String::new(),
            Source::Web => to_share(&path),
            Source::Torrent => {
                let trackers = torrent::hash_in(&path).map(|h| torrent::shelf().trackers(&h)).unwrap_or_default();
                open_trackers(&trackers, crate::places::is_apart()).iter().fold(path.clone(), |link, t| format!("{link}&tr={}", links::encoded(t)))
            }
        };
        let (len, time) = self.engine().map_or((0.0, 0.0), |e| (e.duration().unwrap_or(0.0), e.time()));
        let film = Film { kind, name: self.title_of(&path), len, size, print, link, ..Default::default() };
        self.side.offer = None;
        let Some(room) = &self.side.room else { return };
        let mut room = room.room();
        room.offer(film, (time * 1000.0) as i64, play, room_clock());
        let id = room.stand.film.as_ref().map(|f| f.id.clone()).unwrap_or_default();
        drop(room);
        self.side.opened = Some(Opened { id, path, fit: "same" });
        self.resumed = None;
    }

    /// The same film may lie on this computer, among those that were played here.
    fn look_for_copy(&mut self, ctx: &egui::Context, film: &Film) {
        let known = self.side.found.as_ref().is_some_and(|f| f.0 == film.id) || self.side.copy.as_ref().is_some_and(|c| c.of == film.id);
        if known || film.kind != Source::File || film.print.is_empty() {
            return;
        }
        let paths = self.current().into_iter().chain(self.memory.recent().into_iter().filter(|s| s.size == film.size).map(|s| s.path.as_str()));
        let paths: Vec<PathBuf> = paths.filter(|p| !links::is_link(p)).take(20).map(PathBuf::from).collect();
        let (size, print) = (film.size, film.print.clone());
        self.side.copy = Some(Later::new(ctx, &film.id, move |_| {
            let same = |p: &PathBuf| std::fs::metadata(p).is_ok_and(|m| m.len() == size) && print::of(p).is_ok_and(|o| o.1 == print);
            paths.into_iter().find(same).map(|p| p.to_string_lossy().into_owned())
        }));
    }

    fn see_how_it_fits(&mut self, ctx: &egui::Context, film: &Film, me: &str) {
        let Some(opened) = self.side.opened.clone().filter(|o| o.fit.is_empty() && self.loaded) else { return };
        let length = by_length(self.engine().and_then(Engine::duration), film.len);
        let fit = match film.kind {
            _ if film.by == me || self.is_taken(&opened.path) => "same",
            Source::Torrent => "same",
            Source::Web => length,
            Source::File => match self.print_of(ctx, &opened.path) {
                None => return,
                Some((_, print)) if !film.print.is_empty() && print == film.print => "same",
                Some(_) => length,
            },
        };
        if let Some(opened) = &mut self.side.opened {
            opened.fit = fit;
        }
    }

    // --- The film of somebody else ---

    /// Plays what the user agreed to as the film of the room.
    fn take_film(&mut self, ctx: &egui::Context, film: Film, path: String) {
        self.enter(ctx);
        self.side.declined = None;
        // Its name is known before it is here.
        if links::is_web(&path) && !film.name.is_empty() {
            self.tags.entry(path.clone()).or_insert_with(|| Tags { title: Some(film.name.clone()), ..Default::default() });
        }
        if links::is_link(&path) {
            links::go_on(&links::id_of(&path));
        }
        self.side.taking = Some(film);
        self.play_list(ctx, vec![path], 0);
        // A window that may not play links does not take it.
        self.side.taking = None;
    }

    /// The user agreed to open the link or torrent of a friend.
    fn open_theirs(&mut self, ctx: &egui::Context, film: Film) {
        self.message = None;
        match film.kind {
            Source::File => {}
            Source::Web => match links::read(&film.link) {
                Some(links::Link::Web(url)) => {
                    let path = sites::to_play(&url, false);
                    self.take_film(ctx, film, path);
                }
                _ => self.message = Some((Status::Warn, "This link cannot be played here.".into())),
            },
            Source::Torrent => {
                let link = film.link.clone();
                self.enter(ctx);
                self.side.declined = None;
                self.side.looking = Some(Later::new(ctx, &film.id, move |stop| {
                    let kept = torrent::shelf().find(&link, stop)?;
                    let trackers: Vec<String> = link.split('&').filter_map(|p| p.strip_prefix("tr=")).map(links::decoded).collect();
                    torrent::shelf().add_trackers(&kept.hash, &open_trackers(&trackers, crate::places::is_apart()));
                    let i = index_in(&link);
                    let plays = kept.parts.get(i).is_some_and(|p| Kind::Video.plays(&p.path.to_string_lossy()));
                    if plays { Ok(kept.link(i)) } else { Err("The film is not in this torrent.".into()) }
                }));
            }
        }
    }

    // --- The panel ---

    pub(super) fn show_side_button(&mut self, ui: &mut Ui) {
        let hint = if self.in_room() { "Watch together: you are in a room (W)" } else { "Watch together (W)" };
        let response = icon_button(ui, PEOPLE, hint, self.side.open || self.in_room());
        let unread = self.unread();
        if unread > 0 {
            let at = response.rect.right_top() + vec2(-8.0, 9.0);
            ui.painter().circle_filled(at, 8.0, ui::c().accent);
            ui::centered(ui, at, &unread.min(9).to_string(), 10.5, true, ui::c().on_accent);
        }
        if response.clicked() {
            self.toggle_side();
        }
    }

    pub(super) fn toggle_side(&mut self) {
        self.side.open = !self.side.open;
        self.drawer &= !self.side.open;
        self.side.write = self.side.open && self.in_room();
    }

    fn unread(&self) -> usize {
        let Some(room) = self.side.room.as_ref().filter(|_| !self.side.open) else { return 0 };
        let room = room.room();
        room.lines().iter().filter(|l| !l.did && l.by != room.me && l.at > self.side.seen).count() + room.door.guests().len()
    }

    pub(super) fn show_side(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        ui.painter().rect_filled(rect, 0.0, p.ground);
        let edge = if rtl() { rect.right() } else { rect.left() };
        ui.painter().vline(edge, rect.y_range(), egui::Stroke::new(1.0, p.line));
        let inner = rect.shrink2(vec2(16.0, 10.0));
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 40.0));
        line(ui, ui::part(head, 0.0, head.width() - 90.0).with_min_y(head.top() + 8.0), &Words::ours("Watch together"), 16.0, true, p.ink);
        within(ui, head, ui::from_far(), |ui| {
            if icon_button(ui, glyph::CLOSE, "Close (W)", false).clicked() {
                self.side.open = false;
            }
            if self.in_room() && icon_button(ui, LEAVE, "Leave the room", false).clicked() {
                self.leave_room();
            }
        });
        let body = inner.with_min_y(head.bottom() + 4.0);
        let ctx = ui.ctx().clone();
        within(ui, body, ui::column(), |ui| {
            ui.set_clip_rect(rect);
            ui::color_fields(ui);
            if self.in_room() { self.show_room(ui, &ctx, body) } else { self.show_door(ui, &ctx) }
        });
    }

    /// Before there is a room: open one, or join one.
    fn show_door(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let p = ui::c();
        egui::ScrollArea::vertical().id_salt("door").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui::paragraph(ui, "Watch the same film with friends in the same network, such as your Wi-Fi, each on a device of their own. Playing, pausing and jumping go to everyone, and you can chat.");
            ui.add_space(8.0);
            ui::text(ui, "Your name", 13.0, true, p.ink);
            let mut name = self.name().clone();
            if field(ui, &mut name, "How your friends see you").changed() {
                *self.name() = name.chars().take(40).collect();
            }
            // A link that was clicked comes first, as that is what the user is here for.
            let invited = !self.side.link.is_empty();
            ui.add_space(10.0);
            if !invited {
                card(ui, |ui| {
                    ui::text(ui, "New room", 14.0, true, p.ink);
                    ui::text(ui, "You get a link to send to your friends. The film that is open here is suggested to them.", 13.0, false, p.muted);
                    ui.add_space(4.0);
                    if ui::primary(ui, "Open a room").clicked() {
                        self.enter_room(ctx, None, Vec::new());
                    }
                });
            }
            if !invited {
                self.show_near(ui, ctx);
            }
            card(ui, |ui| {
                ui::text(ui, "Join a room", 14.0, true, p.ink);
                ui::text(ui, "Paste the link that a friend sent you.", 13.0, false, p.muted);
                ui.add_space(2.0);
                let mut link = std::mem::take(&mut self.side.link);
                let typed = field(ui, &mut link, "watchtogether://join/…");
                if typed.changed() {
                    self.side.note = None;
                }
                self.side.link = link;
                let enter = typed.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if let Some(note) = self.side.note {
                    ui::text(ui, note, 13.0, false, p.fail);
                }
                ui.add_space(4.0);
                let pressed = if invited { ui::primary(ui, "Join") } else { ui::secondary(ui, "Join") }.clicked();
                if pressed || enter && invited {
                    match Secret::read(&self.side.link) {
                        Some(Ok(secret)) => self.enter_room(ctx, Some(secret), Secret::near(&self.side.link)),
                        Some(Err(why)) => self.side.note = Some(why),
                        None => self.side.note = Some("This is not a room link. It begins with watchtogether:"),
                    }
                }
            });
            ui.add_space(4.0);
            ui::text(ui, "Only people in the same network who have the link, or whom you let in, can join. What goes between you is encrypted.", 12.5, false, p.muted);
        });
    }

    /// Rooms that others at home show, and how it goes with the one that was asked.
    fn show_near(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let p = ui::c();
        let finder = self.side.finder.get_or_insert_with(|| {
            let wake = ctx.clone();
            Finder::new(crate::places::is_apart(), move || wake.request_repaint())
        });
        let (rooms, asking) = (finder.rooms(), finder.asking());
        if let Some((_, Asking::Yes(secret, at))) = asking {
            return self.enter_room(ctx, Some(secret), vec![at]);
        }
        let name = tidy(self.name(), 40);
        let name = if name.is_empty() { tr("Guest") } else { name };
        let Some(finder) = &self.side.finder else { return };
        card(ui, |ui| {
            ui::text(ui, "Rooms at home", 14.0, true, p.ink);
            if let Some((of, state)) = &asking {
                match state {
                    Asking::No => ui::text(ui, "They did not let you in.", 13.0, false, p.fail),
                    Asking::Lost => ui::text(ui, "Nobody answers. Try again.", 13.0, false, p.fail),
                    _ => ui::text(ui, &tr("Asking {}…").replace("{}", &whole(of)), 13.0, false, p.ink),
                };
                if let Asking::Waits(code) = state {
                    ui::text(ui, &tr("They see this number too: {}").replace("{}", &whole(&format!("{code:04}"))), 13.0, true, p.ink);
                }
                ui.add_space(2.0);
                if ui::secondary(ui, if matches!(state, Asking::No | Asking::Lost) { "Close" } else { "Cancel" }).clicked() {
                    finder.cancel();
                }
                return;
            }
            if rooms.is_empty() {
                ui::text(ui, "When a friend in the same network lets their room be found, it appears here.", 13.0, false, p.muted);
            }
            for near in &rooms {
                ui.horizontal(|ui| {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width() - 96.0, 34.0), Sense::hover());
                    line(ui, row.with_min_y(row.top() + 7.0), &Words::Ours(tr("Room of {}").replace("{}", &whole(&near.name))), 13.5, false, p.ink);
                    ui.with_layout(ui::from_far(), |ui| {
                        if ui::primary(ui, "Join").clicked() {
                            finder.ask(near, &name);
                        }
                    });
                });
            }
        });
    }

    /// Whoever found the room and wants to come in.
    fn show_guests(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let guests = self.side.room.as_ref().map(|r| r.room().door.guests()).unwrap_or_default();
        for guest in guests {
            card(ui, |ui| {
                ui::text(ui, &tr("{} wants to join").replace("{}", &whole(&guest.name)), 14.0, true, p.ink);
                ui::text(ui, &tr("Their device shows the number {}. Let them in only if it is the same.").replace("{}", &whole(&format!("{:04}", guest.code))), 13.0, false, p.muted);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let yes = ui::primary(ui, "Let them in").clicked();
                    if yes || ui::secondary(ui, "No").clicked() {
                        self.with_room(|r, now| r.door.answer(&guest.id, yes, now));
                    }
                });
            });
        }
    }

    fn show_room(&mut self, ui: &mut Ui, ctx: &egui::Context, body: Rect) {
        let p = ui::c();
        let Some(together) = &self.side.room else { return };
        let (stand, people, lines, me, link, full, old) = {
            let room = together.room();
            (room.stand.clone(), room.people(), room.lines().to_vec(), room.me.clone(), room.link(), room.full, room.other_version)
        };
        let (search, since) = (together.search(), together.since);
        if self.side.open {
            self.side.seen = room_clock();
        }
        ui.spacing_mut().item_spacing.y = 8.0;
        self.show_guests(ui);
        // The link, large as long as nobody is here.
        let alone = people.len() == 1;
        let copied = self.side.copied.is_some_and(|c| c.elapsed() < Duration::from_secs(3));
        let mut copy = false;
        if alone {
            card(ui, |ui| {
                ui::text(ui, "Send this link to your friends", 14.0, true, p.ink);
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                line(ui, row, &Words::Name(link.clone()), 12.5, false, p.muted);
                ui.horizontal(|ui| {
                    copy = ui::primary(ui, if copied { "Copied" } else { "Copy the link" }).clicked();
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let (spot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    ui::spinner_at(ui, spot.center(), 14.0);
                    ui::text(ui, "Waiting for your friends…", 13.0, false, p.ink);
                });
                let late = since.elapsed() > Duration::from_secs(60);
                if full {
                    ui::text(ui, "This room is full. Eight people can be in it.", 13.0, false, p.fail);
                } else if old {
                    ui::text(ui, "Somebody has another version. Everyone should update to the newest one.", 13.0, false, p.fail);
                } else if search.none {
                    ui::text(ui, "There is no network, or something blocks this program.", 13.0, false, p.fail);
                } else if INTERNET && search.strict {
                    ui::text(ui, "Your router or VPN makes direct connections hard. If nobody appears, try another network, such as a phone's hotspot.", 12.5, false, p.muted);
                } else if INTERNET && late && !search.left {
                    ui::text(ui, "The public network cannot be reached from here. Only people in the same home can join.", 12.5, false, p.muted);
                } else if late {
                    ui::text(ui, "Nobody was found yet. Look whether you are all in the same network, and whether a firewall or a VPN is in the way.", 12.5, false, p.muted);
                } else {
                    ui::text(ui, "Everyone has to be in the same network, such as the same Wi-Fi. Keep this open.", 12.5, false, p.muted);
                }
            });
        }
        self.show_people(ui, &people, &stand, if body.height() < 520.0 { 84.0 } else { 168.0 });
        self.show_faces_in_panel(ui);
        if !alone {
            ui.horizontal(|ui| {
                copy = ui::quiet(ui, Some(COPY), if copied { "Copied" } else { "Copy the link" }, "Copy the link of this room").clicked();
                ui.with_layout(ui::from_far(), |ui| {
                    let mut wait = stand.wait;
                    if fluent::switch(ui, &mut wait, "Wait for everyone") {
                        self.with_room(|r, now| r.set_wait(wait, now));
                    }
                    ui::tip(ui::text(ui, "Wait for everyone", 13.0, false, p.ink), "When someone's download is behind, the film waits for them.");
                });
            });
        }
        ui.horizontal(|ui| {
            ui.with_layout(ui::from_far(), |ui| {
                let mut shown = self.is_shown();
                if fluent::switch(ui, &mut shown, "Others at home can find this room") {
                    self.show_room_at_home(shown);
                }
                ui::tip(ui::text(ui, "Others at home can find this room", 13.0, false, p.ink), "Devices in the same network see your name and can ask to join. You decide about each of them.");
            });
        });
        if copy {
            win::copy_text(&link);
            self.side.copied = Some(Instant::now());
        }
        if copied || copy {
            ctx.request_repaint_after(Duration::from_secs(3));
        }
        self.show_offer(ui, ctx, &stand, &me);
        self.show_waiting(ui, &stand, &me);

        // The chat takes what is left, with its field at the bottom.
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - 38.0), body.max);
        let top = ui.min_rect().bottom() + 6.0;
        ui.painter().hline(body.x_range(), top, egui::Stroke::new(1.0, p.line));
        let chat = Rect::from_min_max(pos2(body.left(), top + 2.0), pos2(body.right(), foot.top() - 8.0));
        within(ui, chat, ui::column(), |ui| {
            ui.set_clip_rect(chat);
            show_lines(ui, &lines, &me);
        });
        let mut send = false;
        ui::need(ctx, &self.side.typed);
        within(ui, foot, ui::from_far(), |ui| {
            send = icon_button(ui, SEND, "Send (Enter)", false).clicked();
            let field = TextEdit::singleline(&mut self.side.typed)
                .hint_text(tr("Write a message"))
                .char_limit(1000)
                .align(Align2([ui::near(), Align::Center]))
                .margin(Margin::symmetric(12, 8))
                .desired_width(f32::INFINITY);
            let response = ui.add(field);
            if std::mem::take(&mut self.side.write) {
                response.request_focus();
            }
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                send = true;
                response.request_focus();
            }
        });
        if send && !self.side.typed.trim().is_empty() {
            let text = std::mem::take(&mut self.side.typed);
            self.with_room(|r, now| r.write(&text, now));
        }
    }

    fn with_room(&self, act: impl FnOnce(&mut crate::together::room::Room, u64)) {
        if let Some(room) = &self.side.room {
            act(&mut room.room(), room_clock());
        }
    }

    pub(super) fn room_people(&self) -> Option<Vec<Person>> {
        self.side.room.as_ref().map(|r| r.room().people())
    }

    fn show_people(&self, ui: &mut Ui, people: &[Person], stand: &Stand, most: f32) {
        let p = ui::c();
        // With many, the chat keeps its room.
        let high = (people.len() as f32 * 42.0).min(most);
        egui::ScrollArea::vertical().id_salt("people").max_height(high).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for person in people {
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                face(ui, ui::part(row, 0.0, 30.0).center(), 15.0, person);
                let name = if person.me { Words::Ours(format!("{} (you)", whole(&person.here.name))) } else { Words::Name(person.here.name.clone()) };
                let (status, text) = state_of(person, stand);
                let words = ui::part(row, 42.0, row.width() - 72.0);
                line(ui, words.with_min_y(row.top() + 3.0), &name, 13.5, true, p.ink);
                line(ui, words.with_min_y(row.top() + 21.0), &Words::Ours(text.clone()), 12.0, false, p.muted);
                ui::paint_mark(ui, ui::part(row, row.width() - 22.0, 18.0).center(), status);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {}", person.here.name, tr(&text))));
            }
        });
    }

    /// The film that a friend opened, until this player has it too.
    fn show_offer(&mut self, ui: &mut Ui, ctx: &egui::Context, stand: &Stand, me: &str) {
        let p = ui::c();
        let Some(film) = stand.film.clone() else {
            card(ui, |ui| {
                ui::text(ui, "Choose a film", 14.0, true, p.ink);
                ui::text(ui, "Open a file, link or torrent in the player. Everyone here is asked to open it too.", 13.0, false, p.muted);
                if ui::secondary(ui, "Open files").clicked() {
                    self.ask_for_files(ctx);
                }
            });
            return;
        };
        if self.shares() {
            if let Some("other") = self.side.opened.as_ref().map(|o| o.fit) {
                ui::notice(ui, Status::Warn, "Your copy has another length than your friend's. The pictures may not match.");
            }
            let path = self.current().map(str::to_owned).unwrap_or_default();
            if !self.is_taken(&path) && can_give(&path) {
                ui.horizontal(|ui| {
                    ui.with_layout(ui::from_far(), |ui| {
                        let mut give = self.may_give();
                        if fluent::switch(ui, &mut give, "Send it to devices at home") {
                            self.side.give = Some(give);
                            self.side.got.0 = None;
                            self.keep();
                        }
                        ui::tip(ui::text(ui, "Send it to devices at home", 13.0, false, p.ink), "People of this room who are in the same home can get the film from this computer, without a copy of their own and without the internet.");
                    });
                });
            }
            return;
        }
        let by = self.side.room.as_ref().map(|r| r.room().name_of(&film.by)).unwrap_or_default();
        if self.side.looking.is_some() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (spot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    ui::spinner_at(ui, spot.center(), 16.0);
                    ui::text(ui, if film.kind == Source::Torrent && self.side.asks != film.id { "Looking for the torrent…" } else { "Asking the other device…" }, 13.5, false, p.ink);
                    if ui::quiet(ui, None, "Cancel", "").clicked() {
                        self.side.looking = None;
                    }
                });
            });
            return;
        }
        let declined = self.side.declined.as_ref() == Some(&film.id);
        card(ui, |ui| {
            let title = if film.by == me { "The film of this room".to_owned() } else { format!("{} wants to watch", whole(&by)) };
            ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui::glyph(ui, spot.center(), if film.kind == Source::File { FILM } else { glyph::LINK }, 15.0, p.accent);
                ui::text(ui, &title, 13.0, false, p.muted);
            });
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            line(ui, row, &Words::Name(film.name.clone()), 14.0, true, p.ink);
            let length = if film.len > 0.0 { clock(film.len) } else { String::new() };
            if !length.is_empty() {
                ui::text(ui, &length, 12.5, false, p.muted);
            }
            if declined {
                if ui::secondary(ui, "Watch it after all").clicked() {
                    self.side.declined = None;
                }
                return;
            }
            let mut yes = false;
            let giver = self.side.room.as_ref().and_then(|r| {
                let room = r.room();
                room.giver().map(|(id, ways)| (room.name_of(&id), ways))
            });
            let near = self.side.room.as_ref().is_some_and(|r| r.room().is_near(&film.by));
            let mut get = false;
            match film.kind {
                Source::File => {
                    let own = self.side.found.as_ref().filter(|f| f.0 == film.id).and_then(|f| f.1.clone());
                    match &own {
                        Some(path) => {
                            ui::text(ui, "You have the same film:", 13.0, false, p.ink);
                            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                            line(ui, row, &Words::Name(path.clone()), 12.0, false, p.muted);
                        }
                        None if giver.is_some() => sent_at_home(ui),
                        None => {
                            ui::text(ui, "It is a file on your friend's computer. Choose your own copy of it.", 13.0, false, p.ink);
                            if near {
                                ui::text(ui, "Without a copy: your friend can turn on “Send it to devices at home”. Then you get it from there.", 12.5, false, p.muted);
                            }
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if let Some(path) = own {
                            if ui::primary(ui, "Play mine").clicked() {
                                self.take_film(ctx, film.clone(), path);
                            }
                            if ui::secondary(ui, "Another file").clicked() {
                                self.choose_copy(ctx, &film);
                            }
                        } else if let Some((name, ways)) = &giver {
                            if ui::primary(ui, &format!("Get it from {}", whole(name))).clicked() {
                                self.side.asks = film.id.clone();
                                self.take_from(ctx, &film, ways.clone());
                            }
                            if ui::secondary(ui, "Choose my copy").clicked() {
                                self.choose_copy(ctx, &film);
                            }
                        } else if ui::primary(ui, "Choose my copy").clicked() {
                            self.choose_copy(ctx, &film);
                        }
                        self.not_now(ui, &film);
                    });
                    return;
                }
                _ if giver.is_some() => sent_at_home(ui),
                Source::Web => {
                    ui::text(ui, "Your computer opens this address:", 13.0, false, p.ink);
                    address(ui, &film.link);
                    if !is_outside(host_of(&film.link)) {
                        ui::notice(ui, Status::Warn, "This address is inside your own network. Open it only if you know what it is.");
                    }
                }
                Source::Torrent => {
                    ui::text(ui, "You download the torrent while you watch. Others who share it can see your internet address.", 13.0, false, p.ink);
                }
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let open = if film.kind == Source::Web { "Open the link" } else { "Open the torrent" };
                if let Some((name, _)) = &giver {
                    get = ui::primary(ui, &format!("Get it from {}", whole(name))).clicked();
                    yes = ui::secondary(ui, open).clicked();
                } else {
                    yes = ui::primary(ui, open).clicked();
                }
                self.not_now(ui, &film);
            });
            if let Some((_, ways)) = giver.filter(|_| get) {
                self.side.asks = film.id.clone();
                self.take_from(ctx, &film, ways);
            }
            if yes {
                self.side.asks.clear();
                self.open_theirs(ctx, film.clone());
            }
        });
    }

    fn not_now(&mut self, ui: &mut Ui, film: &Film) {
        if ui::quiet(ui, None, "Not now", "").clicked() {
            self.side.declined = Some(film.id.clone());
        }
    }

    fn choose_copy(&mut self, ctx: &egui::Context, film: &Film) {
        if let Some(path) = win::open_files("Choose your copy of the film", &filters(Kind::Video), false).pop() {
            self.take_film(ctx, film.clone(), path);
        }
    }

    /// Who the film waits for, in words. `None` when it does not wait.
    fn waited_for(&self, stand: &Stand, me: &str) -> Option<String> {
        if stand.hold.is_empty() || !stand.play {
            return None;
        }
        let room = self.side.room.as_ref()?.room();
        let names: Vec<String> = stand.hold.iter().filter(|h| *h != me).map(|h| room.name_of(h)).filter(|n| !n.is_empty()).collect();
        Some(match &names[..] {
            [] => "Everyone waits for you".into(),
            [one] => format!("Waiting for {}", whole(one)),
            [one, two] => format!("Waiting for {} and {}", whole(one), whole(two)),
            more => format!("Waiting for {} people", more.len()),
        })
    }

    fn show_waiting(&mut self, ui: &mut Ui, stand: &Stand, me: &str) {
        let Some(text) = self.waited_for(stand, me) else { return };
        let p = ui::c();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui::glyph(ui, spot.center(), CLOCK, 15.0, p.warn);
                ui::text(ui, &text, 13.5, true, p.ink);
            });
            if stand.hold.iter().any(|h| h != me) && ui::secondary(ui, "Go on without them").clicked() {
                self.with_room(|r, now| r.go_on_without(now));
            }
        });
    }

    /// Over the film while the panel is closed: who it waits for, a film to open, and the last words.
    pub(super) fn show_over_film(&mut self, ui: &mut Ui, screen: Rect, bottom: f32) {
        let Some(room) = self.side.room.as_ref().filter(|_| !self.side.open) else { return };
        let (stand, me, now) = { let room = room.room(); (room.stand.clone(), room.me.clone(), room_clock()) };
        let last: Vec<Line> = {
            let room = room.room();
            let fresh = |l: &&Line| !l.did && l.by != me && now < l.at + SHOWN && l.at > self.side.seen;
            room.lines().iter().rev().filter(fresh).take(3).cloned().collect()
        };
        let guest = room.room().door.guests().into_iter().next();
        let asked = guest.is_some() || stand.film.as_ref().is_some_and(|f| f.by != me && self.side.declined.as_ref() != Some(&f.id)) && !self.shares();
        if asked || self.waited_for(&stand, &me).is_some() {
            let text = if let Some(guest) = &guest { tr("{} wants to join").replace("{}", &whole(&guest.name)) } else if asked { "A friend chose a film".to_owned() } else { self.waited_for(&stand, &me).unwrap_or_default() };
            let card = Rect::from_center_size(pos2(screen.center().x, screen.top() + 96.0), vec2(360.0_f32.min(screen.width() - 24.0), 92.0));
            ui.painter().rect(card, fluent::ROUND, Color32::from_rgba_unmultiplied(0x1C, 0x1C, 0x1C, 242), egui::Stroke::new(1.0, Color32::from_white_alpha(30)), egui::StrokeKind::Inside);
            ui::centered(ui, card.center() - vec2(0.0, 24.0), &text, 15.0, true, Color32::WHITE);
            let others = stand.hold.iter().any(|h| *h != me);
            fluent::middle(ui, "waiting", card.center() + vec2(0.0, 16.0), 34.0, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if asked {
                    if ui::primary(ui, "Show it").clicked() {
                        (self.side.open, self.drawer) = (true, false);
                    }
                } else if others && ui::secondary(ui, "Go on without them").clicked() {
                    self.with_room(|r, now| r.go_on_without(now));
                }
            });
        }
        let mut at = bottom;
        for l in &last {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            let left = (l.at + SHOWN).saturating_sub(now) as f32;
            let strength = (left / 400.0).min(1.0) * ((now - l.at) as f32 / 150.0).min(1.0);
            let ink = |c: Color32| c.gamma_multiply(strength);
            let name = fluent::fitted(ui, &Words::Name(l.name.clone()), 12.0, true, ink(Color32::from_gray(205)), 300.0);
            let short: String = if l.text.chars().count() > 160 { l.text.chars().take(159).chain(['…']).collect() } else { l.text.clone() };
            let text = ui::own_way_galley(ui, &short, 14.0, false, ink(Color32::WHITE), 380.0_f32.min(screen.width() - 80.0));
            let size = vec2(name.0.size().x.max(text.0.size().x) + 24.0, name.0.size().y + text.0.size().y + 14.0);
            at -= size.y + 6.0;
            let bubble = ui::part(Rect::from_min_size(pos2(screen.left(), at), vec2(screen.width(), size.y)), 20.0, size.x);
            ui.painter().rect_filled(bubble, 10.0, Color32::from_black_alpha((185.0 * strength) as u8));
            let inside = bubble.shrink2(vec2(12.0, 6.0));
            let place = |g: &Arc<egui::Galley>, y: f32| Rect::from_min_size(ui::part(inside, 0.0, g.size().x).min + vec2(0.0, y), g.size());
            let (first, second) = (place(&name.0, 0.0), place(&text.0, name.0.size().y + 1.0));
            ui::draw_as_is(ui, first, name);
            ui::draw_as_is(ui, second, text);
        }
    }

    /// For the picture tour: the door, a room, and then made-up friends, over a film of `TOOLBOX_MEDIA`.
    pub fn tour_room(&mut self, ctx: &egui::Context) {
        (self.side.open, self.drawer) = (true, false);
        match self.toured {
            0 => *self.name() = "Mina".into(),
            1 => {
                self.enter_room(ctx, None, Vec::new());
                self.with_room(|r, now| r.door.make_up(now));
            }
            2 => {
                if let Ok(folder) = std::env::var("TOOLBOX_MEDIA") {
                    self.open_paths(ctx, &[folder]);
                    self.side.offer = None;
                }
                self.with_room(|r, now| {
                    r.door.answer("guest", false, now);
                    r.make_up(2, now);
                });
            }
            step => {
                self.with_room(|r, now| r.make_up(step, now));
                if let Some(call) = &self.side.faces.call {
                    call.make_up();
                }
                self.side.faces.for_tour(step);
                self.side.opened = self.current().map(|c| Opened { id: "0000000a".into(), path: c.to_owned(), fit: "same" });
                self.side.open = step % 4 == 3;
                self.side.seen = 0;
            }
        }
        self.toured += 1;
    }

    // --- Tests with two copies of the program ---

    /// With `TOOLBOX_ROOM`, a copy that runs apart does what stands in its file `do.txt`, one thing in each line, and
    /// writes what it sees to `room.json`. So two copies can be tried without pressing a key.
    pub(super) fn follow_script(&mut self, ctx: &egui::Context) {
        if self.kind != Kind::Video || !crate::places::is_apart() || std::env::var_os("TOOLBOX_ROOM").is_none() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        let file = crate::places::data().join("do.txt");
        if let Ok(text) = std::fs::read_to_string(&file) {
            let _ = std::fs::remove_file(&file);
            for order in text.lines() {
                let (word, rest) = order.split_once(' ').unwrap_or((order, ""));
                let film = self.side.room.as_ref().and_then(|r| r.room().stand.film.clone());
                match word {
                    "name" => *self.name() = rest.to_owned(),
                    "room" => self.enter_room(ctx, None, Vec::new()),
                    "join" => self.enter_room(ctx, Secret::read(rest).and_then(Result::ok), Secret::near(rest)),
                    "leave" => self.leave_room(),
                    "open" => self.open_paths(ctx, &[rest.to_owned()]),
                    "toggle" => self.toggle(),
                    "jump" => self.seek(rest.parse().unwrap_or(0.0)),
                    "speed" => self.set_rate(rest.parse().unwrap_or(1.0)),
                    "say" => self.with_room(|r, now| r.write(rest, now)),
                    // A made-up camera and voice. The real ones are never turned on by a script.
                    "mic" | "cam" => {
                        if let Some(call) = &mut self.side.faces.call {
                            if word == "mic" { call.set_mic(rest == "on", true) } else { call.set_cam(rest == "on", true) }
                        }
                    }
                    "without" => self.with_room(|r, now| r.go_on_without(now)),
                    "give" => (self.side.give, self.side.got.0) = (Some(rest == "on"), None),
                    "get" => {
                        let ways = self.side.room.as_ref().and_then(|r| r.room().giver()).map(|g| g.1);
                        if let (Some(film), Some(ways)) = (film, ways) {
                            self.take_from(ctx, &film, ways);
                        }
                    }
                    "shown" => self.show_room_at_home(rest == "on"),
                    // As a press on the first room at home, and on "Let them in".
                    "ask" => {
                        let name = self.name().clone();
                        self.side.open = true;
                        if let Some(finder) = &self.side.finder && let Some(near) = finder.rooms().first() {
                            finder.ask(near, &name);
                        }
                    }
                    "let" => self.with_room(|r, now| r.door.guests().iter().for_each(|g| r.door.answer(&g.id, rest == "in", now))),
                    "yes" => film.into_iter().for_each(|f| self.open_theirs(ctx, f)),
                    "mine" => film.into_iter().for_each(|f| self.take_film(ctx, f, rest.to_owned())),
                    _ => {}
                }
            }
        }
        let room = self.side.room.as_ref().map(|r| {
            let r = r.room();
            let people: Vec<_> = r.people().into_iter().map(|p| serde_json::json!({"name": p.here.name, "fit": p.here.fit, "late": p.here.late, "give": p.here.give, "why": p.here.why, "trip": p.trip})).collect();
            let lines: Vec<_> = r.lines().iter().map(|l| format!("{}: {}", l.name, l.text)).collect();
            serde_json::json!({"link": r.link(), "people": people, "lines": lines, "guests": r.door.guests().iter().map(|g| (g.name.clone(), g.code)).collect::<Vec<_>>(), "stand": r.stand, "place": r.stand.place(room_clock())})
        });
        let faces: Vec<_> = self.side.faces.call.iter().flat_map(|c| self.room_people().unwrap_or_default().into_iter().map(|p| (c.face(&p.id), p))).map(|(f, p)| serde_json::json!({"name": p.here.name, "picture": f.picture.as_ref().map(|i| (i.0, i.1.resolution())), "speaks": f.speaks()})).collect();
        let engine = self.engine().map(|e| serde_json::json!({"time": e.time(), "paused": e.paused(), "waits": e.waits(), "length": e.duration()}));
        let view = crate::downloads::manager().view();
        let downloads: Vec<_> = view.rows.iter().map(|r| serde_json::json!({"state": format!("{:?}", r.state), "share": r.share, "have": r.have, "size": r.size, "stream": r.stream})).collect();
        let copy = self.side.found.as_ref().and_then(|f| f.1.clone());
        let seen = serde_json::json!({"room": room, "faces": faces, "engine": engine, "shares": self.shares(), "current": self.current(), "copy": copy, "arrival": self.arrival.1, "downloads": downloads, "near": self.side.finder.as_ref().map(|f| f.rooms().iter().map(|r| r.name.clone()).collect::<Vec<_>>()), "asking": self.side.finder.as_ref().and_then(Finder::asking).map(|a| format!("{:?}", a.1)), "message": self.message.as_ref().map(|m| &m.1), "at": memory::now()});
        let to = crate::places::data().join("room.json");
        let _ = std::fs::write(to.with_extension("new"), seen.to_string()).and_then(|()| std::fs::rename(to.with_extension("new"), &to));
    }
}

fn field(ui: &mut Ui, text: &mut String, hint: &str) -> egui::Response {
    let field = TextEdit::singleline(text)
        .hint_text(tr(hint))
        .align(Align2([ui::near(), Align::Center]))
        .margin(Margin::symmetric(10, 7))
        .desired_width(f32::INFINITY);
    ui.add(field)
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let p = ui::c();
    let frame = egui::Frame::new().fill(p.card).stroke(egui::Stroke::new(1.0, fluent::edge(0.0))).corner_radius(fluent::ROUND).inner_margin(Margin::symmetric(14, 12));
    frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.with_layout(ui::column(), add);
    });
}

fn sent_at_home(ui: &mut Ui) {
    ui::text(ui, "It comes to you inside your home network, without using the internet.", 13.0, false, ui::c().ink);
}

/// All of an address, in as many lines as it needs up to three.
fn address(ui: &mut Ui, link: &str) {
    let short: String = if link.chars().count() > 160 { link.chars().take(159).chain(['…']).collect() } else { link.to_owned() };
    let galley = ui.painter().layout(short, egui::FontId::monospace(12.0), ui::c().accent, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, ui::c().ink);
    response.on_hover_text(link);
}

fn color_of(id: &str) -> Color32 {
    let sum = id.bytes().fold(0usize, |s, b| s * 31 % 9973 + b as usize);
    COLORS[sum % COLORS.len()]
}

/// The first letter of a name on a colour of its own.
pub(super) fn face(ui: &Ui, at: egui::Pos2, radius: f32, person: &Person) {
    ui.painter().circle_filled(at, radius, color_of(&person.id));
    let letter: String = person.here.name.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().collect());
    let galley = ui::as_is_galley(ui, &letter, radius * 0.95, true, Color32::WHITE, f32::INFINITY);
    ui::draw_as_is(ui, Rect::from_center_size(at, galley.0.size()), galley);
}

/// How somebody is doing: a mark and words, so that colour alone never tells it.
fn state_of(person: &Person, stand: &Stand) -> (ui::Mark, String) {
    use ui::Mark;
    let here = &person.here;
    let Some(film) = &stand.film else { return (Mark::Status(Status::Pass), "Here".into()) };
    let percent = |text: &str| if here.got >= 0 { format!("{text}, {}% downloaded", here.got) } else { text.to_owned() };
    if here.film != film.id {
        return match here.why.as_str() {
            "no" => (Mark::Status(Status::Skipped), "Does not watch this film".into()),
            "load" => (Mark::Running, "Opens the film".into()),
            _ => (Mark::Waiting, "Has not opened the film yet".into()),
        };
    }
    match (here.late, here.why.as_str(), here.fit.as_str()) {
        (true, "no", _) => (Mark::Status(Status::Fail), "Cannot play the film".into()),
        (true, "load", _) => (Mark::Running, percent("Opens the film")),
        (true, ..) if stand.skip.contains(&person.id) => (Mark::Running, percent("Catches up")),
        (true, ..) => (Mark::Running, percent("Download is behind")),
        (false, _, "other") => (Mark::Status(Status::Warn), "Has another version of the film".into()),
        (false, ..) if here.got >= 100 || here.got < 0 => (Mark::Status(Status::Pass), "Ready".into()),
        (false, ..) => (Mark::Status(Status::Pass), percent("Ready")),
    }
}

/// What somebody did, between the lines of the chat.
fn deed(line: &Line, me: &str) -> String {
    let name = whole(&line.name);
    let own = line.by == me;
    match (line.text.as_str(), own) {
        ("play", true) => "You pressed play".into(),
        ("play", _) => format!("{name} pressed play"),
        ("pause", true) => "You paused".into(),
        ("pause", _) => format!("{name} paused"),
        ("jump", true) => "You jumped to another place".into(),
        ("jump", _) => format!("{name} jumped to another place"),
        ("speed", true) => "You changed the speed".into(),
        ("speed", _) => format!("{name} changed the speed"),
        ("film", true) => "You chose the film".into(),
        ("film", _) => format!("{name} chose a film"),
        ("go", true) => "You went on without waiting".into(),
        ("go", _) => format!("{name} went on without waiting"),
        ("came", _) => format!("{name} joined the room"),
        ("left", _) => format!("{name} left the room"),
        _ => String::new(),
    }
}

fn show_lines(ui: &mut Ui, lines: &[Line], me: &str) {
    let p = ui::c();
    if lines.is_empty() {
        return hint(ui, "What you write here is seen by everyone in the room.");
    }
    egui::ScrollArea::vertical().id_salt("chat").auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(8.0);
        let mut before: Option<&Line> = None;
        for l in lines {
            let whole_width = ui.available_width();
            if l.did {
                ui.add_space(8.0);
                let (row, _) = ui.allocate_exact_size(vec2(whole_width, 18.0), Sense::hover());
                ui::centered(ui, row.center(), &deed(l, me), 12.0, false, p.muted);
                before = None;
                continue;
            }
            let own = l.by == me;
            let follows = before.is_some_and(|b| b.by == l.by && l.at < b.at + 120_000);
            ui.add_space(if follows { 3.0 } else { 10.0 });
            if !own && !follows {
                let (row, _) = ui.allocate_exact_size(vec2(whole_width, 17.0), Sense::hover());
                line(ui, ui::part(row, 10.0, row.width() - 20.0), &Words::Name(l.name.clone()), 12.0, true, p.muted);
            }
            let ink = if own { p.on_accent } else { p.ink };
            let laid = ui::own_way_galley(ui, &l.text, 14.0, false, ink, whole_width * 0.78 - 24.0);
            let size = laid.0.size() + vec2(24.0, 14.0);
            let (row, response) = ui.allocate_exact_size(vec2(whole_width, size.y), Sense::hover());
            let bubble = ui::part(row, if own { row.width() - size.x } else { 0.0 }, size.x);
            ui.painter().rect_filled(bubble, 10.0, if own { p.accent } else { p.control });
            ui::draw_as_is(ui, Rect::from_center_size(bubble.center(), laid.0.size()), laid);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {}", l.name, l.text)));
            before = Some(l);
        }
        ui.add_space(6.0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_private_goes_to_the_others() {
        assert_eq!(to_share("https://me:secret@example.com/a.mp4?x=@1"), "https://example.com/a.mp4?x=@1");
        assert_eq!(to_share("https://example.com/a@b.mp4"), "https://example.com/a@b.mp4");
        assert_eq!(to_share("https://www.youtube.com/watch?v=abcdefghijk#1080p"), "https://www.youtube.com/watch?v=abcdefghijk");
        let trackers = [
            "udp://tracker.example.org:1337/announce", "https://private.example.org/announce?passkey=123", "http://private.example.org/0123456789abcdef/announce",
            "http://192.168.1.1/announce", "http://localhost/announce", "file:///C:/x", "https://t.example.org/announce",
        ];
        let open = open_trackers(&trackers.map(str::to_owned), false);
        assert_eq!(open, ["udp://tracker.example.org:1337/announce", "https://t.example.org/announce"]);
    }

    #[test]
    fn the_own_network_is_known() {
        for (host, outside) in [
            ("example.com", true), ("example.com:8080", true), ("8.8.8.8", true), ("192.168.1.1", false), ("10.0.0.5:81", false), ("127.0.0.1", false), ("localhost", false),
            ("router", false), ("nas.local", false), ("[::1]:80", false), ("[2001:4860::1]", true), ("2130706433", false), ("0x7f.1", false), ("example.com@127.0.0.1", false), ("", false),
        ] {
            assert_eq!(is_outside(host), outside, "{host}");
        }
    }

    #[test]
    fn films_are_compared() {
        assert_eq!(by_length(Some(100.0), 101.5), "like");
        assert_eq!(by_length(Some(100.0), 160.0), "other");
        assert_eq!(by_length(None, 160.0), "like");
        assert_eq!(index_in("magnet:?xt=urn:btih:00&so=12&dn=a"), 12);
    }
}
