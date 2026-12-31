//! Voices and pictures of cameras as they go over the network: cut into pieces that fit into a packet, and put
//! together again. What is lost is not sent anew, as it would come too late. The same is in `lib/room/wire.dart`
//! of the phone app, and it is described in docs/design/watch-together.md.

use std::collections::BTreeMap;

pub const SOUND: u8 = 1;
pub const PICTURE: u8 = 2;
/// A picture that needs no other.
pub const KEY: u8 = 3;
/// "Send me one of those": pictures were lost.
pub const ASK: u8 = 9;

/// AAC with one channel at 48 000 Hz, 1024 samples each.
pub const AAC: u8 = 1;
pub const H264: u8 = 2;

const HEAD: usize = 12;
const PIECE: usize = 1000;
/// The largest picture that is taken.
const PIECES: usize = 200;

/// A stretch of sound or a picture, packed.
#[derive(Clone, Debug, PartialEq)]
pub struct Bit {
    pub what: u8,
    pub codec: u8,
    /// How often the picture is to be turned by 90 degrees, clockwise.
    pub turn: u8,
    /// Counts the sounds and the pictures of one person, each for themselves.
    pub number: u32,
    /// Milliseconds of the sender's clock.
    pub time: u32,
    pub bytes: Vec<u8>,
}

pub fn split(bit: &Bit) -> Vec<Vec<u8>> {
    let pieces = bit.bytes.len().div_ceil(PIECE).max(1);
    if pieces > PIECES {
        return Vec::new();
    }
    let piece = |i: usize| {
        let mut out = vec![bit.what, bit.codec | bit.turn << 4];
        out.extend(bit.number.to_be_bytes());
        out.extend([i as u8, pieces as u8]);
        out.extend(bit.time.to_be_bytes());
        out.extend(&bit.bytes[i * PIECE..bit.bytes.len().min((i + 1) * PIECE)]);
        out
    };
    (0..pieces).map(piece).collect()
}

struct Parts {
    first: Bit,
    pieces: Vec<Option<Vec<u8>>>,
}

impl Parts {
    fn is_whole(&self) -> bool {
        self.pieces.iter().all(Option::is_some)
    }

    fn join(mut self) -> Bit {
        self.first.bytes = self.pieces.into_iter().flatten().flatten().collect();
        self.first
    }
}

/// Puts the sounds, or the pictures, of one person together and in order.
#[derive(Default)]
pub struct Joiner {
    parts: BTreeMap<u32, Parts>,
    next: Option<u32>,
    /// A key came and nothing was lost since, so that the next picture can be unpacked.
    open: bool,
}

/// What a joiner gives.
#[derive(Debug, PartialEq)]
pub enum Out {
    Whole(Bit),
    /// So many stretches of sound never came.
    Lost(u32),
    /// The sender is to be asked for a key.
    Ask,
}

impl Joiner {
    pub fn take(&mut self, piece: &[u8]) -> Vec<Out> {
        let mut out = Vec::new();
        if piece.len() < HEAD {
            return out;
        }
        let number = |at: usize| u32::from_be_bytes([piece[at], piece[at + 1], piece[at + 2], piece[at + 3]]);
        let (what, n, i, pieces) = (piece[0], number(2), piece[6] as usize, piece[7] as usize);
        let bytes = &piece[HEAD..];
        let sound = what == SOUND;
        if i >= pieces || pieces > PIECES || bytes.len() > PIECE + 200 || !matches!(what, SOUND | PICTURE | KEY) {
            return out;
        }
        let next = *self.next.get_or_insert(n);
        // Too late, or from someone who began to count anew.
        if n < next || n > next.saturating_add(100_000) {
            return out;
        }
        let first = Bit { what, codec: piece[1] & 15, turn: piece[1] >> 4 & 3, number: n, time: number(8), bytes: Vec::new() };
        let parts = self.parts.entry(n).or_insert_with(|| Parts { first, pieces: vec![None; pieces] });
        if let Some(place) = parts.pieces.get_mut(i) {
            place.get_or_insert_with(|| bytes.to_vec());
        }
        loop {
            let next = self.next.unwrap_or(n);
            if self.parts.get(&next).is_some_and(Parts::is_whole) {
                let Some(bit) = self.parts.remove(&next).map(Parts::join) else { break };
                self.next = Some(next + 1);
                self.open |= bit.what == KEY;
                out.push(if sound || self.open { Out::Whole(bit) } else { Out::Ask });
                continue;
            }
            // A few may still come, in another order.
            let waits = self.parts.range(next + 1..).filter(|p| p.1.is_whole()).count();
            let key = self.parts.iter().find(|p| p.1.first.what == KEY && p.1.is_whole()).map(|p| *p.0);
            let to = if sound {
                if waits < 3 { break }
                self.parts.iter().find(|p| p.1.is_whole()).map(|p| *p.0).unwrap_or(next)
            } else if let Some(key) = key {
                key
            } else {
                if waits < 3 { break }
                self.open = false;
                out.push(Out::Ask);
                self.parts.keys().next_back().map_or(next, |last| last + 1)
            };
            if sound && to > next {
                out.push(Out::Lost(to - next));
            }
            self.parts.retain(|n, _| *n >= to);
            self.next = Some(to);
        }
        // Halves of pictures must not pile up.
        while self.parts.len() > 32 {
            self.parts.pop_first();
        }
        out.dedup_by(|a, b| *a == Out::Ask && *b == Out::Ask);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit(what: u8, number: u32, size: usize) -> Bit {
        Bit { what, codec: if what == SOUND { AAC } else { H264 }, turn: 3, number, time: number * 21, bytes: (0..size).map(|i| (i as u32 + number) as u8).collect() }
    }

    fn numbers(out: &[Out]) -> Vec<i64> {
        out.iter().map(|o| match o { Out::Whole(b) => b.number as i64, Out::Lost(n) => -(*n as i64), Out::Ask => -100 }).collect()
    }

    #[test]
    fn a_picture_is_cut_and_joined() {
        let key = bit(KEY, 70_000, 2500);
        let mut pieces = split(&key);
        assert!(pieces.len() == 3 && pieces.iter().all(|p| p.len() <= 1012));
        pieces.reverse();
        let mut joiner = Joiner::default();
        let out: Vec<Out> = pieces.iter().flat_map(|p| joiner.take(p)).collect();
        assert_eq!(out, [Out::Whole(key)]);
        // What makes no sense does no harm.
        for cut in 0..20 {
            joiner.take(&pieces[0][..cut]);
        }
        joiner.take(&[KEY, 2, 0, 0, 0, 0, 7, 3, 0, 0, 0, 0, 1]);
        joiner.take(&[77; 60]);
    }

    #[test]
    fn sounds_that_are_lost_are_told() {
        let mut j = Joiner::default();
        let mut give = |n: u32| numbers(&j.take(&split(&bit(SOUND, n, 180))[0]));
        assert_eq!(give(5), [5]);
        assert_eq!(give(7), Vec::<i64>::new());
        assert_eq!(give(6), [6, 7]);
        assert_eq!(give(7), Vec::<i64>::new(), "a copy");
        assert_eq!((give(10), give(11), give(12)), (vec![], vec![], vec![-2, 10, 11, 12]));
        assert_eq!(give(8), Vec::<i64>::new());
    }

    #[test]
    fn after_a_lost_picture_a_key_is_asked_for() {
        let mut j = Joiner::default();
        let mut give = |what: u8, n: u32| numbers(&split(&bit(what, n, 300)).iter().flat_map(|p| j.take(p)).collect::<Vec<_>>());
        assert_eq!(give(PICTURE, 3), [-100], "it came in the middle");
        assert_eq!((give(KEY, 4), give(PICTURE, 5)), (vec![4], vec![5]));
        assert_eq!((give(PICTURE, 7), give(PICTURE, 8)), (vec![], vec![]));
        assert_eq!(give(PICTURE, 9), [-100]);
        assert_eq!(give(PICTURE, 10), [-100], "still without a key");
        assert_eq!((give(PICTURE, 12), give(KEY, 13), give(PICTURE, 14)), (vec![], vec![13], vec![14]));
    }
}
