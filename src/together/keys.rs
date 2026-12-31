//! The room link, and what is made from the secret in it: see "Protocol" in docs/design/watch-together.md.

use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use std::net::SocketAddr;

const SALT: &[u8] = b"watch-together 1";
const START: &str = "watchtogether:";
/// The longest packet, so that no router on the way cuts it in two.
pub const LONGEST: usize = 1200;
const TAG: usize = 16;
/// The first byte of a hello, and of data.
pub const HELLO: u8 = 1;
pub const DATA: u8 = 2;
const DATA_HEAD: usize = 13;

/// How many bytes a data packet has room for.
pub const ROOM: usize = LONGEST - DATA_HEAD - TAG;

pub type Member = [u8; 8];

struct Long(usize);

impl KeyType for Long {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive<const N: usize>(salt: &[u8], from: &[u8], info: &[&[u8]]) -> [u8; N] {
    let mut out = [0; N];
    // It fails only for lengths that are not asked for here.
    let _ = Salt::new(HKDF_SHA256, salt).extract(from).expand(info, Long(N)).and_then(|o| o.fill(&mut out));
    out
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    SystemRandom::new().fill(&mut out).expect("Windows gives random numbers");
    out
}

fn sealer(key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("32 bytes"))
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn write_letters(bytes: &[u8]) -> String {
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        (0..=three.len()).for_each(|i| out.push(LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char));
    }
    out
}

fn read_letters(text: &str) -> Option<[u8; 16]> {
    let mut out = Vec::new();
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes() {
        held = held << 6 | LETTERS.iter().position(|l| *l == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    // What is left over must be nothing, so that a key is written in one way only.
    (held & ((1 << bits) - 1) == 0).then_some(())?;
    out.try_into().ok()
}

/// In somebody's home network.
fn is_near(at: &SocketAddr) -> bool {
    matches!(at, SocketAddr::V4(a) if a.ip().is_private()) && at.port() >= 1024
}

/// What a room is known by. Whoever has it is in.
#[derive(Clone, PartialEq)]
pub struct Secret([u8; 16]);

/// It never stands in a report of an error.
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

impl Secret {
    pub fn new() -> Self {
        Self(random())
    }

    pub fn from(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn link(&self) -> String {
        format!("{START}//join/1/{}", write_letters(&self.0))
    }

    /// Finds the link of a room in a text, as other words often come with it. An error is a link that
    /// is not whole or from a newer version.
    pub fn read(text: &str) -> Option<Result<Self, &'static str>> {
        let at = text.to_ascii_lowercase().find(START)?;
        let rest = text[at + START.len()..].trim_start_matches('/');
        let word: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_/".contains(*c)).collect();
        let mut parts = word.trim_end_matches('/').split('/');
        Some(match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("join"), Some("1"), Some(key), None) => read_letters(key).map(Self).ok_or("This room link is not complete. Copy all of it."),
            (Some("join"), Some(v), Some(_), _) if v != "1" => Err("This room was made by a newer version. Update Power Explorer to join it."),
            _ => Err("This room link is not complete. Copy all of it."),
        })
    }

    /// The addresses in the home network that stand behind the key, for someone in the same home. Only such ones: a
    /// link must not send anybody elsewhere.
    pub fn near(text: &str) -> Vec<SocketAddr> {
        let Some(at) = text.to_ascii_lowercase().find(START) else { return Vec::new() };
        let word: String = text[at..].chars().take_while(|c| !c.is_whitespace()).take(400).collect();
        let list = word.split_once("?at=").map_or("", |w| w.1);
        list.split(',').filter_map(|a| a.parse::<SocketAddr>().ok()).filter(|a| is_near(a)).take(6).collect()
    }

    /// The link with the addresses of this device.
    pub fn link_at(&self, own: &[SocketAddr]) -> String {
        let list: Vec<String> = own.iter().filter(|a| is_near(a)).take(6).map(|a| a.to_string()).collect();
        if list.is_empty() { self.link() } else { format!("{}?at={}", self.link(), list.join(",")) }
    }

    /// The number under which the people of the room look for each other.
    pub fn place(&self) -> [u8; 20] {
        derive(SALT, &self.0, &[b"place"])
    }

    pub fn hellos(&self) -> Hellos {
        Hellos { hello: sealer(&derive(SALT, &self.0, &[b"hello"])), mix: derive(SALT, &self.0, &[b"mix"]) }
    }
}

/// What a hello says.
#[derive(Debug, Clone, PartialEq)]
pub struct Hello {
    pub member: Member,
    /// All zeros: "say hello to me".
    pub key: [u8; 32],
    pub echo: [u8; 32],
}

/// Reads and writes hellos.
pub struct Hellos {
    hello: LessSafeKey,
    mix: [u8; 32],
}

const VERSION: u8 = 1;
const HELLO_INSIDE: usize = 1 + 8 + 32 + 32 + 8;

impl Hellos {
    pub fn write(&self, hello: &Hello) -> Vec<u8> {
        self.write_with(hello, random())
    }

    fn write_with(&self, hello: &Hello, nonce: [u8; 12]) -> Vec<u8> {
        let mut inside = vec![VERSION];
        inside.extend(hello.member);
        inside.extend(hello.key);
        inside.extend(hello.echo);
        inside.extend([0; 8]);
        let _ = self.hello.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from([HELLO]), &mut inside);
        [&[HELLO][..], &nonce, &inside].concat()
    }

    /// `None` when it is not from someone with the link. An error is another version.
    pub fn read(&self, packet: &[u8]) -> Option<Result<Hello, u8>> {
        if packet.len() < 1 + 12 + 1 + TAG || packet.len() > 300 || packet[0] != HELLO {
            return None;
        }
        let mut inside = packet[13..].to_vec();
        let nonce = Nonce::try_assume_unique_for_key(&packet[1..13]).ok()?;
        let inside = self.hello.open_in_place(nonce, Aad::from([HELLO]), &mut inside).ok()?;
        if inside[0] != VERSION || inside.len() != HELLO_INSIDE {
            return Some(Err(inside[0]));
        }
        Some(Ok(Hello { member: inside[1..9].try_into().ok()?, key: inside[9..41].try_into().ok()?, echo: inside[41..73].try_into().ok()? }))
    }

    /// The keys between two people. It uses up one's own private key.
    pub fn agree(&self, own: Pair, other: &[u8; 32]) -> Option<Seal> {
        let public = own.public;
        agreement::agree_ephemeral(own.private, &UnparsedPublicKey::new(&X25519, other), |shared| self.seal(shared, &public, other)).ok()
    }

    fn seal(&self, shared: &[u8], own: &[u8; 32], other: &[u8; 32]) -> Seal {
        let (low, high) = if own < other { (own, other) } else { (other, own) };
        let all: [u8; 72] = derive(&self.mix, shared, &[b"keys", low, high]);
        let key = |at: usize| all[at..at + 32].try_into().expect("32 bytes");
        let tag = |at: usize| all[at..at + 4].try_into().expect("4 bytes");
        let (up, down) = ((sealer(&key(0)), tag(64)), (sealer(&key(32)), tag(68)));
        let (out, back) = if own < other { (up, down) } else { (down, up) };
        Seal { out: out.0, out_tag: out.1, back: back.0, back_tag: back.1, sent: 0, newest: 0, seen: 0 }
    }
}

/// A key pair for one connection.
pub struct Pair {
    private: EphemeralPrivateKey,
    pub public: [u8; 32],
}

impl Pair {
    pub fn new() -> Self {
        let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).expect("Windows gives random numbers");
        let public = private.compute_public_key().expect("X25519 always has one").as_ref().try_into().expect("32 bytes");
        Self { private, public }
    }
}

/// Seals what goes to one person, and opens what comes from there.
pub struct Seal {
    out: LessSafeKey,
    out_tag: [u8; 4],
    back: LessSafeKey,
    /// Stands in the packets that come.
    pub back_tag: [u8; 4],
    sent: u64,
    newest: u64,
    /// Which of the 64 before the newest have come.
    seen: u64,
}

fn counted(n: u64) -> Nonce {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&n.to_be_bytes());
    Nonce::assume_unique_for_key(nonce)
}

impl Seal {
    /// The smaller of the two tags, which both sides know this connection by.
    pub fn mark(&self) -> [u8; 4] {
        self.out_tag.min(self.back_tag)
    }

    pub fn close(&mut self, inside: &[u8]) -> Vec<u8> {
        self.sent += 1;
        let mut packet = vec![DATA];
        packet.extend(self.out_tag);
        packet.extend(self.sent.to_be_bytes());
        let mut sealed = inside.to_vec();
        let _ = self.out.seal_in_place_append_tag(counted(self.sent), Aad::from(&packet[..]), &mut sealed);
        packet.extend(sealed);
        packet
    }

    /// `None` for anything that is not from the other, or came before.
    pub fn open(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if packet.len() < DATA_HEAD + TAG || packet[0] != DATA || packet[1..5] != self.back_tag {
            return None;
        }
        let (head, sealed) = packet.split_at(DATA_HEAD);
        let n = u64::from_be_bytes(head[5..].try_into().ok()?);
        let age = self.newest.saturating_sub(n);
        if n == 0 || n <= self.newest && (age >= 64 || self.seen >> age & 1 == 1) {
            return None;
        }
        let mut inside = sealed.to_vec();
        let length = self.back.open_in_place(counted(n), Aad::from(head), &mut inside).ok()?.len();
        inside.truncate(length);
        if n > self.newest {
            let step = n - self.newest;
            self.seen = if step >= 64 { 0 } else { self.seen << step } | 1;
            self.newest = n;
        } else {
            self.seen |= 1 << age;
        }
        Some(inside)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair_of_seals(secret: &Secret) -> (Seal, Seal) {
        let (a, b, hellos) = (Pair::new(), Pair::new(), secret.hellos());
        let (pa, pb) = (a.public, b.public);
        (hellos.agree(a, &pb).unwrap(), hellos.agree(b, &pa).unwrap())
    }

    #[test]
    fn the_link_holds_the_secret() {
        let secret = Secret::from(*b"0123456789abcdef");
        assert_eq!(secret.link(), "watchtogether://join/1/MDEyMzQ1Njc4OWFiY2RlZg");
        for text in [secret.link(), format!("Come and watch!\n{}\nsee you", secret.link()), secret.link().replace("watch", "Watch") + "/"] {
            assert!(Secret::read(&text) == Some(Ok(secret.clone())), "{text}");
        }
        assert!(Secret::read("https://example.com").is_none());
        for wrong in ["watchtogether://join/1/MDEy", "watchtogether://join/2/MDEyMzQ1Njc4OWFiY2RlZg", "watchtogether:", "watchtogether://join/1/MDEyMzQ1Njc4OWFiY2RlZh"] {
            assert!(matches!(Secret::read(wrong), Some(Err(_))), "{wrong}");
        }
        for _ in 0..50 {
            let secret = Secret::new();
            assert!(Secret::read(&secret.link()) == Some(Ok(secret)));
        }
    }

    #[test]
    fn the_link_tells_where_it_is_at_home() {
        let secret = Secret::from(*b"0123456789abcdef");
        let own: Vec<SocketAddr> = ["192.168.12.54:50123", "10.1.0.2:50123", "8.8.8.8:50123", "127.0.0.1:50123", "192.168.1.1:53"].iter().map(|a| a.parse().unwrap()).collect();
        let link = secret.link_at(&own);
        assert_eq!(link, "watchtogether://join/1/MDEyMzQ1Njc4OWFiY2RlZg?at=192.168.12.54:50123,10.1.0.2:50123");
        assert!(Secret::read(&link) == Some(Ok(secret.clone())));
        assert_eq!(Secret::near(&format!("Come!\n{link}\nbye")), own[..2]);
        assert!(Secret::near(&format!("{}?at=8.8.8.8:5000,x,10.0.0.1:80,[::1]:5000", secret.link())).is_empty(), "nowhere else");
        assert!(Secret::near(&secret.link()).is_empty() && secret.link_at(&[]) == secret.link());
    }

    #[test]
    fn only_people_with_the_link_say_hello() {
        let (room, other) = (Secret::new().hellos(), Secret::new().hellos());
        let hello = Hello { member: [7; 8], key: [1; 32], echo: [2; 32] };
        let packet = room.write(&hello);
        assert_eq!(room.read(&packet), Some(Ok(hello)));
        assert_eq!(other.read(&packet), None);
        for at in 0..packet.len() {
            let mut spoilt = packet.clone();
            spoilt[at] ^= 1;
            assert_eq!(room.read(&spoilt), None, "byte {at}");
        }
    }

    #[test]
    fn data_is_opened_once_and_only_by_the_other() {
        let secret = Secret::new();
        let ((mut a, mut b), (mut c, _)) = (pair_of_seals(&secret), pair_of_seals(&secret));
        let packets: Vec<_> = (0..100u8).map(|n| a.close(&[n; 5])).collect();
        assert!(c.open(&packets[0]).is_none() && a.open(&packets[0]).is_none());
        assert_eq!(b.open(&packets[1]), Some(vec![1; 5]));
        assert_eq!(b.open(&packets[0]), Some(vec![0; 5]), "one that was overtaken");
        assert!(b.open(&packets[0]).is_none() && b.open(&packets[1]).is_none(), "each only once");
        assert_eq!(b.open(&packets[99]), Some(vec![99; 5]));
        assert!(b.open(&packets[20]).is_none(), "much too late");
        assert_eq!(b.open(&packets[60]), Some(vec![60; 5]));
        let mut spoilt = packets[70].clone();
        spoilt[20] ^= 1;
        assert!(b.open(&spoilt).is_none());
        assert_eq!(b.open(&packets[70]), Some(vec![70; 5]), "a spoilt copy does not use it up");
    }

    #[test]
    fn a_key_that_gives_nothing_is_refused() {
        assert!(Secret::new().hellos().agree(Pair::new(), &[0; 32]).is_none());
    }

    /// The same numbers are in the test of the phone app.
    #[test]
    fn the_examples_for_both_programs() {
        let text = include_str!("../../apps/watch_together/test/vectors.json");
        let v: serde_json::Value = serde_json::from_str(text).unwrap();
        let secret = Secret::from(unhex(v["secret"].as_str().unwrap()).unwrap());
        let hellos = secret.hellos();
        let hello = Hello { member: [0x11; 8], key: [0x22; 32], echo: [0x33; 32] };
        let mut seal = hellos.seal(&[0x44; 32], &[0x55; 32], &[0x66; 32]);
        let made = serde_json::json!({
            "secret": v["secret"],
            "link": secret.link(),
            "place": hex(&secret.place()),
            "hello": hex(&hellos.write_with(&hello, [0x77; 12])),
            "data": hex(&seal.close(b"hello there")),
            "back_tag": hex(&seal.back_tag),
        });
        assert_eq!(v, made, "{made:#}");
    }
}
