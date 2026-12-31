//! Rooms that others in the same home can find without the link, when the user wants that. Whoever
//! finds one asks to come in, and somebody inside says yes or no. Only then does the key of the room
//! go over, sealed for the one who asked. See "Rooms that can be found" in docs/design/watch-together.md.

use super::give::is_home;
use super::keys::{self, Pair, Seal, Secret};
use super::net::{self, Sockets};
use super::room::tidy;
use super::{clock, lock};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the packets of the door begin with. No other packet does.
pub const DOOR: &[u8; 2] = b"WT";
/// "Which rooms are there?" It is as long as the longest answer about, so that nobody can use a room to send much.
const WHICH: &[u8; 4] = b"WTQ1";
const HERE: &[u8; 4] = b"WTR1";
const ASK: &[u8; 4] = b"WTA1";
const WAIT: &[u8; 4] = b"WTW1";
const ANSWER: &[u8; 4] = b"WTY1";
const WHICH_LONG: usize = 160;
/// Who asked is gone when nothing is heard for so long.
const GONE: u64 = 8_000;
/// Who was not let in is not heard for a while.
const REFUSED: u64 = 60_000;
/// So many can stand before the door at once.
const WAITING: usize = 3;

/// The two make their keys as those in a room do, but with a secret that everybody knows, as neither has another yet.
/// So a stranger in the same network could stand between them, and the number that both show is there to compare.
fn agree(own: Pair, other: &[u8; 32]) -> Option<(Seal, u16)> {
    let seal = Secret::from([0; 16]).hellos().agree(own, other)?;
    let code = (u32::from_be_bytes(seal.mark()) % 10_000) as u16;
    Some((seal, code))
}

/// Somebody who wants to come in.
#[derive(Clone, Debug, PartialEq)]
pub struct Guest {
    pub id: String,
    pub name: String,
    /// Stands on their device too.
    pub code: u16,
}

struct Asked {
    guest: Guest,
    public: [u8; 32],
    seal: Seal,
    answer: Option<bool>,
    heard: u64,
    ip: IpAddr,
}

/// The door of a room, on the side of those who are in it.
#[derive(Default)]
pub struct Door {
    /// The room can be found.
    open: bool,
    tag: [u8; 8],
    asked: Vec<Asked>,
    refused: HashMap<IpAddr, u64>,
}

impl Door {
    /// For the picture tour: somebody who is not there.
    pub fn make_up(&mut self, now: u64) {
        if let Some((seal, _)) = agree(Pair::new(), &Pair::new().public) {
            let guest = Guest { id: "guest".into(), name: "Sara".into(), code: 4821 };
            self.asked.push(Asked { guest, public: [0; 32], seal, answer: None, heard: now + 600_000, ip: std::net::Ipv4Addr::LOCALHOST.into() });
        }
    }

    pub fn set_open(&mut self, open: bool) {
        if open && !self.open {
            self.tag = keys::random();
        }
        self.open = open;
        if !open {
            self.asked.retain(|a| a.answer == Some(true));
        }
    }

    /// Who waits for an answer.
    pub fn guests(&self) -> Vec<Guest> {
        self.asked.iter().filter(|a| a.answer.is_none()).map(|a| a.guest.clone()).collect()
    }

    pub fn answer(&mut self, id: &str, yes: bool, now: u64) {
        if let Some(a) = self.asked.iter_mut().find(|a| a.guest.id == id) {
            a.answer = Some(yes);
            if !yes {
                self.refused.insert(a.ip, now);
            }
        }
    }

    /// Whether somebody went away meanwhile.
    pub fn tick(&mut self, now: u64) -> bool {
        let before = self.guests().len();
        self.asked.retain(|a| now < a.heard + GONE);
        self.refused.retain(|_, at| now < *at + REFUSED);
        self.guests().len() != before
    }

    /// Hears a packet that begins with [`DOOR`]. `news` tells that somebody new is there.
    pub fn hear(&mut self, from: SocketAddr, packet: &[u8], now: u64, room: (&str, usize, &Secret), local: bool, news: &mut bool) -> Vec<Vec<u8>> {
        if !is_home(&from.ip(), local) || packet.len() > 400 {
            return Vec::new();
        }
        let (name, people, secret) = room;
        if packet.starts_with(WHICH) && packet.len() >= WHICH_LONG && self.open && people < super::room::PEOPLE {
            return vec![[HERE.as_slice(), &self.tag, &[people as u8], name.as_bytes()].concat()];
        }
        let Some(ask) = packet.strip_prefix(ASK).and_then(|p| p.strip_prefix(&self.tag)) else { return Vec::new() };
        let Some((public, name)) = ask.split_first_chunk::<32>() else { return Vec::new() };
        if self.asked.iter().all(|a| a.guest.id != keys::hex(public)) {
            let waiting = self.asked.iter().filter(|a| a.answer.is_none()).count();
            if !self.open || waiting >= WAITING || self.asked.len() >= 20 || self.refused.contains_key(&from.ip()) {
                return Vec::new();
            }
            let own = Pair::new();
            let mine = own.public;
            let Some((seal, code)) = agree(own, public) else { return Vec::new() };
            let name = tidy(&String::from_utf8_lossy(name), 40);
            self.asked.push(Asked { guest: Guest { id: keys::hex(public), name, code }, public: mine, seal, answer: None, heard: now, ip: from.ip() });
            *news = true;
        }
        let Some(a) = self.asked.iter_mut().find(|a| a.guest.id == keys::hex(public)) else { return Vec::new() };
        a.heard = now;
        let mut out = vec![[WAIT.as_slice(), &self.tag, &a.public].concat()];
        if let Some(yes) = a.answer {
            let inside = if yes { [[1].as_slice(), secret.bytes()].concat() } else { vec![0] };
            out.push([ANSWER.as_slice(), &self.tag, &a.seal.close(&inside)].concat());
        }
        out
    }
}

/// A room that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub tag: [u8; 8],
    /// Of somebody who is in it.
    pub name: String,
    pub people: usize,
    at: SocketAddr,
    seen: u64,
}

/// How the asking goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    /// Nothing was heard yet.
    Knocks,
    /// Somebody there has to say yes. The number stands on their device too.
    Waits(u16),
    /// Not let in, or nobody answers.
    No,
    Lost,
    Yes(Secret, SocketAddr),
}

struct Try {
    near: Near,
    name: String,
    own: Option<Pair>,
    public: [u8; 32],
    seal: Option<Seal>,
    state: Asking,
    since: u64,
    heard: u64,
    said: u64,
}

#[derive(Default)]
struct Found {
    rooms: Vec<Near>,
    ask: Option<Try>,
}

/// Looks for rooms in the home, as long as it lives.
pub struct Finder {
    found: Arc<Mutex<Found>>,
    stop: Arc<AtomicBool>,
}

impl Finder {
    pub fn new(local: bool, wake: impl Fn() + Send + 'static) -> Self {
        let (found, stop) = (Arc::<Mutex<Found>>::default(), Arc::new(AtomicBool::new(false)));
        let own = Self { found: found.clone(), stop: stop.clone() };
        std::thread::spawn(move || look(&found, &stop, local, wake));
        own
    }

    pub fn rooms(&self) -> Vec<Near> {
        lock(&self.found).rooms.clone()
    }

    /// Asks to be let in.
    pub fn ask(&self, near: &Near, name: &str) {
        let (own, now) = (Pair::new(), clock());
        lock(&self.found).ask = Some(Try { near: near.clone(), name: tidy(name, 40), public: own.public, own: Some(own), seal: None, state: Asking::Knocks, since: now, heard: now, said: 0 });
    }

    pub fn cancel(&self) {
        lock(&self.found).ask = None;
    }

    /// Whose room was asked, and how that goes.
    pub fn asking(&self) -> Option<(String, Asking)> {
        lock(&self.found).ask.as_ref().map(|a| (a.near.name.clone(), a.state.clone()))
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn look(found: &Mutex<Found>, stop: &AtomicBool, local: bool, wake: impl Fn()) {
    let Ok(mut sockets) = Sockets::open(local, false) else { return };
    let mut buffer = vec![0; 2048];
    let (mut knocked, mut looked) = (0, 0);
    let mut which = WHICH.to_vec();
    which.resize(WHICH_LONG, 0);
    while !stop.load(Relaxed) {
        let now = clock();
        if !local && now >= looked + 10_000 {
            looked = now;
            sockets.join(net::addresses());
        }
        if now >= knocked + 1500 {
            knocked = now;
            sockets.knock_all(&which, local);
        }
        let mut news = false;
        while let Some((length, from)) = sockets.hear(&mut buffer) {
            if is_home(&from.ip(), local) {
                news |= lock(found).hear(from, &buffer[..length], now);
            }
        }
        news |= {
            let mut found = lock(found);
            let before = found.rooms.len();
            found.rooms.retain(|r| now < r.seen + 6000);
            let gone = found.rooms.len() != before;
            gone | found.ask.as_mut().is_some_and(|ask| ask.tick(now, |to, packet| sockets.send(to, packet)))
        };
        if news {
            wake();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Try {
    /// Asks again and again until there is an answer. True when something has changed.
    fn tick(&mut self, now: u64, send: impl Fn(SocketAddr, &[u8])) -> bool {
        if !matches!(self.state, Asking::Knocks | Asking::Waits(_)) {
            return false;
        }
        if now >= self.heard + 10_000 || now >= self.since + 180_000 {
            self.state = Asking::Lost;
            return true;
        }
        if now >= self.said + 700 {
            self.said = now;
            send(self.near.at, &[ASK.as_slice(), &self.near.tag, &self.public, self.name.as_bytes()].concat());
        }
        false
    }
}

impl Found {
    fn hear(&mut self, from: SocketAddr, packet: &[u8], now: u64) -> bool {
        let Some((kind, rest)) = packet.split_first_chunk::<4>() else { return false };
        let Some((tag, rest)) = rest.split_first_chunk::<8>() else { return false };
        if kind == HERE {
            let Some((people, name)) = rest.split_first() else { return false };
            let near = Near { tag: *tag, name: tidy(&String::from_utf8_lossy(name), 40), people: (*people as usize).clamp(1, super::room::PEOPLE), at: from, seen: now };
            if let Some(old) = self.rooms.iter_mut().find(|r| r.tag == *tag) {
                // It is not taken over by another device, but the same one may be there in two networks.
                let new = old.at == from && (&old.name, old.people) != (&near.name, near.people);
                if old.at == from {
                    *old = near;
                }
                return new;
            }
            let more = self.rooms.len() < 20;
            if more {
                self.rooms.push(near);
            }
            return more;
        }
        let Some(ask) = self.ask.as_mut().filter(|a| a.near.tag == *tag && a.near.at == from) else { return false };
        ask.heard = now;
        if kind == WAIT
            && let Ok(other) = <&[u8; 32]>::try_from(rest)
            && let Some(own) = ask.own.take()
        {
            let Some((seal, code)) = agree(own, other) else { return false };
            (ask.seal, ask.state) = (Some(seal), Asking::Waits(code));
            return true;
        }
        if kind == ANSWER && matches!(ask.state, Asking::Waits(_)) {
            let Some(inside) = ask.seal.as_mut().and_then(|s| s.open(rest)) else { return false };
            ask.state = match (inside.first(), <[u8; 16]>::try_from(inside.get(1..).unwrap_or_default())) {
                (Some(1), Ok(secret)) => Asking::Yes(Secret::from(secret), from),
                _ => Asking::No,
            };
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::together::Together;
    use std::time::Instant;

    fn until(what: &str, ok: impl Fn() -> bool) {
        let since = Instant::now();
        while !ok() {
            assert!(since.elapsed() < Duration::from_secs(15), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_room_is_found_and_somebody_opens_the_door() {
        let ann = Together::with("Ann", None, Vec::new(), true, || {});
        let finder = Finder::new(true, || {});
        std::thread::sleep(Duration::from_millis(2500));
        // Other tests may have rooms here too, but none of Ann's.
        let anns = || finder.rooms().into_iter().find(|r| r.name == "Ann");
        assert_eq!(anns(), None, "only a room that is shown can be found");
        ann.room().door.set_open(true);
        until("it is found", || anns().is_some());
        finder.ask(&anns().unwrap(), "Bob");
        until("Ann hears it", || !ann.room().door.guests().is_empty());
        let guest = ann.room().door.guests().remove(0);
        until("Bob sees the number", || finder.asking() == Some(("Ann".into(), Asking::Waits(guest.code))));
        assert_eq!(guest.name, "Bob");
        ann.room().door.answer(&guest.id, true, clock());
        until("Bob has the key", || matches!(finder.asking(), Some((_, Asking::Yes(..)))));
        let Some((_, Asking::Yes(secret, at))) = finder.asking() else { unreachable!() };
        assert_eq!(secret.link(), ann.secret().link());
        let bob = Together::with("Bob", Some(secret), vec![at], true, || {});
        until("they are together", || !bob.room().is_alone() && !ann.room().is_alone());
        // The next one is not let in, and is not heard again for a while.
        finder.ask(&anns().unwrap(), "Eve");
        until("Eve asks", || !ann.room().door.guests().is_empty());
        let eve = ann.room().door.guests().remove(0);
        ann.room().door.answer(&eve.id, false, clock());
        until("Eve is told", || matches!(finder.asking(), Some((_, Asking::No))));
        finder.ask(&anns().unwrap(), "Eve");
        std::thread::sleep(Duration::from_millis(1500));
        assert!(ann.room().door.guests().is_empty());
        assert!(matches!(finder.asking(), Some((_, Asking::Knocks))));
        ann.room().door.set_open(false);
        until("it is hidden again", || anns().is_none());
    }

    #[test]
    fn the_door_does_nothing_with_rubbish() {
        let (secret, mut door, mut news) = (Secret::new(), Door::default(), false);
        door.set_open(true);
        let tag = door.tag;
        let mut hear = |from: &str, packet: &[u8]| door.hear(from.parse().unwrap(), packet, 0, ("Ann", 1, &secret), false, &mut news).len();
        let which = [WHICH.as_slice(), &[0; 156]].concat();
        assert_eq!(hear("192.168.1.7:4000", &which), 1);
        assert_eq!(hear("8.8.8.8:4000", &which), 0, "not for the internet");
        assert_eq!(hear("192.168.1.7:4000", &which[..100]), 0, "no long answer to a short question");
        assert_eq!(hear("192.168.1.7:4000", &[ASK.as_slice(), &tag, &[0; 32]].concat()), 0, "a key that gives nothing");
        for long in 0..60 {
            assert_eq!(hear("192.168.1.7:4000", &[ASK.as_slice(), &[1; 60]].concat()[..long]), 0);
        }
        for n in 1..9 {
            let key = Pair::new().public;
            assert_eq!(hear(&format!("192.168.1.{n}:4000"), &[ASK.as_slice(), &tag, &key].concat()), usize::from(n < 4), "three at once");
        }
        door.tick(9000);
        assert!(door.guests().is_empty());
    }
}
