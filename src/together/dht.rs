//! Finds the others of a room through the public network of torrents (Mainline DHT, BEP 5): asks who
//! left an address under the number of the room, and leaves one's own there. It only asks, and is no
//! part of the network for others (BEP 43). It knows nothing of sockets: packets go in and come out.
//!
//! The room uses the same port for this as for its own packets, so that the address that others
//! find is the one at which the router lets answers in.

use super::keys::random;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Where the search begins.
pub const START: [&str; 5] = [
    "dht.transmissionbt.com:6881",
    "router.bittorrent.com:6881",
    "router.utorrent.com:6881",
    "dht.libtorrent.org:25401",
    "router.silotis.us:6881",
];
/// Computers that are asked at once, and how long one may take.
const AT_ONCE: usize = 8;
const PATIENCE: u64 = 2500;
/// The address is left with this many of the nearest.
const NEAREST: usize = 8;
const MOST: usize = 160;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Table(Vec<(Vec<u8>, Value)>),
}

impl Value {
    fn read(bytes: &[u8]) -> Option<Self> {
        Self::part(bytes, &mut 0, 0)
    }

    fn part(b: &[u8], at: &mut usize, deep: usize) -> Option<Self> {
        if deep > 8 {
            return None;
        }
        let first = *b.get(*at)?;
        match first {
            b'i' => {
                let end = *at + b[*at..].iter().take(24).position(|c| *c == b'e')?;
                let n = std::str::from_utf8(&b[*at + 1..end]).ok()?.parse().ok()?;
                *at = end + 1;
                Some(Self::Number(n))
            }
            b'l' => {
                *at += 1;
                let mut list = Vec::new();
                while *b.get(*at)? != b'e' {
                    list.push(Self::part(b, at, deep + 1)?);
                }
                *at += 1;
                Some(Self::List(list))
            }
            b'd' => {
                *at += 1;
                let mut table = Vec::new();
                while *b.get(*at)? != b'e' {
                    let Self::Bytes(name) = Self::part(b, at, deep + 1)? else { return None };
                    table.push((name, Self::part(b, at, deep + 1)?));
                }
                *at += 1;
                Some(Self::Table(table))
            }
            b'0'..=b'9' => {
                let end = *at + b[*at..].iter().take(8).position(|c| *c == b':')?;
                let length: usize = std::str::from_utf8(&b[*at..end]).ok()?.parse().ok()?;
                let bytes = b.get(end + 1..(end + 1).checked_add(length)?)?.to_vec();
                *at = end + 1 + length;
                Some(Self::Bytes(bytes))
            }
            _ => None,
        }
    }

    fn get(&self, name: &str) -> Option<&Self> {
        let Self::Table(table) = self else { return None };
        table.iter().find(|t| t.0 == name.as_bytes()).map(|t| &t.1)
    }

    fn bytes(&self) -> Option<&[u8]> {
        if let Self::Bytes(b) = self { Some(b) } else { None }
    }
}

/// An address as six or eighteen bytes.
fn address(bytes: &[u8]) -> Option<SocketAddr> {
    let (ip, port) = bytes.split_at_checked(bytes.len().checked_sub(2)?)?;
    let ip = match ip.len() {
        4 => IpAddr::from(<[u8; 4]>::try_from(ip).ok()?),
        16 => IpAddr::from(<[u8; 16]>::try_from(ip).ok()?),
        _ => return None,
    };
    Some(SocketAddr::new(ip, u16::from_be_bytes(port.try_into().ok()?)))
}

/// An address on the internet, where somebody may be. The ports below belong to servers.
pub fn is_public(at: &SocketAddr) -> bool {
    let good = match at.ip() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast() || ip.is_documentation() || a == 0 || a >= 240 || a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => ip.segments()[0] & 0xE000 == 0x2000,
    };
    good && at.port() >= 1024
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    New,
    Asked,
    Answered,
    Silent,
}

struct Node {
    far: [u8; 20],
    at: SocketAddr,
    state: State,
    token: Vec<u8>,
}

struct Question {
    to: SocketAddr,
    at: u64,
}

pub struct Dht {
    six: bool,
    me: [u8; 20],
    place: [u8; 20],
    nodes: Vec<Node>,
    asked: HashMap<[u8; 4], Question>,
    /// When the next search begins. `None` while one is on.
    next: Option<u64>,
    begun: u64,
    /// What others say one's own address is, and how many say so.
    own: HashMap<SocketAddr, usize>,
    /// Searches that reached their end.
    pub rounds: usize,
    /// The address was left with this many in the last one.
    pub left_with: usize,
}

type Packet = (SocketAddr, Vec<u8>);

impl Dht {
    pub fn new(place: [u8; 20], six: bool) -> Self {
        Self { six, me: random(), place, nodes: Vec::new(), asked: HashMap::new(), next: Some(0), begun: 0, own: HashMap::new(), rounds: 0, left_with: 0 }
    }

    /// Computers to begin with.
    pub fn begin(&mut self, at: impl IntoIterator<Item = SocketAddr>) {
        let six = self.six;
        for at in at.into_iter().filter(|a| a.is_ipv6() == six) {
            // Their numbers are not known: as far as can be.
            self.add([0xFF; 20], at);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    fn add(&mut self, far: [u8; 20], at: SocketAddr) {
        if self.nodes.iter().any(|n| n.at == at) {
            return;
        }
        let place = self.nodes.partition_point(|n| n.far < far);
        self.nodes.insert(place, Node { far, at, state: State::New, token: Vec::new() });
        self.nodes.truncate(MOST);
    }

    fn far(&self, id: &[u8]) -> Option<[u8; 20]> {
        let id: [u8; 20] = id.try_into().ok()?;
        Some(std::array::from_fn(|i| id[i] ^ self.place[i]))
    }

    /// One's own address on the internet, as most say.
    pub fn own(&self) -> Option<SocketAddr> {
        self.own.iter().max_by_key(|o| o.1).map(|o| *o.0)
    }

    /// The router uses another port for each partner, so that nobody can find this one.
    pub fn is_strict(&self) -> bool {
        let (all, most) = (self.own.values().sum::<usize>(), self.own.values().max().copied().unwrap_or(0));
        all >= 6 && most * 2 < all
    }

    fn question(&mut self, to: SocketAddr, now: u64, name: &str, more: &[u8]) -> Packet {
        let t: [u8; 4] = random();
        let mut p = b"d1:ad2:id20:".to_vec();
        p.extend(self.me);
        // In the order of the alphabet, as the format wants it.
        if name == "announce_peer" {
            p.extend(b"12:implied_porti1e");
        }
        p.extend(b"9:info_hash20:");
        p.extend(self.place);
        p.extend(more);
        p.extend(format!("e1:q{}:{name}2:roi1e1:t4:", name.len()).bytes());
        p.extend(t);
        p.extend(b"1:y1:qe");
        self.asked.insert(t, Question { to, at: now });
        (to, p)
    }

    /// What is to be sent now. `every` is the time from one search to the next.
    pub fn tick(&mut self, now: u64, every: u64) -> Vec<Packet> {
        let late: Vec<[u8; 4]> = self.asked.iter().filter(|q| now >= q.1.at + PATIENCE).map(|q| *q.0).collect();
        for t in late {
            if let Some(q) = self.asked.remove(&t)
                && let Some(n) = self.nodes.iter_mut().find(|n| n.at == q.to && n.state == State::Asked)
            {
                n.state = State::Silent;
            }
        }
        match self.next {
            // Sooner, when somebody is wanted again.
            Some(at) if now >= at || self.rounds > 0 && now >= self.begun + every => {
                (self.next, self.begun) = (None, now);
                // Those that answered are the way in.
                self.nodes.retain(|n| n.state != State::Silent || n.far == [0xFF; 20]);
                self.nodes.iter_mut().for_each(|n| n.state = State::New);
                self.asked.clear();
                self.own.clear();
            }
            Some(_) => return Vec::new(),
            None => {}
        }
        let mut out = Vec::new();
        let busy = self.nodes.iter().filter(|n| n.state == State::Asked).count();
        // Nobody farther than the nearest that live is of interest.
        let alive: Vec<usize> = (0..self.nodes.len()).filter(|&i| self.nodes[i].state != State::Silent).take(NEAREST + 4).collect();
        let ask: Vec<usize> = alive.iter().copied().filter(|&i| self.nodes[i].state == State::New).take(AT_ONCE.saturating_sub(busy)).collect();
        let want: &[u8] = if self.six { b"4:wantl2:n6e" } else { b"4:wantl2:n4e" };
        for i in &ask {
            self.nodes[*i].state = State::Asked;
            out.push(self.question(self.nodes[*i].at, now, "get_peers", want));
        }
        let nearest_answered = alive.iter().take(NEAREST).all(|&i| self.nodes[i].state == State::Answered);
        if ask.is_empty() && (busy == 0 || nearest_answered) {
            let with: Vec<(SocketAddr, Vec<u8>)> =
                self.nodes.iter().filter(|n| n.state == State::Answered && !n.token.is_empty()).take(NEAREST).map(|n| (n.at, n.token.clone())).collect();
            self.left_with = with.len();
            self.rounds += 1;
            // With nobody reached, it is tried again soon.
            self.next = Some(self.begun.max(now.saturating_sub(every)) + if with.is_empty() { 5000.min(every) } else { every });
            for (at, token) in with {
                let more = [format!("4:porti1e5:token{}:", token.len()).as_bytes(), &token].concat();
                out.push(self.question(at, now, "announce_peer", &more));
            }
        }
        out
    }

    /// Takes a packet, and gives the addresses that stand under the number of the room.
    pub fn hear(&mut self, from: SocketAddr, packet: &[u8]) -> Vec<SocketAddr> {
        let Some(said) = Value::read(packet) else { return Vec::new() };
        let Some(t) = said.get("t").and_then(Value::bytes).and_then(|t| <[u8; 4]>::try_from(t).ok()) else { return Vec::new() };
        // Only from whom it was asked.
        if self.asked.get(&t).is_none_or(|q| q.to != from) {
            return Vec::new();
        }
        self.asked.remove(&t);
        let node = self.nodes.iter().position(|n| n.at == from && n.state == State::Asked);
        let Some(answer) = said.get("r") else {
            node.inspect(|&i| self.nodes[i].state = State::Silent);
            return Vec::new();
        };
        if let Some(own) = said.get("ip").and_then(Value::bytes).and_then(address)
            && self.own.len() < 50
        {
            *self.own.entry(own).or_default() += 1;
        }
        let Some(i) = node else { return Vec::new() };
        self.nodes[i].state = State::Answered;
        self.nodes[i].token = answer.get("token").and_then(Value::bytes).filter(|t| t.len() <= 64).unwrap_or_default().to_vec();
        if let Some(far) = answer.get("id").and_then(Value::bytes).and_then(|id| self.far(id)) {
            self.nodes[i].far = far;
            self.nodes.sort_by_key(|n| n.far);
        }
        let (name, each) = if self.six { ("nodes6", 38) } else { ("nodes", 26) };
        for node in answer.get(name).and_then(Value::bytes).unwrap_or_default().chunks_exact(each).take(16) {
            if let (Some(far), Some(at)) = (self.far(&node[..20]), address(&node[20..]))
                && (is_public(&at) || cfg!(test))
            {
                self.add(far, at);
            }
        }
        let Some(Value::List(found)) = answer.get("values") else { return Vec::new() };
        found.iter().filter_map(|v| address(v.bytes()?)).filter(|a| a.is_ipv6() == self.six).take(50).collect()
    }
}

/// The addresses of the computers to begin with. It asks the network and may take seconds.
pub fn start() -> Vec<SocketAddr> {
    use std::net::ToSocketAddrs;
    START.iter().filter_map(|name| name.to_socket_addrs().ok()).flatten().collect()
}

/// Any address of its kind.
pub fn anywhere(six: bool) -> SocketAddr {
    if six { (Ipv6Addr::UNSPECIFIED, 0).into() } else { (Ipv4Addr::UNSPECIFIED, 0).into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A network of 300 made-up computers, each of which knows some others.
    struct World {
        ids: Vec<[u8; 20]>,
        kept: HashMap<usize, Vec<SocketAddr>>,
    }

    fn at(i: usize) -> SocketAddr {
        SocketAddr::from(([20, 0, (i / 250) as u8, (i % 250) as u8 + 1], 7000))
    }

    fn short(a: SocketAddr) -> Vec<u8> {
        let IpAddr::V4(ip) = a.ip() else { panic!() };
        [&ip.octets()[..], &a.port().to_be_bytes()].concat()
    }

    impl World {
        fn answer(&mut self, from: SocketAddr, i: usize, packet: &[u8]) -> Option<Vec<u8>> {
            let q = Value::read(packet).expect("a question");
            // Some do not answer.
            if i % 7 == 3 {
                return None;
            }
            assert_eq!(q.get("ro"), Some(&Value::Number(1)));
            let (a, t) = (q.get("a")?, q.get("t")?.bytes()?.to_vec());
            let place: [u8; 20] = a.get("info_hash")?.bytes()?.try_into().ok()?;
            let mut out = [&b"d2:ip6:"[..], &short(from), b"1:rd2:id20:", &self.ids[i]].concat();
            if q.get("q")?.bytes()? == b"get_peers" {
                let mut near: Vec<usize> = (0..self.ids.len()).filter(|n| n % 5 != i % 5 || n % 11 == 0).collect();
                near.sort_by_key(|&n| std::array::from_fn::<u8, 20, _>(|b| self.ids[n][b] ^ place[b]));
                let nodes: Vec<u8> = near[..8].iter().flat_map(|&n| [&self.ids[n][..], &short(at(n))].concat()).collect();
                out.extend(format!("5:nodes{}:", nodes.len()).bytes());
                out.extend(nodes);
                out.extend(b"5:token2:ok");
                if let Some(kept) = self.kept.get(&i) {
                    out.extend(b"6:valuesl");
                    kept.iter().for_each(|k| out.extend([b"6:", &short(*k)[..]].concat()));
                    out.extend(b"e");
                }
            } else {
                assert_eq!(a.get("token")?.bytes()?, b"ok");
                assert_eq!(a.get("implied_port"), Some(&Value::Number(1)));
                self.kept.entry(i).or_default().push(from);
            }
            out.extend([b"e1:t4:", &t[..], b"1:y1:re"].concat());
            Some(out)
        }
    }

    #[test]
    fn two_people_find_each_other() {
        let mut world = World { ids: (0..300).map(|_| random()).collect(), kept: HashMap::new() };
        let place = random();
        let people = [SocketAddr::from(([9, 9, 9, 9], 5001)), SocketAddr::from(([8, 8, 8, 9], 5002))];
        let mut dhts = people.map(|_| Dht::new(place, false));
        dhts.iter_mut().for_each(|d| d.begin([at(0), at(1), at(4)]));
        let mut found = [Vec::new(), Vec::new()];
        for now in (0..60_000).step_by(100) {
            for (n, dht) in dhts.iter_mut().enumerate() {
                for (to, packet) in dht.tick(now, 15_000) {
                    let i = (0..300).find(|&i| at(i) == to).unwrap();
                    if let Some(answer) = world.answer(people[n], i, &packet) {
                        found[n].extend(dht.hear(to, &answer));
                    }
                }
            }
        }
        assert!(found[0].contains(&people[1]) && found[1].contains(&people[0]), "{found:?}");
        assert_eq!(dhts[0].own(), Some(people[0]));
        assert!(!dhts[0].is_strict() && dhts[0].left_with == NEAREST);
        assert!(dhts[0].rounds >= 3, "{}", dhts[0].rounds);
    }

    #[test]
    fn rubbish_is_left_alone() {
        for bad in ["", "d", "i99999999999999999999999999e", "l", "99999999:a", "d1:t4:abcd", "-1:", "llllllllllllllllllle", "di1ei2ee", "18446744073709551615:x"] {
            assert_eq!(Value::read(bad.as_bytes()), None, "{bad}");
        }
        let mut dht = Dht::new([1; 20], false);
        dht.begin([at(0)]);
        let packets = dht.tick(0, 1000);
        let mut answer = b"d1:rd2:id20:aaaaaaaaaaaaaaaaaaaa6:valuesl6:abcdefee1:t4:".to_vec();
        let t = &packets[0].1[packets[0].1.len() - 11..][..4];
        answer.extend(t);
        answer.extend(b"1:y1:re");
        assert!(dht.hear(at(5), &answer).is_empty(), "not from whom it was asked");
        assert_eq!(dht.hear(at(0), &answer).len(), 1);
        assert!(dht.hear(at(0), &answer).is_empty(), "an answer counts once");
    }

    #[test]
    fn knows_a_strict_router() {
        let mut dht = Dht::new([1; 20], false);
        dht.own.extend((0..8).map(|p| (SocketAddr::from(([9, 9, 9, 9], 4000 + p)), 1)));
        assert!(dht.is_strict());
    }

    #[test]
    fn only_people_are_spoken_to() {
        for (text, good) in [
            ("9.9.9.9:5000", true), ("9.9.9.9:53", false), ("192.168.1.1:5000", false), ("127.0.0.1:5000", false), ("100.70.0.1:5000", false),
            ("239.1.1.1:5000", false), ("0.0.0.0:5000", false), ("[2001:4860::1]:5000", true), ("[fe80::1]:5000", false), ("[::1]:5000", false),
        ] {
            assert_eq!(is_public(&text.parse().unwrap()), good, "{text}");
        }
    }
}
