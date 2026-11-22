//! Finds a place in a Matroska film without an index. The index is at the end of the file, so it is
//! gone when a download or a copy stopped half way, and FFmpeg would then read everything up to the
//! place. But the film is stored in clusters of a few seconds, and each tells its time, so a few
//! looks are enough here, each nearer to the place than the one before.

use std::collections::BTreeMap;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const HEADER: u64 = 0x1A45DFA3;
const SEGMENT: u64 = 0x18538067;
const SEEK_HEAD: u64 = 0x114D9B74;
const INFO: u64 = 0x1549A966;
const TRACKS: u64 = 0x1654AE6B;
const CUES: u64 = 0x1C53BB6B;
const CLUSTER: u64 = 0x1F43B675;
/// The other parts that may follow a cluster.
const OTHERS: [u64; 3] = [0x1254C367, 0x1043A770, 0x1941A469];

/// Bytes looked at in one go, and while searching for the next cluster.
const LOOK: usize = 64 << 10;
const PART: usize = 256 << 10;
/// No cluster is larger than this.
const FAR: u64 = 96 << 20;

pub trait Bytes {
    /// Fills as much as the file has there, and tells how much.
    fn read_at(&self, to: &mut [u8], at: u64) -> usize;
}

impl Bytes for File {
    fn read_at(&self, to: &mut [u8], at: u64) -> usize {
        let mut done = 0;
        while done < to.len() {
            match self.seek_read(&mut to[done..], at + done as u64) {
                Ok(0) | Err(_) => break,
                Ok(n) => done += n,
            }
        }
        done
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Element {
    id: u64,
    data: u64,
    /// Not said while a film was still being recorded.
    end: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cluster {
    at: u64,
    data: u64,
    end: Option<u64>,
    time: i64,
}

enum Next {
    Cluster(Cluster),
    /// Only zeros for a long way.
    Hole,
    Nothing,
}

/// Times are in the units of the file, mostly thousandths of a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// The picture to decode from, and where its cluster starts. It is the last one before the place,
    /// or the first after it when the part between is missing.
    Key { at: u64, time: i64 },
    /// The file has nothing there.
    Missing,
    Unknown,
}

pub struct Places<B> {
    bytes: B,
    size: u64,
    first: Cluster,
    /// The film has an index, so that FFmpeg finds its places.
    pub indexed: bool,
    /// The number of the track that is searched for, and the length of the film.
    track: u64,
    end: i64,
    /// Units in a second.
    pub second: i64,
    /// So many zeros in a row are a hole.
    pub gap: u64,
    /// In a hole it looks for data at this distance, which is no more than a piece of a download.
    step: u64,
    pub halt: Vec<Arc<AtomicBool>>,
    window: Vec<u8>,
    window_at: u64,
    /// Times that were met by [`Self::about`], and where.
    known: BTreeMap<i64, u64>,
}

/// A number whose length is told by its first bits. `whole` keeps those.
fn number(b: &[u8], whole: bool) -> Option<(u64, usize)> {
    let first = *b.first()?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 || b.len() < length {
        return None;
    }
    let start = if whole { first as u64 } else { first as u64 & ((1 << (8 - length)) - 1) };
    Some((b[1..length].iter().fold(start, |v, b| v << 8 | *b as u64), length))
}

/// Where `time` should be in the file, when one place has the time `a` and a later one `b`.
fn between(a: i64, time: i64, b: i64, from: u64, until: u64) -> u64 {
    let share = (time - a) as f64 / (b - a).max(1) as f64;
    from + (until.saturating_sub(from) as f64 * share.clamp(0.0, 1.0)) as u64
}

impl<B: Bytes> Places<B> {
    /// The file is being written, so what was read before may be zeros no more.
    pub fn forget(&mut self) {
        (self.window, self.window_at) = (Vec::new(), 0);
        self.known.clear();
    }

    /// `None` when it is no such film. `seconds` is its length.
    pub fn of(bytes: B, size: u64, seconds: f64) -> Option<Self> {
        let first = Cluster { at: 0, data: 0, end: None, time: 0 };
        let mut new = Self {
            bytes,
            size,
            first,
            indexed: false,
            track: 0,
            end: 0,
            second: 1000,
            gap: 1 << 20,
            step: (size / 1500).clamp(256 << 10, 4 << 20).next_power_of_two(),
            halt: Vec::new(),
            window: Vec::new(),
            window_at: 0,
            known: BTreeMap::new(),
        };
        let header = new.element(0).filter(|e| e.id == HEADER)?;
        let segment = new.element(header.end?).filter(|e| e.id == SEGMENT)?;
        let mut at = segment.data;
        for _ in 0..64 {
            let part = new.element(at)?;
            match part.id {
                SEEK_HEAD => new.indexed |= new.leads_to_index(part, segment.data, true),
                CUES => new.indexed = true,
                INFO => {
                    let scale = new.children(part).into_iter().find(|c| c.id == 0x2AD7B1);
                    let scale = scale.and_then(|c| new.unsigned(c)).unwrap_or(1_000_000);
                    new.second = (1_000_000_000 / scale.max(1) as i64).max(1);
                }
                TRACKS => {
                    let mut tracks = Vec::new();
                    for entry in new.children(part).into_iter().filter(|c| c.id == 0xAE) {
                        let of = new.children(entry);
                        let get = |new: &mut Self, id: u64| of.iter().find(|c| c.id == id).and_then(|c| new.unsigned(*c));
                        // Times in units of its own, which nobody uses any more, though many say "1".
                        let own = of.iter().find(|c| c.id == 0x23314F).and_then(|c| new.unsigned(*c));
                        let odd = own.is_some_and(|v| v != 1f32.to_bits() as u64 && v != 1f64.to_bits());
                        if let (Some(number), Some(kind), false) = (get(&mut new, 0xD7), get(&mut new, 0x83), odd) {
                            tracks.push((kind, number));
                        }
                    }
                    let of_kind = |kind| tracks.iter().find(|t| t.0 == kind);
                    new.track = of_kind(1).or(of_kind(2))?.1;
                }
                CLUSTER => {
                    new.first = new.cluster_at(at)?;
                    new.end = new.first.time + (seconds * new.second as f64) as i64;
                    return (new.track != 0).then_some(new);
                }
                _ => {}
            }
            at = part.end?;
        }
        None
    }

    /// Whether the list at the start of the file names an index that is really there.
    fn leads_to_index(&mut self, list: Element, base: u64, again: bool) -> bool {
        for entry in self.children(list).into_iter().filter(|c| c.id == 0x4DBB) {
            let of = self.children(entry);
            let get = |new: &mut Self, id: u64| of.iter().find(|c| c.id == id).and_then(|c| new.unsigned(*c));
            let (Some(id), Some(at)) = (get(self, 0x53AB), get(self, 0x53AC)) else { continue };
            let there = self.element(base + at).filter(|e| e.id == id && e.end.is_some_and(|end| end <= self.size));
            match there {
                Some(_) if id == CUES => return true,
                // A list may name a second one.
                Some(list) if id == SEEK_HEAD && again && self.leads_to_index(list, base, false) => return true,
                _ => {}
            }
        }
        false
    }

    fn halted(&self) -> bool {
        self.halt.iter().any(|h| h.load(Relaxed))
    }

    // --- The parts of the file ---

    /// Some bytes at a place, fewer at the end of the file.
    fn peek(&mut self, at: u64, count: usize) -> &[u8] {
        let has = |s: &Self| at >= s.window_at && at + count as u64 <= s.window_at + s.window.len() as u64;
        if !has(self) {
            self.window.resize(LOOK, 0);
            let n = self.bytes.read_at(&mut self.window, at);
            self.window.truncate(n);
            self.window_at = at;
        }
        let from = (at - self.window_at) as usize;
        &self.window[from.min(self.window.len())..(from + count).min(self.window.len())]
    }

    fn element(&mut self, at: u64) -> Option<Element> {
        let b = self.peek(at, 12);
        let (id, long) = number(b, true).filter(|n| n.1 <= 4)?;
        let (size, more) = number(&b[long..], false)?;
        let data = at + (long + more) as u64;
        let unsaid = size == (1 << (7 * more)) - 1;
        Some(Element { id, data, end: (!unsaid).then(|| data.saturating_add(size)) })
    }

    /// What lies inside a small part.
    fn children(&mut self, of: Element) -> Vec<Element> {
        let mut all = Vec::new();
        let mut at = of.data;
        while at < of.end.unwrap_or(0) && all.len() < 1000 {
            let Some(child) = self.element(at) else { break };
            all.push(child);
            let Some(end) = child.end else { break };
            at = end;
        }
        all
    }

    fn unsigned(&mut self, of: Element) -> Option<u64> {
        let length = of.end? - of.data;
        (length <= 8).then(|| self.peek(of.data, length as usize).iter().fold(0, |v, b| v << 8 | *b as u64))
    }

    fn cluster_at(&mut self, at: u64) -> Option<Cluster> {
        let whole = self.element(at).filter(|e| e.id == CLUSTER)?;
        let mut child = whole.data;
        // The time comes first, but for a checksum, empty room, and the place and size of clusters.
        for _ in 0..5 {
            let e = self.element(child)?;
            match e.id {
                0xE7 => return Some(Cluster { at, data: whole.data, end: whole.end, time: self.unsigned(e)? as i64 }),
                0xBF | 0xEC | 0xA7 | 0xAB => child = e.end?,
                _ => return None,
            }
        }
        None
    }

    /// The first cluster that starts from `from` on and before `until`.
    fn next(&mut self, from: u64, until: u64) -> Next {
        let mut part = vec![0; PART + 3];
        let (mut at, mut empty) = (from, 0);
        while at < until && at - from < FAR && !self.halted() {
            let n = self.bytes.read_at(&mut part, at);
            let b = &part[..n];
            if b.iter().all(|b| *b == 0) {
                empty += n as u64;
                if n < 4 || empty >= self.gap {
                    return if n < 4 { Next::Nothing } else { Next::Hole };
                }
            } else {
                empty = 0;
                for i in (0..n.saturating_sub(3)).filter(|&i| b[i] == 0x1F && b[i..i + 4] == (CLUSTER as u32).to_be_bytes()) {
                    let here = at + i as u64;
                    if here < until && let Some(cluster) = self.cluster_at(here) {
                        return Next::Cluster(cluster);
                    }
                }
            }
            at += PART as u64;
        }
        Next::Nothing
    }

    /// The cluster right after another.
    fn after(&mut self, c: Cluster) -> Option<Cluster> {
        let Some(mut at) = c.end else {
            return match self.next(c.data, self.size) {
                Next::Cluster(n) => Some(n),
                _ => None,
            };
        };
        for _ in 0..4 {
            let part = self.element(at)?;
            match part.id {
                CLUSTER => return self.cluster_at(at),
                0xEC | SEEK_HEAD | CUES => at = part.end?,
                id if OTHERS.contains(&id) => at = part.end?,
                _ => return None,
            }
        }
        None
    }

    /// The times of the pictures in a cluster that can be decoded alone, and of the last picture.
    fn pictures(&mut self, c: Cluster) -> (Vec<i64>, i64) {
        let (mut keys, mut last) = (Vec::new(), c.time);
        let mut at = c.data;
        while at < c.end.unwrap_or(self.size).min(self.size) {
            let Some(part) = self.element(at) else { break };
            let (block, key) = match part.id {
                0xA3 => (Some(part.data), None),
                0xA0 => {
                    let of = self.children(part);
                    let block = of.iter().find(|e| e.id == 0xA1).map(|e| e.data);
                    // One that leans on no other.
                    (block, Some(!of.iter().any(|e| e.id == 0xFB)))
                }
                CLUSTER | CUES | SEEK_HEAD => break,
                id if OTHERS.contains(&id) => break,
                _ => (None, None),
            };
            if let Some(block) = block {
                let b = self.peek(block, 12);
                if let Some((track, n)) = number(b, false) && let Some(&[high, low, flags]) = b.get(n..n + 3) {
                    let time = c.time + i16::from_be_bytes([high, low]) as i64;
                    if track == self.track {
                        last = last.max(time);
                        if key.unwrap_or(flags & 0x80 != 0) {
                            keys.push(time);
                        }
                    }
                }
            }
            let Some(end) = part.end else { break };
            at = end;
        }
        (keys, last)
    }

    /// Seconds at which the last picture before a place ends.
    pub fn time_before(&mut self, place: u64) -> Option<f64> {
        for back in [2 << 20, 16 << 20, FAR] {
            let from = place.saturating_sub(back).max(self.first.at);
            let (mut at, mut last, mut hole) = (from, None, false);
            while at < place && !self.halted() {
                match self.next(at, place) {
                    Next::Cluster(c) => {
                        last = Some(c);
                        at = c.end.unwrap_or(c.data).max(at + 1);
                    }
                    // A small piece may follow a gap.
                    Next::Hole => {
                        hole = true;
                        at += self.gap;
                    }
                    Next::Nothing => break,
                }
            }
            if let Some(c) = last {
                return Some(self.pictures(c).1 as f64 / self.second as f64);
            }
            if hole || from == self.first.at {
                break;
            }
        }
        None
    }

    /// Seconds at which the first cluster from a place on starts, if there is one before `until`.
    pub fn time_from(&mut self, place: u64, until: u64) -> Option<f64> {
        match self.next(place, until) {
            Next::Cluster(c) => Some(c.time as f64 / self.second as f64),
            _ => None,
        }
    }

    // --- The search ---

    /// Where to start decoding for the picture at `to`.
    pub fn find(&mut self, to: i64) -> Found {
        let to = to.max(self.first.time);
        // The last cluster known to start before the place, and where and when a later one starts.
        let mut low = self.first;
        let mut high = (self.size, self.end.max(to + 1));
        // Where to look on: before `high`, or before the hole that lies there.
        let (mut until, mut hole) = (high.0, false);
        for round in 0..64 {
            let sure;
            (low, sure) = self.walk(low, to);
            if sure {
                return self.start_for(low, to, true);
            }
            if self.halted() {
                return Found::Unknown;
            }
            let from = low.end.unwrap_or(low.data);
            if from >= until || hole && until - from <= self.gap {
                break;
            }
            // Mostly where it should be by its time, and at times half way, which always gets there.
            let guess = if hole || round % 4 == 3 { from + (until - from) / 2 } else { between(low.time, to, high.1, from, until) };
            match self.next(guess, until) {
                Next::Cluster(c) if c.time <= to => low = c,
                Next::Cluster(c) => (high, until, hole) = ((c.at, c.time), c.at, false),
                Next::Nothing if guess == from => break,
                Next::Nothing => until = guess,
                // The film may still go on up to the place from below.
                Next::Hole => (until, hole) = (guess, true),
            }
        }
        if hole && let Some(c) = self.beyond(low, to, high) {
            let (c, sure) = self.walk(c, to);
            return self.start_for(c, to, sure);
        }
        self.start_for(low, to, false)
    }

    /// A picture to decode from that is about at `to`, with a single jump in the file. What was met
    /// before makes the next guess better.
    pub fn about(&mut self, to: i64) -> Found {
        let (a, from) = self.known.range(..=to).next_back().map_or((self.first.time, self.first.at), |k| (*k.0, *k.1));
        let (b, until) = self.known.range(to + 1..).next().map_or((self.end.max(to + 1), self.size), |k| (*k.0, *k.1));
        let mut at = between(a, to, b, from, until);
        // Not every cluster has one to decode from.
        for _ in 0..24 {
            let Next::Cluster(c) = self.next(at, self.size) else { return Found::Missing };
            if let Some(&time) = self.pictures(c).0.first() {
                self.known.insert(time, c.at);
                return Found::Key { at: c.at, time };
            }
            if self.halted() {
                return Found::Unknown;
            }
            at = c.end.unwrap_or(c.data).max(at + 1);
        }
        Found::Missing
    }

    /// Goes on from cluster to cluster when the place is near, and tells whether it was reached.
    fn walk(&mut self, mut low: Cluster, to: i64) -> (Cluster, bool) {
        for _ in 0..200 {
            if to - low.time > 12 * self.second {
                break;
            }
            let Some(next) = self.after(low) else { break };
            if next.time > to {
                return (low, true);
            }
            low = next;
            if self.halted() {
                break;
            }
        }
        (low, false)
    }

    /// A download leaves pieces beyond the place where the film breaks off. Looks for one before `to`
    /// around where it should be, from front to back, as a spinning drive likes it.
    fn beyond(&mut self, low: Cluster, to: i64, high: (u64, i64)) -> Option<Cluster> {
        let from = low.end.unwrap_or(low.data);
        // By the rest of the film, and by the whole of it. Neither is always the better guess.
        let rest = between(low.time, to, high.1, from, high.0);
        let whole = between(self.first.time, to, self.end, self.first.at, self.size);
        let far = (high.0.saturating_sub(from) / 40).clamp(8 * self.step, 32 * self.step);
        let (mut at, end) = (rest.min(whole).saturating_sub(far).max(from), (rest.max(whole) + far).min(high.0));
        // Pieces mostly start at multiples of their size.
        at = at.next_multiple_of(self.step);
        let mut best = None;
        while at < end && !self.halted() {
            let mut some = [0; 4096];
            let n = self.bytes.read_at(&mut some, at);
            if some[..n].iter().any(|b| *b != 0) && let Next::Cluster(c) = self.next(at, end) {
                if c.time > to {
                    // Or the start of a piece right after it.
                    return best.or(Some(c).filter(|c| c.time - to < 10 * self.second));
                }
                best = Some(c);
                at = at.max(c.at);
            }
            at += self.step;
        }
        best
    }

    /// The picture to decode from, for one in this cluster. `sure` when the next cluster is later.
    fn start_for(&mut self, c: Cluster, to: i64, sure: bool) -> Found {
        let (keys, last) = self.pictures(c);
        if !sure && to > last + self.second {
            return Found::Missing;
        }
        if let Some(&time) = keys.iter().rev().find(|k| **k <= to) {
            return Found::Key { at: c.at, time };
        }
        // In the clusters before it, without a hole between.
        let (mut back, mut hole) = (4 << 20, c.time > to);
        while !hole && back <= 256 << 20 && !self.halted() {
            let start = c.at.saturating_sub(back).max(self.first.at);
            let (mut at, mut best) = (start, None);
            while at < c.at && !self.halted() {
                match self.next(at, c.at) {
                    Next::Cluster(k) => {
                        if let Some(&time) = self.pictures(k).0.last() {
                            best = Some(Found::Key { at: k.at, time });
                        }
                        at = k.end.unwrap_or(k.data).max(at + 1);
                    }
                    Next::Hole => {
                        (best, hole) = (None, true);
                        at += self.gap;
                    }
                    Next::Nothing => break,
                }
            }
            if let Some(best) = best {
                return best;
            }
            if start == self.first.at {
                break;
            }
            back *= 4;
        }
        // Or the first one after it.
        let (mut c, mut keys) = (c, keys);
        for _ in 0..8 {
            if let Some(&time) = keys.iter().find(|k| **k > to) {
                return Found::Key { at: c.at, time };
            }
            let Some(next) = self.after(c) else { break };
            (c, keys) = (next, self.pictures(next).0);
        }
        Found::Missing
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;

    /// A film in memory that counts how much of it is read.
    pub struct Film(pub Vec<u8>, pub std::rc::Rc<Cell<usize>>);

    impl Bytes for Film {
        fn read_at(&self, to: &mut [u8], at: u64) -> usize {
            let from = self.0.get(at as usize..).unwrap_or(&[]);
            let n = from.len().min(to.len());
            to[..n].copy_from_slice(&from[..n]);
            self.1.set(self.1.get() + n);
            n
        }
    }

    fn part(id: u64, data: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        out.extend((data.len() as u64 | 1 << 56).to_be_bytes());
        out.extend(data);
        out
    }

    /// A film of 1200 s: a picture each half second, a key picture each 5 s, a cluster each 2 s, and
    /// scenes that take little or much room. Returns the clusters with key pictures too.
    pub fn film(index: bool, sized: bool) -> (Vec<u8>, Vec<(u64, i64)>) {
        let track = [part(0xD7, &[1]), part(0x83, &[1]), part(0x23314F, &1f32.to_be_bytes())].concat();
        let mut inside = part(INFO, &part(0x2AD7B1, &1_000_000u32.to_be_bytes()));
        inside.extend(part(TRACKS, &part(0xAE, &track)));
        if index {
            inside.extend(part(CUES, &[]));
        }
        let mut out = part(HEADER, &[]);
        out.extend((SEGMENT as u32).to_be_bytes());
        out.extend([0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        out.extend(inside);
        let mut keys = Vec::new();
        for c in 0..600i64 {
            let time = c * 2000;
            let mut data = part(0xE7, &(time as u32).to_be_bytes());
            let room = if (50..200).contains(&c) { 9000 } else { 1500 + c % 7 * 200 };
            for i in 0..4i64 {
                let key = (time + i * 500) % 5000 == 0;
                if key {
                    keys.push((out.len() as u64, time + i * 500));
                }
                let mut block = vec![0x81];
                block.extend(((i * 500) as i16).to_be_bytes());
                block.push(if key { 0x80 } else { 0 });
                block.extend((0..room).map(|n| (n * 7 + c) as u8 | 1));
                data.extend(part(0xA3, &block));
            }
            let whole = part(CLUSTER, &data);
            out.extend(&whole[..4]);
            out.extend(if sized { &whole[4..12] } else { &[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF] });
            out.extend(&whole[12..]);
        }
        (out, keys)
    }

    fn places(film: Vec<u8>) -> (Places<Film>, std::rc::Rc<Cell<usize>>) {
        let read = std::rc::Rc::new(Cell::new(0));
        let size = film.len() as u64;
        let mut places = Places::of(Film(film, read.clone()), size, 1200.0).unwrap();
        (places.gap, places.step) = (20_000, 20_000);
        (places, read)
    }

    #[test]
    fn finds_every_place_without_an_index() {
        assert!(Places::of(Film(film(true, true).0, Default::default()), 1 << 20, 1200.0).unwrap().indexed);
        for sized in [true, false] {
            let (film, keys) = film(false, sized);
            let (mut places, _) = places(film);
            for to in (0..1_199_500).step_by(3700) {
                let &(at, time) = keys.iter().rev().find(|k| k.1 <= to).unwrap();
                assert_eq!(places.find(to), Found::Key { at, time }, "at {to}, sized {sized}");
            }
            for round in 0..2 {
                let far = (0..1_190_000).step_by(9300).map(|to| {
                    let Found::Key { at, time } = places.about(to) else { panic!("nothing about {to}") };
                    assert!(keys.contains(&(at, time)), "at {to}, sized {sized}");
                    (time - to).abs()
                });
                let far = far.max().unwrap();
                assert!(far < 60_000, "round {round}: {far}");
            }
        }
    }

    /// `TOOLBOX_FILM=film.mkv TOOLBOX_JUMPS=600,1800 cargo test finds_places_in_a_film -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_places_in_a_film() {
        struct Counted(File, std::rc::Rc<Cell<(usize, usize, u128)>>);
        impl Bytes for Counted {
            fn read_at(&self, to: &mut [u8], at: u64) -> usize {
                let start = std::time::Instant::now();
                let n = self.0.read_at(to, at);
                let (reads, bytes, slowest) = self.1.get();
                self.1.set((reads + 1, bytes + n, slowest.max(start.elapsed().as_millis())));
                n
            }
        }
        let file = File::open(std::env::var("TOOLBOX_FILM").unwrap()).unwrap();
        let (size, count) = (file.metadata().unwrap().len(), std::rc::Rc::new(Cell::new((0, 0, 0))));
        let seconds = std::env::var("TOOLBOX_LENGTH").unwrap().parse().unwrap();
        let mut places = Places::of(Counted(file, count.clone()), size, seconds).expect("it has an index");
        for to in std::env::var("TOOLBOX_JUMPS").unwrap().split(',').map(|t| t.parse::<i64>().unwrap()) {
            count.set((0, 0, 0));
            let start = std::time::Instant::now();
            let found = places.find(to * places.second);
            let (reads, bytes, slowest) = count.get();
            println!("{to} s: {found:?} after {} ms, {reads} reads, {} KB, slowest {slowest} ms", start.elapsed().as_millis(), bytes >> 10);
        }
    }

    #[test]
    fn tells_what_is_missing() {
        let (mut film, keys) = film(false, true);
        // Of the last 700 s only some pieces are there.
        let place = |time: i64| keys.iter().find(|k| k.1 == time).unwrap().0 as usize;
        let size = film.len();
        let island = place(800_000)..place(830_000);
        film[place(500_000)..island.start].fill(0);
        film[island.end..size].fill(0);
        let (mut places, read) = places(film);
        assert_eq!(places.find(400_200), Found::Key { at: place(400_000) as u64, time: 400_000 });
        assert_eq!(places.find(812_000), Found::Key { at: place(810_000) as u64, time: 810_000 });
        read.set(0);
        for to in [530_000, 700_000, 900_000, 1_150_000] {
            assert_eq!(places.find(to), Found::Missing, "at {to}");
        }
        assert!(read.get() < 8 * size, "read {} of {size}", read.get());
    }
}
