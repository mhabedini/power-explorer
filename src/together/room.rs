//! A room: who is in it, how the film stands, and the chat. Packets go in and come out, and the time
//! is given, so that all of it can be tried without a network. The rules are in
//! docs/design/watch-together.md, and the phone app keeps to the same ones.

use super::door::{DOOR, Door};
use super::give::is_home;
use super::keys::{self, HELLO, Hello, Hellos, Member, Pair, Seal, Secret, hex};
use super::pipe::Pipe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

pub const PEOPLE: usize = 8;
const LINKS: usize = 24;
/// Someone who is silent this long is gone, in milliseconds.
const SILENCE: u64 = 15_000;
const GONE: u64 = 20_000;
const HERE_EVERY: u64 = 4_000;
/// A new address is tried for so long.
const TRYING: u64 = 300_000;
/// So long a new connection may be without an answer before another way to the same person is tried too.
const ALONE: u64 = 5000;
const LINES: usize = 300;
const PAST: usize = 50;
/// A film that cannot go on for so long lets the others wait.
const LATE: u64 = 700;
/// After a pause everybody begins together, this much later.
const LEAD: i64 = 150;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    File,
    Web,
    Torrent,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
    pub id: String,
    pub kind: Source,
    pub name: String,
    /// In seconds. 0 when it is not known.
    pub len: f64,
    pub size: u64,
    pub print: String,
    pub link: String,
    pub by: String,
}

/// How the room stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stand {
    pub rev: u64,
    pub by: String,
    pub film: Option<Film>,
    pub play: bool,
    pub speed: f64,
    /// Milliseconds in the film, and when it was there.
    pub pos: i64,
    pub at: i64,
    /// Those the film waits for, and those it does not wait for.
    pub hold: Vec<String>,
    pub skip: Vec<String>,
    pub wait: bool,
    pub what: String,
}

impl Default for Stand {
    fn default() -> Self {
        Self { rev: 0, by: String::new(), film: None, play: false, speed: 1.0, pos: 0, at: 0, hold: Vec::new(), skip: Vec::new(), wait: true, what: String::new() }
    }
}

impl Stand {
    pub fn runs(&self) -> bool {
        self.play && self.hold.is_empty()
    }

    /// The place in the film, in milliseconds.
    pub fn place(&self, now: u64) -> i64 {
        let gone = if self.runs() { ((now as i64 - self.at).max(0) as f64 * self.speed) as i64 } else { 0 };
        let end = self.film.as_ref().map(|f| (f.len * 1000.0) as i64).filter(|l| *l > 0).unwrap_or(i64::MAX);
        (self.pos + gone).clamp(0, end)
    }

    /// The film has come to its end. Nothing says so to the others, as each device sees it for itself.
    pub fn is_over(&self, now: u64) -> bool {
        self.film.as_ref().is_some_and(|f| f.len > 1.0 && self.place(now) >= (f.len * 1000.0) as i64 - 300)
    }

    /// Whether it plays or would, for the buttons. At its end the next press begins it anew.
    pub fn plays(&self, now: u64) -> bool {
        self.play && !self.is_over(now)
    }
}

/// How somebody stands to the film of the room.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Here {
    pub name: String,
    pub film: String,
    pub fit: String,
    pub late: bool,
    pub why: String,
    pub got: i32,
    pub pos: i64,
    /// Where others in the same home can get the film from this device. Empty when it is not given.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub give: Vec<String>,
    /// `None` for a version that cannot talk, which is sent nothing of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Talk>,
}

/// Whether somebody can be heard and seen, and wants to see the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Talk {
    pub mic: bool,
    pub cam: bool,
    pub see: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub by: String,
    n: u64,
    pub name: String,
    /// What was written, or what somebody did: `play`, `pause`, `jump`, …
    pub text: String,
    pub did: bool,
    pub at: u64,
}

#[derive(Clone, Debug)]
pub struct Person {
    pub id: String,
    pub here: Here,
    pub me: bool,
    /// How long an answer takes, when there is a direct connection.
    pub trip: Option<u64>,
}

struct Known {
    here: Here,
    n: u64,
    seen: u64,
}

/// How often something may happen: so many at once, and then so many a second.
struct Budget {
    left: f64,
    most: f64,
    each: f64,
    at: u64,
}

impl Budget {
    fn new(most: f64, each: f64) -> Self {
        Self { left: most, most, each, at: 0 }
    }

    fn take(&mut self, now: u64) -> bool {
        self.left = (self.left + now.saturating_sub(self.at) as f64 / 1000.0 * self.each).min(self.most);
        self.at = now;
        let good = self.left >= 1.0;
        self.left -= if good { 1.0 } else { 0.0 };
        good
    }
}

/// A connection to one person, or the try to make one.
struct Link {
    to: SocketAddr,
    pair: Option<Pair>,
    public: [u8; 32],
    other: Option<[u8; 32]>,
    seal: Option<Seal>,
    /// The smaller of the two marks, which is the same on both sides.
    mark: [u8; 4],
    member: String,
    live: bool,
    /// When it came alive.
    since: u64,
    begun: u64,
    said: Option<u64>,
    heard: u64,
    pipe: Pipe,
    pinged: Option<u64>,
    pings: u32,
    /// How long the answers took, and how far the other clock was ahead.
    clocks: VecDeque<(u64, i64)>,
    /// Events that came before the clocks were matched.
    held: Vec<Value>,
    budget: Budget,
    /// Lines from before that may still come at once.
    past: usize,
}

impl Link {
    fn new(to: SocketAddr, now: u64) -> Self {
        let pair = Pair::new();
        Self {
            to, public: pair.public, pair: Some(pair), other: None, seal: None, mark: [0; 4], member: String::new(), live: false, since: now, begun: now, said: None,
            heard: now, pipe: Pipe::default(), pinged: None, pings: 0, clocks: VecDeque::new(), held: Vec::new(), budget: Budget::new(600.0, 300.0), past: PAST,
        }
    }

    fn ahead(&self) -> Option<i64> {
        self.clocks.iter().min().map(|c| c.1)
    }

    fn send(&mut self, message: &Value) {
        self.pipe.send(message.to_string().as_bytes());
    }
}

pub struct Room {
    pub secret: Secret,
    hellos: Hellos,
    member: Member,
    pub me: String,
    /// Tests stay on this computer.
    local: bool,
    /// Whether others at home can find the room, and who of them wants to come in.
    pub door: Door,
    /// Where this device is in the networks that it is part of.
    pub own: Vec<SocketAddr>,
    links: Vec<Link>,
    people: BTreeMap<String, Known>,
    gone: HashMap<String, u64>,
    pub stand: Stand,
    pub here: Here,
    told: Option<(u64, Here)>,
    late_since: Option<u64>,
    /// The film that could be played here once. Before that, nobody is stopped.
    was_ready: String,
    /// What was done here last, and when: `play`, `jump`, `speed`, or the person who is waited for.
    acted: Option<(u64, String)>,
    lines: Vec<Line>,
    writers: HashMap<String, Budget>,
    strangers: Budget,
    n: u64,
    out: Vec<(SocketAddr, Vec<u8>)>,
    /// Grows with everything the user can see.
    pub changes: u64,
    /// Someone has another version of the protocol.
    pub other_version: bool,
    /// The room is full, as the others say.
    pub full: bool,
    /// Somebody came at least once.
    met: bool,
    /// Where voices and cameras go, with who they are of.
    pub media: Option<std::sync::mpsc::Sender<(String, Vec<u8>)>>,
}

/// A text from others, fit to be shown: one line, without signs that turn the direction of what
/// stands around it.
pub fn tidy(text: &str, most: usize) -> String {
    let odd = |c: char| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !odd(*c)).take(most).collect();
    text.trim().to_owned()
}

fn is_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Film {
    /// `None` when something in it cannot be.
    fn checked(mut self) -> Option<Self> {
        let hexes = |t: &str, n: usize| t.len() == n && t.bytes().all(|b| b.is_ascii_hexdigit());
        let good = hexes(&self.id, 8)
            && is_id(&self.by)
            && self.len.is_finite()
            && (0.0..=864_000.0).contains(&self.len)
            && (self.print.is_empty() || hexes(&self.print, 32))
            && self.link.chars().count() <= 8000
            && !self.link.chars().any(|c| c.is_control() || c == ' ')
            && match self.kind {
                Source::File => self.link.is_empty(),
                Source::Web => self.link.starts_with("https://") || self.link.starts_with("http://"),
                Source::Torrent => self.link.starts_with("magnet:?xt=urn:btih:"),
            };
        self.name = tidy(&self.name, 200);
        good.then_some(self)
    }
}

impl Room {
    pub fn new(secret: Secret, name: &str, local: bool) -> Self {
        let member: Member = keys::random();
        let hellos = secret.hellos();
        Self {
            secret, hellos, member, me: hex(&member), local, door: Door::default(), own: Vec::new(), links: Vec::new(), people: BTreeMap::new(), gone: HashMap::new(), stand: Stand::default(),
            here: Here { name: tidy(name, 40), got: -1, ..Default::default() }, told: None, late_since: None, was_ready: String::new(), acted: None, lines: Vec::new(), writers: HashMap::new(),
            strangers: Budget::new(400.0, 100.0), n: 0, out: Vec::new(), changes: 0, other_version: false, full: false, met: false, media: None,
        }
    }

    // --- What the user does ---

    /// Changes how the room stands, for everybody.
    fn change(&mut self, now: u64, what: &str, with: impl FnOnce(&mut Stand)) {
        match what {
            "play" | "pause" => self.acted = Some((now, "play".into())),
            "jump" | "speed" => self.acted = Some((now, what.into())),
            "film" => self.acted = None,
            _ => {}
        }
        let mut s = self.stand.clone();
        let ran = s.runs();
        (s.pos, s.at) = (s.place(now), now as i64);
        with(&mut s);
        if s.runs() && !ran {
            s.at += LEAD;
        }
        (s.rev, s.by, s.what) = (s.rev + 1, self.me.clone(), what.to_owned());
        self.stand = s;
        self.note_what(now, &self.me.clone(), what);
        self.say_stand();
    }

    /// Everybody is asked to open this film.
    pub fn offer(&mut self, film: Film, place: i64, play: bool, now: u64) {
        let others: Vec<String> = self.people.keys().cloned().collect();
        let film = Film { by: self.me.clone(), id: hex(&keys::random::<4>()), ..film };
        let Some(film) = film.checked() else { return };
        self.here.film = film.id.clone();
        self.change(now, "film", |s| {
            (s.film, s.pos, s.play, s.speed) = (Some(film), place.max(0), play, 1.0);
            (s.hold, s.skip) = (if s.wait { others } else { Vec::new() }, Vec::new());
        });
    }

    /// The length of a film is known only after it was opened.
    pub fn set_length(&mut self, len: f64, now: u64) {
        if self.stand.film.as_ref().is_some_and(|f| f.by == self.me && (f.len - len).abs() > 0.5) && len.is_finite() && len > 0.0 {
            self.change(now, "length", |s| s.film.iter_mut().for_each(|f| f.len = len.min(864_000.0)));
        }
    }

    pub fn play(&mut self, on: bool, now: u64) {
        if on && self.stand.is_over(now) {
            self.change(now, "jump", |s| (s.pos, s.play) = (0, true));
        } else if self.stand.play != on {
            self.change(now, if on { "play" } else { "pause" }, |s| s.play = on);
        }
    }

    pub fn jump(&mut self, place: i64, now: u64) {
        self.change(now, "jump", |s| s.pos = place.max(0));
    }

    pub fn set_speed(&mut self, speed: f64, now: u64) {
        if (self.stand.speed - speed).abs() > 0.001 {
            self.change(now, "speed", |s| s.speed = speed.clamp(0.25, 4.0));
        }
    }

    pub fn set_wait(&mut self, on: bool, now: u64) {
        self.change(now, if on { "wait" } else { "nowait" }, |s| {
            s.wait = on;
            s.skip.clear();
            if !on {
                s.hold.clear();
            }
        });
    }

    /// The film goes on, and these catch up when they can.
    pub fn go_on_without(&mut self, now: u64) {
        self.change(now, "go", |s| {
            let held = std::mem::take(&mut s.hold);
            s.skip.extend(held);
            s.skip.truncate(PEOPLE * 2);
        });
    }

    pub fn write(&mut self, text: &str, now: u64) {
        let text = tidy(text, 1000);
        if text.is_empty() {
            return;
        }
        self.n += 1;
        let line = Line { by: self.me.clone(), n: self.n, name: self.here.name.clone(), text, did: false, at: now };
        self.say(&chat(&line));
        self.keep(line);
    }

    /// How this device stands to the film. Called often.
    pub fn report(&mut self, film: &str, fit: &str, late: bool, why: &str, got: i32, pos: i64, now: u64) {
        let name = std::mem::take(&mut self.here.name);
        let give = if self.here.film == film { std::mem::take(&mut self.here.give) } else { Vec::new() };
        self.here = Here { name, film: film.into(), fit: fit.into(), late, why: why.into(), got, pos, give, call: self.here.call };
        let me = self.me.clone();
        let mine = |list: &[String]| list.contains(&me);
        let (held, skipped) = (mine(&self.stand.hold), mine(&self.stand.skip));
        if self.stand.film.is_none() {
            return;
        }
        if !late {
            self.late_since = None;
            self.was_ready = film.to_owned();
            // Ready again, or caught up with the others.
            if held || skipped {
                self.change(now, "ready", |s| {
                    s.hold.retain(|h| *h != me);
                    s.skip.retain(|h| *h != me);
                });
            }
            return;
        }
        let since = *self.late_since.get_or_insert(now);
        let open = self.stand.film.as_ref().is_some_and(|f| f.id == film && f.id == self.was_ready);
        if open && self.stand.play && self.stand.wait && !held && !skipped && now >= since + LATE {
            self.change(now, "hold", |s| s.hold.push(me));
        }
    }

    /// Who gives the film of the room to this device, and where. Only somebody in the same home does. Who chose it goes
    /// before others.
    pub fn giver(&self) -> Option<(String, Vec<SocketAddr>)> {
        let film = self.stand.film.as_ref()?;
        let ways = |id: &String| self.ways_to(id).map(|w| (id.clone(), w));
        let mut givers = self.people.iter().filter(|p| p.1.here.film == film.id && !p.1.here.give.is_empty()).map(|p| p.0);
        givers.clone().find(|id| **id == film.by).and_then(ways).or_else(|| givers.find_map(ways))
    }

    /// Where somebody in the same home gives a film. `None` when they are elsewhere, as far as can be seen.
    fn ways_to(&self, id: &str) -> Option<Vec<SocketAddr>> {
        let named: Vec<SocketAddr> = self.people.get(id)?.here.give.iter().filter_map(|g| g.parse().ok()).collect();
        let port = named.first()?.port();
        let direct = self.links.iter().find(|l| l.live && l.member == id).map(|l| l.to.ip()).filter(|ip| is_home(ip, self.local));
        let net = |ip: IpAddr| if let IpAddr::V4(ip) = ip { ip.octets()[..3].to_vec() } else { Vec::new() };
        let beside = |a: &&SocketAddr| self.own.iter().any(|o| net(o.ip()) == net(a.ip()));
        let mut ways: Vec<SocketAddr> = direct.map(|ip| (ip, port).into()).into_iter().chain(named.iter().filter(beside).copied()).collect();
        if ways.is_empty() {
            return None;
        }
        ways.extend(named);
        let mut seen = Vec::new();
        ways.retain(|w| !seen.contains(w) && { seen.push(*w); true });
        Some(ways)
    }

    /// Whether somebody is in the same home, who could give or get the film there.
    pub fn is_near(&self, id: &str) -> bool {
        self.links.iter().any(|l| l.live && l.member == id && is_home(&l.to.ip(), self.local))
    }

    /// From now on this device gives the film at this port, or not any more.
    pub fn give_at(&mut self, port: Option<u16>) {
        let own = self.own.iter().map(|a| a.ip()).chain(self.local.then_some(std::net::Ipv4Addr::LOCALHOST.into()));
        self.here.give = port.map_or(Vec::new(), |port| own.take(6).map(|ip| SocketAddr::from((ip, port)).to_string()).collect());
    }

    // --- Voices and cameras ---

    /// How many see the camera, and those who can be told anything of the talk.
    pub fn watchers(&self) -> Vec<String> {
        self.people.iter().filter(|p| p.1.here.call.is_some_and(|c| c.see) && self.links.iter().any(|l| l.live && l.member == *p.0)).map(|p| p.0.clone()).collect()
    }

    /// Sends pieces to everybody who can hear them, or see them when it is a picture.
    pub fn send_media(&mut self, pieces: &[Vec<u8>], picture: bool) {
        for link in self.links.iter_mut().filter(|l| l.live) {
            let call = self.people.get(&link.member).and_then(|p| p.here.call);
            if call.is_some_and(|c| c.see || !picture) {
                pieces.iter().for_each(|p| link.pipe.send_media(p));
            }
        }
    }

    /// The same to one of them.
    pub fn send_media_to(&mut self, id: &str, piece: &[u8]) {
        if let Some(link) = self.links.iter_mut().find(|l| l.live && l.member == id) {
            link.pipe.send_media(piece);
        }
    }

    /// Says goodbye. What is given goes out at once.
    pub fn leave(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
        self.n += 1;
        self.say(&json!({"k": "left", "by": self.me, "n": self.n}));
        let mut out = std::mem::take(&mut self.out);
        for link in self.links.iter_mut().filter(|l| l.live) {
            link.send(&json!({"t": "bye", "why": "left"}));
            link.pipe.send_loose(br#"{"t":"bye","why":"left"}"#);
            if let Some(seal) = &mut link.seal {
                out.extend(link.pipe.give(u64::MAX / 2).iter().map(|p| (link.to, seal.close(p))));
            }
        }
        self.links.clear();
        out
    }

    // --- What the user sees ---

    /// What is sent to friends.
    pub fn link(&self) -> String {
        self.secret.link_at(&self.own)
    }

    pub fn people(&self) -> Vec<Person> {
        let me = Person { id: self.me.clone(), here: self.here.clone(), me: true, trip: None };
        let trip = |id: &str| self.links.iter().filter(|l| l.live && l.member == id).map(|l| l.pipe.trip).min();
        let others = self.people.iter().map(|(id, k)| Person { id: id.clone(), here: k.here.clone(), me: false, trip: trip(id) });
        std::iter::once(me).chain(others).collect()
    }

    #[cfg(test)]
    pub fn is_alone(&self) -> bool {
        self.people.is_empty()
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn name_of(&self, id: &str) -> String {
        if id == self.me {
            return self.here.name.clone();
        }
        let before = || self.lines.iter().rev().find(|l| l.by == id).map(|l| l.name.clone());
        self.people.get(id).map(|k| k.here.name.clone()).or_else(before).unwrap_or_default()
    }

    fn keep(&mut self, line: Line) {
        let place = self.lines.partition_point(|l| l.at <= line.at);
        self.lines.insert(place, line);
        if self.lines.len() > LINES {
            self.lines.remove(0);
        }
        self.changes += 1;
    }

    /// What somebody did stands between the lines of the chat.
    fn note_what(&mut self, now: u64, by: &str, what: &str) {
        self.changes += 1;
        if !matches!(what, "play" | "pause" | "jump" | "speed" | "film" | "go" | "came" | "left") {
            return;
        }
        // Many jumps in a row are one.
        if self.lines.last().is_some_and(|l| l.did && l.by == by && l.text == what && now < l.at + 4000) {
            return;
        }
        let name = self.name_of(by);
        self.keep(Line { by: by.into(), n: 0, name, text: what.into(), did: true, at: now });
    }

    // --- To the others ---

    fn say(&mut self, event: &Value) {
        let message = json!({"t": "say", "e": event});
        self.links.iter_mut().filter(|l| l.live).for_each(|l| l.send(&message));
    }

    fn stand_event(&mut self) -> Value {
        let mut e = serde_json::to_value(&self.stand).unwrap_or_default();
        e["k"] = "room".into();
        e["n"] = 0.into();
        e
    }

    fn say_stand(&mut self) {
        let e = self.stand_event();
        self.say(&e);
    }

    fn here_event(id: &str, n: u64, here: &Here) -> Value {
        let mut e = serde_json::to_value(here).unwrap_or_default();
        (e["k"], e["by"], e["n"]) = ("here".into(), id.into(), n.into());
        e
    }

    // --- The network ---

    /// Tries to reach somebody at an address.
    pub fn try_at(&mut self, at: SocketAddr, now: u64) {
        let local = |ip: IpAddr| match ip {
            IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
            IpAddr::V6(ip) => ip.is_unicast_link_local() || ip.is_unique_local(),
        };
        if super::INTERNET && super::dht::is_public(&at) || local(at.ip()) && at.port() >= 1024 || self.local && at.ip().is_loopback() {
            self.reach(at, now);
        }
    }

    /// The same for an address that is known to be good.
    fn reach(&mut self, at: SocketAddr, now: u64) {
        if at.port() < 1024 || self.links.iter().any(|l| l.to == at) {
            return;
        }
        if self.links.len() >= LINKS {
            // The oldest try gives way.
            let Some(old) = (0..self.links.len()).filter(|&i| !self.links[i].live).min_by_key(|&i| self.links[i].begun) else { return };
            self.links.remove(old);
        }
        self.links.push(Link::new(at, now));
    }

    /// "Is somebody there?", for the local network.
    pub fn knock(&self) -> Vec<u8> {
        self.hellos.write(&Hello { member: self.member, key: [0; 32], echo: [0; 32] })
    }

    pub fn hear(&mut self, from: SocketAddr, packet: &[u8], now: u64) {
        if !super::INTERNET && super::dht::is_public(&SocketAddr::new(from.ip(), 1024)) {
            return;
        }
        if packet.starts_with(DOOR) {
            if self.strangers.take(now) {
                let (mut news, people) = (false, self.people.len() + 1);
                let answers = self.door.hear(from, packet, now, (&self.here.name, people, &self.secret), self.local, &mut news);
                self.out.extend(answers.into_iter().map(|a| (from, a)));
                self.changes += u64::from(news);
            }
            return;
        }
        if packet.first() == Some(&HELLO) {
            if self.strangers.take(now) {
                match self.hellos.read(packet) {
                    Some(Ok(hello)) => self.hear_hello(from, &hello, now),
                    Some(Err(_)) => self.other_version = true,
                    None => {}
                }
            }
            return;
        }
        let Some(tag) = packet.get(1..5) else { return };
        let Some(i) = self.links.iter().position(|l| l.seal.as_ref().is_some_and(|s| s.back_tag == tag)) else { return };
        let link = &mut self.links[i];
        if !link.budget.take(now) {
            return;
        }
        let Some(inside) = link.seal.as_mut().and_then(|s| s.open(packet)) else { return };
        // The other may have a new address, as when a phone leaves the Wi-Fi.
        (link.to, link.heard) = (from, now);
        let mark = link.mark;
        if !link.live && !self.come_alive(i, now) {
            return;
        }
        // The list may have changed.
        let Some(i) = self.links.iter().position(|l| l.mark == mark) else { return };
        let Ok(messages) = self.links[i].pipe.take(&inside) else {
            self.links.remove(i);
            return;
        };
        let came = std::mem::take(&mut self.links[i].pipe.came);
        if let Some(media) = &self.media {
            came.into_iter().for_each(|m| drop(media.send((self.links[i].member.clone(), m))));
        }
        for message in messages {
            let Some(i) = self.links.iter().position(|l| l.mark == mark) else { return };
            if let Ok(m @ Value::Object(_)) = serde_json::from_slice(&message) {
                self.take(i, m, now);
            }
        }
    }

    fn hear_hello(&mut self, from: SocketAddr, hello: &Hello, now: u64) {
        let member = hex(&hello.member);
        if member == self.me {
            return;
        }
        let known = self.links.iter().any(|l| l.live && l.member == member && now < l.heard + SILENCE);
        if hello.key == [0; 32] {
            if !known {
                // Only someone with the link can knock. It may be a phone that is imitated on this computer.
                self.reach(from, now);
                if let Some(link) = self.links.iter_mut().find(|l| l.to == from && l.member.is_empty()) {
                    link.member = member;
                }
            }
            return;
        }
        let at = |f: &dyn Fn(&Link) -> bool| self.links.iter().position(f);
        let i = match at(&|l| l.other == Some(hello.key)).or_else(|| at(&|l| l.to == from)) {
            Some(i) => i,
            None if known || self.links.iter().filter(|l| l.other.is_some()).count() >= LINKS => return,
            None => {
                self.links.push(Link::new(from, now));
                self.links.len() - 1
            }
        };
        let hellos = &self.hellos;
        let link = &mut self.links[i];
        match link.other {
            Some(k) if k == hello.key => {
                if !link.live {
                    link.to = from;
                }
            }
            // Perhaps an old packet, sent again by someone else.
            Some(_) if link.live => return,
            Some(_) => {
                // The other began anew. So does this side, with keys that were not used.
                if now >= link.begun + 2000 {
                    self.links[i] = Link::new(from, now);
                }
                return;
            }
            None => {
                let Some(seal) = link.pair.take().and_then(|own| hellos.agree(own, &hello.key)) else {
                    self.links.remove(i);
                    return;
                };
                link.mark = seal.mark();
                (link.seal, link.other, link.member) = (Some(seal), Some(hello.key), member);
                link.send(&json!({"t": "hi", "v": 1, "app": concat!("windows ", env!("CARGO_PKG_VERSION"))}));
            }
        }
        if hello.echo != link.public && link.said.is_none_or(|s| now >= s + 300) {
            link.said = None;
        }
    }

    /// The first packet that opens proves that the other is there. False when the link is dropped.
    fn come_alive(&mut self, i: usize, now: u64) -> bool {
        let (member, mark) = (self.links[i].member.clone(), self.links[i].mark);
        let mut close = |link: &mut Link, why: &str| {
            link.pipe.send_loose(json!({"t": "bye", "why": why}).to_string().as_bytes());
            if let Some(seal) = &mut link.seal {
                self.out.extend(link.pipe.give(now).iter().map(|p| (link.to, seal.close(p))));
            }
        };
        // Two ways to the same person: both sides keep the one with the smaller mark.
        if let Some(other) = self.links.iter().position(|l| l.live && l.member == member) {
            let drop = if self.links[other].mark < mark { i } else { other };
            let mut link = self.links.remove(drop);
            close(&mut link, "twice");
            if drop == i {
                return false;
            }
        } else if self.links.iter().filter(|l| l.live).count() >= PEOPLE - 1 {
            let mut link = self.links.remove(i);
            close(&mut link, "full");
            return false;
        }
        let peers: Vec<String> = self.links.iter().filter(|l| l.live).map(|l| l.to.to_string()).collect();
        let mut say: Vec<Value> = vec![Self::here_event(&self.me, self.n + 1, &self.here)];
        self.n += 1;
        say.extend(self.people.iter().map(|(id, k)| Self::here_event(id, k.n, &k.here)));
        if self.stand.rev > 0 {
            say.push(self.stand_event());
        }
        let written: Vec<&Line> = self.lines.iter().filter(|l| !l.did).collect();
        say.extend(written[written.len().saturating_sub(PAST)..].iter().map(|l| chat(l)));
        // The others hear of the new address too.
        let new = json!({"t": "peers", "list": [self.links.iter().find(|l| l.mark == mark).map(|l| l.to.to_string())]});
        self.links.iter_mut().filter(|l| l.live).for_each(|l| l.send(&new));
        let Some(link) = self.links.iter_mut().find(|l| l.mark == mark) else { return false };
        (link.live, link.since) = (true, now);
        if !peers.is_empty() {
            link.send(&json!({"t": "peers", "list": peers}));
        }
        say.iter().for_each(|e| link.send(&json!({"t": "say", "e": e})));
        self.changes += 1;
        true
    }

    fn take(&mut self, i: usize, message: Value, now: u64) {
        let link = &mut self.links[i];
        let number = |name: &str| message[name].as_i64().filter(|n| n.unsigned_abs() < 1 << 50);
        match message["t"].as_str() {
            Some("ping") => {
                if let Some(a) = number("a") {
                    link.pipe.send_loose(json!({"t": "pong", "a": a, "b": now}).to_string().as_bytes());
                }
            }
            Some("pong") => {
                let (Some(a), Some(b)) = (number("a"), number("b")) else { return };
                let trip = now as i64 - a;
                if !(0..10_000).contains(&trip) {
                    return;
                }
                link.clocks.push_back((trip as u64, b - (a + now as i64) / 2));
                if link.clocks.len() > 8 {
                    link.clocks.pop_front();
                }
                link.pipe.trip = link.clocks.iter().map(|c| c.0).min().unwrap_or(0).max(1);
                let mark = link.mark;
                for e in std::mem::take(&mut link.held) {
                    let Some(i) = self.links.iter().position(|l| l.mark == mark) else { return };
                    self.event(i, e, now);
                }
            }
            Some("say") if link.clocks.is_empty() => {
                if link.held.len() < 100 {
                    link.held.push(message["e"].clone());
                }
            }
            Some("say") => self.event(i, message["e"].clone(), now),
            Some("peers") => {
                for at in message["list"].as_array().into_iter().flatten().take(30).filter_map(|a| a.as_str()?.parse().ok()) {
                    self.try_at(at, now);
                }
            }
            Some("bye") => {
                let link = self.links.remove(i);
                match message["why"].as_str() {
                    Some("left") => {
                        self.goes(&link.member, now);
                        // The others may only have heard of this person from here.
                        self.pass_on(usize::MAX, &json!({"k": "left", "by": link.member, "n": 0}));
                    }
                    Some("full") => self.full = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Somebody leaves, and does not come back under this number.
    fn goes(&mut self, id: &str, now: u64) {
        if self.people.contains_key(id) {
            self.note_what(now, id, "left");
            self.people.remove(id);
        }
        self.gone.insert(id.to_owned(), now);
        self.links.retain(|l| l.member != id);
    }

    /// Something that somebody did, perhaps told by another. New ones go on to everybody.
    fn event(&mut self, i: usize, mut e: Value, now: u64) {
        let Some(by) = e["by"].as_str().filter(|b| is_id(b)).map(str::to_owned) else { return };
        if by == self.me && e["k"] != "room" || self.gone.contains_key(&by) && e["k"] != "chat" && e["k"] != "room" {
            return;
        }
        let n = e["n"].as_u64().unwrap_or(0);
        let ahead = self.links[i].ahead().unwrap_or(0);
        match e["k"].as_str() {
            Some("here") => {
                let Ok(mut here) = serde_json::from_value::<Here>(e) else { return };
                here.name = tidy(&here.name, 40);
                here.got = here.got.clamp(-1, 100);
                for text in [&mut here.film, &mut here.fit, &mut here.why] {
                    *text = tidy(text, 16);
                }
                let good = |g: &String| g.parse::<SocketAddr>().is_ok_and(|a| a.port() >= 1024 && is_home(&a.ip(), self.local));
                here.give.retain(good);
                here.give.truncate(6);
                let before = self.people.get(&by).map(|k| (k.n, k.here != here));
                let news = match before {
                    Some((last, _)) if n <= last => return,
                    None if self.people.len() >= PEOPLE => return,
                    Some((_, news)) => news,
                    None => true,
                };
                self.people.insert(by.clone(), Known { here: here.clone(), n, seen: now });
                if before.is_none() {
                    self.note_what(now, &by, "came");
                    // The first friend is who the film was opened for.
                    let own = self.stand.film.as_ref().is_some_and(|f| f.by == self.me);
                    if !std::mem::replace(&mut self.met, true) && own && self.stand.wait {
                        let first = by.clone();
                        self.acted = Some((now, by.clone()));
                        self.change(now, "hold", |s| s.hold.push(first));
                    }
                }
                self.changes += news as u64;
                self.pass_on(i, &Self::here_event(&by, n, &here));
            }
            Some("chat") => {
                if n == 0 || self.lines.iter().any(|l| !l.did && l.by == by && l.n == n) {
                    return;
                }
                let Some(at) = e["at"].as_i64().and_then(|a| a.checked_sub(ahead)) else { return };
                let at = at.clamp(now as i64 - 86_400_000, now as i64) as u64;
                if !self.writers.entry(by.clone()).or_insert_with(|| Budget::new(5.0, 1.0)).take(now) {
                    // Old lines come many at once, when somebody joins.
                    if self.links[i].past == 0 {
                        return;
                    }
                    self.links[i].past -= 1;
                }
                let (name, text) = (tidy(e["name"].as_str().unwrap_or(""), 40), tidy(e["text"].as_str().unwrap_or(""), 1000));
                if text.is_empty() || self.writers.len() > 64 {
                    return;
                }
                let line = Line { by, n, name, text, did: false, at };
                self.pass_on(i, &chat(&line));
                self.keep(line);
            }
            Some("left") => {
                self.goes(&by, now);
                e = json!({"k": "left", "by": by, "n": n});
                self.pass_on(usize::MAX, &e);
            }
            Some("room") => {
                let Ok(mut s) = serde_json::from_value::<Stand>(e) else { return };
                let newer = (s.rev, &s.by) > (self.stand.rev, &self.stand.by);
                if !newer || s.rev > self.stand.rev + 10_000 {
                    return;
                }
                s.at = s.at.saturating_sub(ahead);
                s.film = match s.film {
                    None => None,
                    Some(film) => match film.checked() {
                        Some(film) => Some(film),
                        None => return,
                    },
                };
                let good = s.speed.is_finite() && (0..=864_000_000).contains(&s.pos) && s.at <= now as i64 + 5_000 && s.at >= now as i64 - 864_000_000;
                if !good || s.hold.len() > 16 || s.skip.len() > 16 || !s.hold.iter().chain(&s.skip).all(|h| is_id(h)) {
                    return;
                }
                s.speed = s.speed.clamp(0.25, 4.0);
                s.what = tidy(&s.what, 16);
                // Who joins hears how it stands, and that is no news.
                let news = self.stand.rev > 0 || s.what == "film";
                let before = std::mem::replace(&mut self.stand, s);
                if news && self.stand.by != self.me {
                    self.note_what(now, &self.stand.by.clone(), &self.stand.what.clone());
                }
                self.changes += 1;
                let e = self.stand_event();
                self.pass_on(i, &e);
                self.keep_what_was_done(&before, now);
            }
            _ => {}
        }
    }

    /// What a device does by itself, such as waiting, must not undo what the user here did in the same moment.
    fn keep_what_was_done(&mut self, before: &Stand, now: u64) {
        let by_itself = matches!(self.stand.what.as_str(), "hold" | "ready" | "length");
        let same = before.film.as_ref().map(|f| &f.id) == self.stand.film.as_ref().map(|f| &f.id);
        let Some((_, what)) = self.acted.clone().filter(|(at, _)| by_itself && same && now < at + 2000) else { return };
        let (place, old) = (before.place(now), before.clone());
        match what.as_str() {
            "play" if self.stand.play != old.play => self.change(now, if old.play { "play" } else { "pause" }, |s| s.play = old.play),
            "jump" if (self.stand.place(now) - place).abs() > 1500 => self.change(now, "jump", |s| s.pos = place),
            "speed" if self.stand.speed != old.speed => self.change(now, "speed", |s| s.speed = old.speed),
            id if is_id(id) && self.stand.by != id && old.hold.iter().any(|h| h == id) && !self.stand.hold.iter().any(|h| h == id) => {
                self.change(now, "hold", |s| s.hold.push(what.clone()));
            }
            _ => {}
        }
    }

    fn pass_on(&mut self, but: usize, event: &Value) {
        let message = json!({"t": "say", "e": event});
        self.links.iter_mut().enumerate().filter(|(i, l)| *i != but && l.live).for_each(|(_, l)| l.send(&message));
    }

    /// Everything that time brings, and the packets that are to go out.
    pub fn tick(&mut self, now: u64) -> Vec<(SocketAddr, Vec<u8>)> {
        self.changes += u64::from(self.door.tick(now));
        // Who went silent.
        let lost: Vec<SocketAddr> = self.links.iter().filter(|l| l.live && now >= l.heard + SILENCE).map(|l| l.to).collect();
        if !lost.is_empty() {
            self.links.retain(|l| !(l.live && now >= l.heard + SILENCE));
            self.changes += 1;
        }
        self.links.retain(|l| l.live || now < l.begun + TRYING);
        lost.into_iter().for_each(|at| self.try_at(at, now));
        let silent: Vec<String> = self.people.iter().filter(|p| now >= p.1.seen + GONE).map(|p| p.0.clone()).collect();
        for id in silent {
            self.note_what(now, &id, "left");
            self.people.remove(&id);
        }
        self.gone.retain(|_, at| now < *at + 60_000);

        // Nobody waits for someone who is gone.
        let there = |id: &String| *id == self.me || self.people.contains_key(id);
        if self.stand.hold.iter().any(|h| !there(h)) {
            let first = self.people.keys().all(|p| *p > self.me);
            if first || now as i64 >= self.stand.at + 2000 {
                let there: Vec<String> = self.people.keys().chain([&self.me]).cloned().collect();
                self.change(now, "ready", |s| s.hold.retain(|h| there.contains(h)));
            }
        }

        // The others hear at once what they see, and the rest now and then.
        let news = self.told.as_ref().is_none_or(|(at, here)| {
            let but_place = Here { pos: here.pos, ..self.here.clone() };
            now >= at + HERE_EVERY || but_place != *here && now >= at + 300
        });
        if news {
            self.n += 1;
            self.told = Some((now, self.here.clone()));
            self.say(&Self::here_event(&self.me, self.n, &self.here));
        }

        // While one way to somebody works, the others are quiet. A phone that is imitated on a computer hears only
        // the one that it spoke to last, so speaking to both would make it deaf.
        let works = |l: &&Link| l.live && now < l.heard + ALONE && (!l.clocks.is_empty() || now < l.since + ALONE);
        let near: Vec<String> = self.links.iter().filter(works).map(|l| l.member.clone()).collect();
        let mut out = std::mem::take(&mut self.out);
        for link in &mut self.links {
            if !link.live && near.contains(&link.member) {
                continue;
            }
            let every = if now < link.begun + 30_000 { 1000 } else { 10_000 };
            if !link.live && link.said.is_none_or(|s| now >= s + every) {
                link.said = Some(now);
                let echo = link.other.unwrap_or_default();
                out.push((link.to, self.hellos.write(&Hello { member: self.member, key: link.public, echo })));
            } else if link.live && link.said.is_none() {
                link.said = Some(now);
                out.push((link.to, self.hellos.write(&Hello { member: self.member, key: link.public, echo: link.other.unwrap_or_default() })));
            }
            let Some(seal) = &mut link.seal else { continue };
            let every = if link.pings < 5 { 200 } else { 2000 };
            if link.pinged.is_none_or(|p| now >= p + every) {
                (link.pinged, link.pings) = (Some(now), link.pings + 1);
                link.pipe.send_loose(json!({"t": "ping", "a": now}).to_string().as_bytes());
            }
            out.extend(link.pipe.give(now).iter().map(|p| (link.to, seal.close(p))));
        }
        out
    }

    /// Made-up friends, for the pictures of the tour.
    pub fn make_up(&mut self, step: usize, now: u64) {
        let film = Film { id: "0000000a".into(), name: "The Garden of Words (2013) 1080p.mkv".into(), len: 2765.0, by: "00000000000000a1".into(), ..Default::default() };
        let friend = |name: &str, film: &str, late: bool, got: i32| Here { name: name.into(), film: film.into(), fit: "same".into(), late, why: if late { "net" } else { "" }.into(), got, pos: 0, give: Vec::new(), call: Some(Talk { mic: true, cam: true, see: true }) };
        let open = if step > 2 { film.id.as_str() } else { "" };
        let friends = [("00000000000000a1", friend("Sara", "0000000a", false, -1)), ("00000000000000b2", friend("Reza", open, step > 2, 34))];
        for (id, mut here) in friends {
            if step == 2 && here.film == film.id {
                (self.own, here.give) = (vec![([192, 168, 1, 9], 50_000).into()], vec!["192.168.1.5:50123".into()]);
            }
            self.people.insert(id.into(), Known { here, n: 1, seen: now + 600_000 });
        }
        self.stand = Stand { rev: 1, by: film.by.clone(), play: true, at: now as i64, hold: if step > 2 { vec!["00000000000000b2".into()] } else { Vec::new() }, film: Some(film), ..Default::default() };
        if step == 2 {
            let me = self.me.clone();
            let lines = [("00000000000000a1", "Sara", "Ready when you are!"), ("00000000000000b2", "Reza", "سلام، من دو دقیقه دیگه می‌رسم"), (me.as_str(), "Mina", "No hurry, I am still making tea"), (me.as_str(), "Mina", "Which version do you have?")];
            for (i, (by, name, text)) in lines.into_iter().enumerate() {
                self.keep(Line { by: by.into(), n: 1 + i as u64, name: name.into(), text: text.into(), did: false, at: now - 100 + i as u64 });
            }
            self.keep(Line { by: "00000000000000a1".into(), n: 0, name: "Sara".into(), text: "film".into(), did: true, at: now });
        }
    }

    /// Somebody is connected directly.
    pub fn is_linked(&self) -> bool {
        self.links.iter().any(|l| l.live)
    }
}

fn chat(line: &Line) -> Value {
    json!({"k": "chat", "by": line.by, "n": line.n, "name": line.name, "text": line.text, "at": line.at})
}

#[cfg(test)]
mod tests;
