//! What goes between two people inside the sealed packets: loose messages that may be lost, and a
//! stream of messages that all arrive, in order. It knows nothing of the network or of the clock.

use super::keys::ROOM;
use std::collections::{BTreeMap, VecDeque};

/// Bytes of the stream in one packet.
const PIECE: usize = 1100;
/// Pieces that are under way at once, and that are kept when they come early.
const WINDOW: usize = 32;
const EARLY: u32 = 64;
/// The longest message.
pub const LONGEST: usize = 32 << 10;
/// Pieces that wait, for someone who does not listen.
const WAITING: usize = 512;
const HEAD: usize = 8;
const LOOSE: u8 = 1;
const STREAM: u8 = 2;
/// Voices and cameras. Versions from before the talk skip it.
const MEDIA: u8 = 3;
/// Pieces of these that wait. More come only when nobody sends them on, and then they are old.
const MEDIA_WAITING: usize = 160;

struct Piece {
    number: u32,
    last: bool,
    bytes: Vec<u8>,
    sent: Option<u64>,
    tries: u32,
}

#[derive(Default)]
pub struct Pipe {
    /// The first ones are under way, and the rest wait.
    out: VecDeque<Piece>,
    numbered: u32,
    /// The number after the last piece that was ever sent.
    sent_to: u32,
    loose: VecDeque<Vec<u8>>,
    media: VecDeque<Vec<u8>>,
    /// Voices and cameras that came.
    pub came: Vec<Vec<u8>>,
    /// The number of the next piece that is expected.
    next: u32,
    early: BTreeMap<u32, (bool, Vec<u8>)>,
    whole: Vec<u8>,
    /// The other is to hear what came.
    owes: bool,
    /// How long an answer takes, in milliseconds. 0 when it is not known.
    pub trip: u64,
}

/// The other does not keep to the rules.
#[derive(Debug, PartialEq)]
pub struct Foul;

fn number(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

impl Pipe {
    /// Puts a message in the stream. False when too much waits already.
    pub fn send(&mut self, message: &[u8]) -> bool {
        let pieces = message.len().div_ceil(PIECE).max(1);
        if message.len() > LONGEST || self.out.len() + pieces > WAITING {
            return false;
        }
        for i in 0..pieces {
            let bytes = message[i * PIECE..message.len().min((i + 1) * PIECE)].to_vec();
            self.out.push_back(Piece { number: self.numbered, last: i + 1 == pieces, bytes, sent: None, tries: 0 });
            self.numbered = self.numbered.wrapping_add(1);
        }
        true
    }

    pub fn send_loose(&mut self, message: &[u8]) {
        if message.len() <= PIECE && self.loose.len() < 16 {
            self.loose.push_back(message.to_vec());
        }
    }

    pub fn send_media(&mut self, piece: &[u8]) {
        if piece.len() <= PIECE && self.media.len() < MEDIA_WAITING {
            self.media.push_back(piece.to_vec());
        }
    }

    /// Takes what a packet held, and gives the messages that are whole.
    pub fn take(&mut self, inside: &[u8]) -> Result<Vec<Vec<u8>>, Foul> {
        let (next, later) = (number(inside).ok_or(Foul)?, number(&inside[4..]).ok_or(Foul)?);
        self.confirm(next, later);
        let mut found = Vec::new();
        let mut rest = &inside[HEAD..];
        while !rest.is_empty() {
            let [kind, a, b, ref more @ ..] = *rest else { return Err(Foul) };
            let length = u16::from_be_bytes([a, b]) as usize;
            let part = more.get(..length).ok_or(Foul)?;
            rest = &more[length..];
            match kind {
                LOOSE => found.push(part.to_vec()),
                STREAM => self.take_piece(part, &mut found)?,
                MEDIA => self.came.push(part.to_vec()),
                // Of a later version.
                _ => {}
            }
        }
        Ok(found)
    }

    fn take_piece(&mut self, part: &[u8], found: &mut Vec<Vec<u8>>) -> Result<(), Foul> {
        let (n, last) = (number(part).ok_or(Foul)?, *part.get(4).ok_or(Foul)? == 1);
        self.owes = true;
        // Behind what is expected it is far ahead, as the numbers go round.
        if n.wrapping_sub(self.next) < EARLY {
            self.early.entry(n).or_insert_with(|| (last, part[5..].to_vec()));
        }
        while let Some((last, bytes)) = self.early.remove(&self.next) {
            self.next = self.next.wrapping_add(1);
            self.whole.extend(bytes);
            if self.whole.len() > LONGEST {
                return Err(Foul);
            }
            if last {
                found.push(std::mem::take(&mut self.whole));
            }
        }
        Ok(())
    }

    fn confirm(&mut self, next: u32, later: u32) {
        let Some(first) = self.out.front().map(|p| p.number) else { return };
        // Nobody can confirm what was not sent.
        if next.wrapping_sub(first) > self.sent_to.wrapping_sub(first) {
            return;
        }
        let end = next.wrapping_sub(first);
        self.out.retain(|p| p.number.wrapping_sub(first) >= end);
        self.out.retain(|p| {
            let past = p.number.wrapping_sub(next.wrapping_add(1));
            !(p.sent.is_some() && past < 32 && later >> past & 1 == 1)
        });
    }

    /// What is to be sent now, each to be sealed as a packet.
    pub fn give(&mut self, now: u64) -> Vec<Vec<u8>> {
        let mut parts: VecDeque<Vec<u8>> = self.loose.drain(..).map(|l| part(LOOSE, &[&l])).collect();
        parts.extend(self.media.drain(..).map(|m| part(MEDIA, &[&m])));
        let patience = (2 * self.trip).clamp(200, 1500);
        // Confirmed ones in the middle are gone from the list, so the window goes by number.
        let first = self.out.front().map_or(0, |p| p.number);
        for p in self.out.iter_mut().take_while(|p| p.number.wrapping_sub(first) < WINDOW as u32) {
            let due = p.sent.is_none_or(|at| now >= at + (patience << p.tries.min(4).saturating_sub(1)).min(3000));
            if due {
                if p.sent.is_none() {
                    self.sent_to = p.number.wrapping_add(1);
                }
                (p.sent, p.tries) = (Some(now), p.tries + 1);
                parts.push_back(part(STREAM, &[&p.number.to_be_bytes(), &[p.last as u8], &p.bytes]));
            }
        }
        if parts.is_empty() && !std::mem::take(&mut self.owes) {
            return Vec::new();
        }
        self.owes = false;
        let mut head = self.next.to_be_bytes().to_vec();
        let later = self.early.keys().fold(0u32, |bits, n| match n.wrapping_sub(self.next.wrapping_add(1)) {
            past @ 0..32 => bits | 1 << past,
            _ => bits,
        });
        head.extend(later.to_be_bytes());
        let mut packets = vec![head.clone()];
        for part in parts {
            if packets.last().is_some_and(|p| p.len() + part.len() > ROOM) {
                packets.push(head.clone());
            }
            packets.last_mut().expect("there is one").extend(part);
        }
        packets
    }

    /// Everything that was sent has arrived.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }
}

fn part(kind: u8, of: &[&[u8]]) -> Vec<u8> {
    let length: usize = of.iter().map(|p| p.len()).sum();
    let mut out = vec![kind];
    out.extend((length as u16).to_be_bytes());
    of.iter().for_each(|p| out.extend(*p));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look like chance, and are the same each time.
    fn dice(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    /// A line that loses a third of the packets, doubles some and changes their order.
    #[test]
    fn everything_arrives_in_order_over_a_bad_line() {
        let (mut a, mut b, mut seed) = (Pipe::default(), Pipe::default(), 7);
        // The numbers go round.
        (a.numbered, a.sent_to, b.next) = (u32::MAX - 20, u32::MAX - 20, u32::MAX - 20);
        let messages: Vec<Vec<u8>> = (0..60).map(|i| vec![i as u8; (i * 97) % 5000]).collect();
        let mut came: Vec<Vec<u8>> = Vec::new();
        messages.iter().for_each(|m| assert!(a.send(m)));
        let mut under_way: Vec<(bool, Vec<u8>)> = Vec::new();
        for now in (0..200_000).step_by(20) {
            under_way.extend(a.give(now).into_iter().map(|p| (true, p)));
            under_way.extend(b.give(now).into_iter().map(|p| (false, p)));
            for _ in 0..under_way.len() / 2 + 1 {
                if under_way.is_empty() {
                    break;
                }
                let (to_b, packet) = under_way.swap_remove(dice(&mut seed) as usize % under_way.len());
                assert!(packet.len() <= ROOM);
                match dice(&mut seed) % 6 {
                    0 | 1 => continue,
                    2 => under_way.push((to_b, packet.clone())),
                    _ => {}
                }
                if to_b { came.extend(b.take(&packet).unwrap()) } else { assert!(a.take(&packet).unwrap().is_empty()) }
            }
            if came.len() == messages.len() && a.is_empty() {
                break;
            }
        }
        assert!(came == messages, "{} of {}", came.len(), messages.len());
        assert!(a.is_empty());
    }

    #[test]
    fn loose_ones_go_once() {
        let (mut a, mut b) = (Pipe::default(), Pipe::default());
        a.send_loose(b"tick");
        let packets = a.give(0);
        assert_eq!(b.take(&packets[0]), Ok(vec![b"tick".to_vec()]));
        assert!(a.give(5000).is_empty() && b.give(5000).is_empty());
    }

    #[test]
    fn rubbish_does_no_harm() {
        let mut seed = 3;
        for _ in 0..20_000 {
            let length = dice(&mut seed) as usize % 60;
            let packet: Vec<u8> = (0..length).map(|i| if i < 8 { 0 } else { (dice(&mut seed) % 4) as u8 }).collect();
            let mut pipe = Pipe::default();
            pipe.send(b"x");
            let _ = pipe.take(&packet);
        }
        // Someone who sends without end what is never whole.
        let mut pipe = Pipe::default();
        let foul = (0..100u32).any(|n| {
            let piece = part(STREAM, &[&n.to_be_bytes(), &[0], &[1; 1000]]);
            pipe.take(&[&[0; 8][..], &piece].concat()) == Err(Foul)
        });
        assert!(foul);
        // Someone who confirms what was never sent.
        let mut pipe = Pipe::default();
        pipe.send(b"kept");
        let _ = pipe.take(&[0, 0, 0, 9, 255, 255, 255, 255]);
        assert_eq!(pipe.give(0).len(), 1);
    }
}
