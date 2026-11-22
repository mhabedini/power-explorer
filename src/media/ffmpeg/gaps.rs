//! Finds which parts of a film are missing from its file, to show them on the time bar. A download
//! that stopped half way has zeros where nothing arrived, so a few hundred small looks from front to
//! back are enough, and a few more at the edges of what they find.

use super::places::{Bytes, Places};
use std::fs::File;

/// Looks at a file that seems complete, and at one that does not.
const FEW: u64 = 24;
const MANY: u64 = 512;
/// Edges are found to within this many bytes.
const EDGE: u64 = 64 << 10;
/// Looks at each gap, and gaps looked at, to see whether a file is still growing.
const PROBES: u64 = 8;
const MOST_PROBED: usize = 40;

/// What tells the time of a place in the file.
pub enum Clock<B> {
    /// Its clusters.
    Clusters(Box<Places<B>>),
    /// Some places from FFmpeg's index with their times, in seconds.
    Index(Vec<(u64, f64)>),
    /// Nothing, so that the times are about right only.
    Share,
}

/// What is needed to look for gaps, away from the thread that reads.
pub struct Map<B = File> {
    pub bytes: B,
    pub size: u64,
    pub clock: Clock<B>,
    /// Seconds.
    pub length: f64,
    /// Fewer zeros than this are no gap.
    pub least: u64,
    /// Some places where the last search found zeros.
    pub blank: Vec<u64>,
}

impl<B: Bytes> Map<B> {
    fn is_blank(&self, at: u64) -> bool {
        let mut some = [0; 4096];
        let n = self.bytes.read_at(&mut some, at.min(self.size.saturating_sub(4096)));
        some[..n].iter().all(|b| *b == 0)
    }

    /// A quick look. `go_on` is asked before each and may wait; `false` ends it.
    pub fn seems_whole(&mut self, mut go_on: impl FnMut() -> bool) -> bool {
        let part = self.size / FEW;
        let filled = (0..FEW).all(|i| !go_on() || !self.is_blank(part * i + part / 2)) && !self.is_blank(self.size);
        filled && (!go_on() || self.end_of_data(self.size).is_none_or(|end| !self.is_short(end)))
    }

    /// Whether a film whose last picture is at this time was cut off. Few last exactly as they say.
    fn is_short(&self, end: f64) -> bool {
        end < self.length - (self.length * 0.05).max(10.0)
    }

    /// The stretches of zeros in the file.
    fn blanks(&self, go_on: &mut impl FnMut() -> bool) -> Option<Vec<(u64, u64)>> {
        let step = (self.size / MANY).max(EDGE);
        let mut all: Vec<(u64, u64)> = Vec::new();
        let mut start = None;
        let mut at = 0;
        // Between a look with data and one without lies an edge.
        let edge = |mut one: u64, mut other: u64, blank: bool, go_on: &mut dyn FnMut() -> bool| {
            while other - one > EDGE && go_on() {
                let middle = one + (other - one) / 2;
                if self.is_blank(middle) == blank { other = middle } else { one = middle }
            }
            // The side with the zeros, so that no data is left out.
            if blank { other } else { one }
        };
        while at < self.size {
            if !go_on() {
                return None;
            }
            match (self.is_blank(at), start) {
                (true, None) => start = Some(if at == 0 { 0 } else { edge(at - step, at, true, go_on) }),
                (false, Some(from)) => {
                    all.push((from, edge(at - step, at, false, go_on)));
                    start = None;
                }
                _ => {}
            }
            at += step;
        }
        if let Some(from) = start {
            all.push((from, self.size));
        }
        all.retain(|g| g.1 - g.0 >= self.least);
        go_on().then_some(all)
    }

    /// The missing parts of the film in seconds, in order. `None` when it was told to end.
    pub fn gaps(&mut self, mut go_on: impl FnMut() -> bool) -> Option<Vec<(f64, f64)>> {
        if let Clock::Clusters(places) = &mut self.clock {
            places.forget();
        }
        let blanks = self.blanks(&mut go_on)?;
        // Its first bytes, where a download goes on, and some between, as torrents come in pieces.
        let some = |&(from, until): &(u64, u64)| (0..PROBES).map(move |i| (from + EDGE).min(until) + until.saturating_sub(from + EDGE) / PROBES * i);
        self.blank = blanks.iter().take(MOST_PROBED).flat_map(some).filter(|at| self.is_blank(*at)).collect();
        let mut all: Vec<(f64, f64)> = Vec::new();
        let mut open: Option<f64> = None;
        for (i, &(from, until)) in blanks.iter().enumerate() {
            if !go_on() {
                return None;
            }
            let next = blanks.get(i + 1).map_or(self.size, |g| g.0);
            let start = match open.take() {
                Some(start) => start,
                None => match self.end_of_data(from) {
                    Some(end) if all.last().is_none_or(|g| end > g.1) => end,
                    // Nothing that could be shown lies between it and the gap before.
                    _ => all.pop().map_or(self.share(from), |g| g.0),
                },
            };
            match self.start_of_data(until, next) {
                Some(end) if end > start => all.push((start, end)),
                Some(_) => {}
                // Too little lies between this gap and the next to be shown.
                None => open = Some(start),
            }
        }
        // What was cut off, or comes after the last zeros without being shown.
        let end = open.or_else(|| self.end_of_data(self.size)).unwrap_or(self.length);
        if open.is_some() || self.is_short(end) {
            all.push((end, self.length));
        }
        Some(all)
    }

    /// Whether something came since the last search, as while the file is still downloaded.
    pub fn has_grown(&self) -> bool {
        self.blank.iter().any(|at| !self.is_blank(*at))
    }

    fn share(&self, at: u64) -> f64 {
        at as f64 / self.size.max(1) as f64 * self.length
    }

    /// The time of the last picture before a place.
    fn end_of_data(&mut self, at: u64) -> Option<f64> {
        let share = self.share(at);
        let time = match &mut self.clock {
            Clock::Clusters(places) => places.time_before(at)?,
            Clock::Index(index) => match index.partition_point(|e| e.0 < at) {
                0 => 0.0,
                n if n == index.len() => self.length,
                n => index[n - 1].1,
            },
            Clock::Share => share,
        };
        Some(time.clamp(0.0, self.length))
    }

    /// The time of the first picture from a place on, if there is one before `until`.
    fn start_of_data(&mut self, at: u64, until: u64) -> Option<f64> {
        let share = self.share(at);
        if at >= self.size {
            return None;
        }
        match &mut self.clock {
            Clock::Clusters(places) => places.time_from(at, until),
            Clock::Index(index) => index.get(index.partition_point(|e| e.0 < at)).filter(|e| e.0 < until).map(|e| e.1),
            Clock::Share => Some(share),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::places::tests::{Film, film};
    use super::*;

    fn map(bytes: Vec<u8>, clock: Clock<Film>) -> Map<Film> {
        let size = bytes.len() as u64;
        Map { bytes: Film(bytes, Default::default()), size, clock, length: 1200.0, least: 100_000, blank: Vec::new() }
    }

    #[test]
    fn shows_what_is_missing() {
        let (mut bytes, keys) = film(false, true);
        let place = |time: i64| keys.iter().find(|k| k.1 == time).unwrap().0 as usize;
        let size = bytes.len();
        let index: Vec<(u64, f64)> = keys.iter().map(|k| (k.0, k.1 as f64 / 1000.0)).collect();
        let clusters = |b: &Vec<u8>| Clock::Clusters(Box::new(Places::of(Film(b.clone(), Default::default()), b.len() as u64, 1200.0).unwrap()));

        // Nothing is missing.
        let mut whole = map(bytes.clone(), clusters(&bytes));
        assert!(whole.seems_whole(|| true));
        assert_eq!(whole.gaps(|| true), Some(vec![]));

        // Two parts are missing, the second up to the end.
        bytes[place(300_000)..place(500_000)].fill(0);
        bytes[place(800_000)..size].fill(0);
        for clock in [clusters(&bytes), Clock::Index(index)] {
            let mut map = map(bytes.clone(), clock);
            assert!(!map.seems_whole(|| true));
            let gaps = map.gaps(|| true).unwrap();
            let want = [(300.0, 500.0), (800.0, 1200.0)];
            assert_eq!(gaps.len(), 2, "{gaps:?}");
            for (is, want) in gaps.iter().zip(want) {
                // An edge is found to within some bytes, which are a few seconds in this small film.
                assert!((is.0 - want.0).abs() < 25.0 && (is.1 - want.1).abs() < 25.0, "{gaps:?}");
            }
            assert_eq!(map.gaps(|| false), None);
        }

        // The download goes on, and the gap gets smaller with it.
        let (whole, _) = film(false, true);
        let mut growing = whole.clone();
        growing[place(300_000)..].fill(0);
        let mut fuller = self::map(growing.clone(), clusters(&growing));
        let before = fuller.gaps(|| true).unwrap();
        assert!(!fuller.has_grown() && (before[0].0 - 300.0).abs() < 25.0, "{before:?}");
        fuller.bytes.0[..place(700_000)].copy_from_slice(&whole[..place(700_000)]);
        if let Clock::Clusters(places) = &mut fuller.clock {
            **places = Places::of(Film(fuller.bytes.0.clone(), Default::default()), size as u64, 1200.0).unwrap();
        }
        assert!(fuller.has_grown());
        let after = fuller.gaps(|| true).unwrap();
        assert!(after.len() == 1 && (after[0].0 - 700.0).abs() < 25.0 && !fuller.has_grown(), "{after:?}");

        // A small piece between two gaps, from the middle of a cluster on.
        let (mut some, piece) = (film(false, true).0, place(700_000) + 500..place(700_000) + 200_000);
        some[place(500_000)..piece.start].fill(0);
        some[piece.end..size].fill(0);
        let mut map = map(some.clone(), clusters(&some));
        if let Clock::Clusters(places) = &mut map.clock {
            places.gap = 4096;
        }
        let gaps = map.gaps(|| true).unwrap();
        assert_eq!(gaps.len(), 2, "{gaps:?}");
        assert!((gaps[0].1 - 702.0).abs() < 3.0 && (720.0..780.0).contains(&gaps[1].0), "{gaps:?}");

        // Cut off at 300 s.
        let cut = bytes[..place(300_000)].to_vec();
        let mut short = self::map(cut.clone(), clusters(&cut));
        assert!(!short.seems_whole(|| true));
        let gaps = short.gaps(|| true).unwrap();
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].0 - 300.0).abs() < 5.0 && gaps[0].1 == 1200.0, "{gaps:?}");
    }

    /// `TOOLBOX_FILM=film.mkv cargo test shows_gaps_of_a_film -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn shows_gaps_of_a_film() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let input = super::super::Input::open(&std::env::var("TOOLBOX_FILM").unwrap(), &stop).unwrap();
        let mut map = input.map(&std::env::var("TOOLBOX_FILM").unwrap()).expect("no film");
        let start = std::time::Instant::now();
        println!("seems whole: {} after {} ms", map.seems_whole(|| true), start.elapsed().as_millis());
        let gaps = map.gaps(|| true).unwrap();
        println!("{} gaps after {} ms", gaps.len(), start.elapsed().as_millis());
        for (a, b) in gaps {
            println!("  {}:{:04.1} to {}:{:04.1}", a as u64 / 60, a % 60.0, b as u64 / 60, b % 60.0);
        }
    }
}
