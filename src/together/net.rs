//! The sockets of a room, and the thread that listens on them. One port serves for the search in the
//! DHT and for the talk, see docs/design/watch-together.md.

use super::dht::{self, Dht};
use super::room::Room;
use super::{INTERNET, clock, lock};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Where devices of one home knock.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 87);
/// Two, as some programs of Windows keep whole ranges of ports to themselves.
const NEAR: [u16; 2] = [21877, 38877];
/// Ports of the tests, which stay on this computer.
const LOCAL: std::ops::Range<u16> = 21880..21890;

/// What the search says, for the user.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Search {
    /// One's address is left in the public network.
    pub left: bool,
    /// Searches done.
    pub rounds: usize,
    /// The router uses another port for each partner.
    pub strict: bool,
    /// There is no socket at all.
    pub none: bool,
}

/// The addresses of this computer in all networks that it is part of. With a VPN these are several, and the way to
/// friends in the same home is not the one that everything else goes.
pub fn addresses() -> Vec<Ipv4Addr> {
    use std::net::{IpAddr, ToSocketAddrs};
    let Ok(name) = std::env::var("COMPUTERNAME") else { return Vec::new() };
    let all = (name.as_str(), 0).to_socket_addrs().into_iter().flatten();
    let mut found: Vec<Ipv4Addr> = all.filter_map(|a| if let IpAddr::V4(ip) = a.ip() { Some(ip) } else { None }).filter(|ip| ip.is_private()).collect();
    // Those of homes first.
    found.sort_by_key(|ip| (ip.octets()[0] != 192, *ip));
    found.dedup();
    found.truncate(8);
    found
}

pub struct Sockets {
    four: UdpSocket,
    six: Option<UdpSocket>,
    near: [Option<UdpSocket>; 2],
    /// The networks that are listened to and knocked in.
    networks: Vec<Ipv4Addr>,
}

impl Sockets {
    /// Without `knocks` it does not hear those of others.
    pub fn open(local: bool, knocks: bool) -> std::io::Result<Self> {
        if local {
            let four = LOCAL.map(|p| UdpSocket::bind((Ipv4Addr::LOCALHOST, p))).find_map(Result::ok).ok_or(ErrorKind::AddrInUse)?;
            four.set_nonblocking(true)?;
            return Ok(Self { four, six: None, near: [None, None], networks: Vec::new() });
        }
        let four = UdpSocket::bind(dht::anywhere(false))?;
        four.set_nonblocking(true)?;
        let _ = four.set_multicast_ttl_v4(1);
        // Those at home find each other over IPv4.
        let six = if INTERNET { UdpSocket::bind(dht::anywhere(true)).and_then(|s| s.set_nonblocking(true).map(|()| s)).ok() } else { None };
        Ok(Self { four, six, near: NEAR.map(|p| if knocks { near(p).ok() } else { None }), networks: Vec::new() })
    }

    /// Takes part in these networks from now on.
    pub fn join(&mut self, networks: Vec<Ipv4Addr>) {
        for ip in networks.iter().filter(|ip| !self.networks.contains(ip)) {
            self.near.iter().flatten().for_each(|s| drop(s.join_multicast_v4(&GROUP, ip)));
        }
        self.networks = networks;
    }

    /// Knocks in every one of them.
    fn knock(&self, packet: &[u8]) {
        let socket = socket2::SockRef::from(&self.four);
        for ip in self.networks.iter().copied().chain(self.networks.is_empty().then_some(Ipv4Addr::UNSPECIFIED)) {
            if socket.set_multicast_if_v4(&ip).is_ok() {
                NEAR.iter().for_each(|p| self.send((GROUP, *p).into(), packet));
            }
        }
    }

    /// To everybody at home, or in the tests to everybody on this computer.
    pub fn knock_all(&self, packet: &[u8], local: bool) {
        if local {
            LOCAL.for_each(|p| self.send((Ipv4Addr::LOCALHOST, p).into(), packet));
        } else {
            self.knock(packet);
        }
    }

    /// The next answer to a knock.
    pub fn hear(&self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        receive(&self.four, buffer)
    }

    pub fn send(&self, to: SocketAddr, packet: &[u8]) {
        // A packet that does not go out is like one that was lost.
        let _ = match (&self.six, to.is_ipv6()) {
            (Some(six), true) => six.send_to(packet, to),
            (_, false) => self.four.send_to(packet, to),
            _ => Ok(0),
        };
    }
}

/// The socket for the knocks. Other programs of ours on this computer listen on the same one.
fn near(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    socket.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

fn receive(socket: &UdpSocket, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
    // Windows reports here that an earlier packet reached nobody, and packets that are too long.
    for _ in 0..64 {
        match socket.recv_from(buffer) {
            Ok(got) => return Some(got),
            Err(e) if e.kind() == ErrorKind::WouldBlock => return None,
            Err(_) => {}
        }
    }
    None
}

/// Runs until `stop`, then says goodbye. `wake` is called when there is something to see.
pub fn run(room: Arc<Mutex<Room>>, search: Arc<Mutex<Search>>, stop: Arc<AtomicBool>, local: bool, friends: Vec<SocketAddr>, wake: impl Fn()) {
    let Ok(mut sockets) = Sockets::open(local, true) else {
        lock(&search).none = true;
        return wake();
    };
    let place = lock(&room).secret.place();
    let mut dhts = [Dht::new(place, false), Dht::new(place, true)];
    let (tell, begin) = mpsc::channel();
    if !local && INTERNET {
        std::thread::spawn(move || {
            // Without a network at first, it is asked again.
            for wait in [0, 5, 10, 20, 40, 60, 60, 60] {
                std::thread::sleep(Duration::from_secs(wait));
                let found = dht::start();
                let enough = !found.is_empty();
                if tell.send(found).is_err() || enough {
                    return;
                }
            }
        });
    }
    let port = sockets.four.local_addr().map_or(0, |a| a.port());
    let (tell, networks) = mpsc::channel();
    if !local {
        std::thread::spawn(move || {
            // A laptop goes from one network to another.
            while tell.send(addresses()).is_ok() {
                std::thread::sleep(Duration::from_secs(10));
            }
        });
    }
    let mut tried = None::<u64>;
    let (since, mut knocked, mut seen) = (clock(), None::<u64>, 0);
    let mut buffer = vec![0; 2048];
    while !stop.load(Relaxed) {
        let now = clock();
        let mut quiet = true;
        let near = sockets.near.iter().map(|s| (s.as_ref(), true));
        for (socket, near) in [(Some(&sockets.four), false), (sockets.six.as_ref(), false)].into_iter().chain(near) {
            let Some(socket) = socket else { continue };
            // Not without end, so that the rest has its turn.
            for _ in 0..200 {
                let Some((length, from)) = receive(socket, &mut buffer) else { break };
                quiet = false;
                let packet = &buffer[..length];
                if packet.first() == Some(&b'd') && !near {
                    let found = dhts[from.is_ipv6() as usize].hear(from, packet);
                    let mut room = lock(&room);
                    let own = dhts[from.is_ipv6() as usize].own();
                    found.into_iter().filter(|f| Some(*f) != own && dht::is_public(f)).for_each(|f| room.try_at(f, now));
                } else {
                    lock(&room).hear(from, packet, now);
                }
            }
        }
        if let Ok(found) = begin.try_recv() {
            dhts.iter_mut().for_each(|d| d.begin(found.iter().copied()));
        }
        if let Ok(found) = networks.try_recv()
            && found != sockets.networks
        {
            sockets.join(found);
            let mut room = lock(&room);
            room.own = sockets.networks.iter().map(|ip| (*ip, port).into()).collect();
            room.changes += 1;
            knocked = None;
        }
        // Where the link says that the friend is, in the same home.
        if !friends.is_empty() && tried.is_none_or(|t| now >= t + 20_000) {
            tried = Some(now);
            let mut room = lock(&room);
            if !room.is_linked() {
                friends.iter().for_each(|at| room.try_at(*at, now));
            }
        }
        let (out, alone, changes) = {
            let mut room = lock(&room);
            (room.tick(now), !room.is_linked(), room.changes)
        };
        out.iter().for_each(|(to, packet)| sockets.send(*to, packet));

        // The local network: often at first, and as long as nobody is there.
        let every = if now < since + 30_000 { 1500 } else if alone { 5000 } else { 20_000 };
        if knocked.is_none_or(|k| now >= k + every) {
            knocked = Some(now);
            let knock = lock(&room).knock();
            sockets.knock_all(&knock, local);
        }
        // The public network: every 15 seconds while alone, and later just to stay to be found.
        if !local {
            let every = if !alone { 300_000 } else if now < since + 600_000 { 15_000 } else { 60_000 };
            for dht in &mut dhts {
                if !dht.is_empty() {
                    dht.tick(now, every).iter().for_each(|(to, packet)| sockets.send(*to, packet));
                }
            }
        }
        let told = Search {
            left: dhts.iter().any(|d| d.left_with > 0),
            rounds: dhts[0].rounds,
            strict: dhts[0].is_strict() && dhts[1].left_with == 0,
            none: false,
        };
        let news = std::mem::replace(&mut *lock(&search), told) != told;
        if changes != seen || news {
            seen = changes;
            wake();
        }
        if quiet {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let last = lock(&room).leave();
    // Twice, as nobody asks for it again.
    for _ in 0..2 {
        last.iter().for_each(|(to, packet)| sockets.send(*to, packet));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::together::Together;
    use std::time::Instant;

    /// Two rooms on this computer, over real sockets.
    #[test]
    fn two_programs_meet() {
        let a = Together::with("Ann", None, Vec::new(), true, || {});
        let b = Together::with("Bob", Some(a.secret()), Vec::new(), true, || {});
        let since = Instant::now();
        while a.room().is_alone() || b.room().is_alone() {
            assert!(since.elapsed() < Duration::from_secs(20), "they do not find each other");
            std::thread::sleep(Duration::from_millis(20));
        }
        a.room().write("Hello Bob", clock());
        while !b.room().lines().iter().any(|l| l.text == "Hello Bob") {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
        // A film that one of them gives to the home.
        assert!(b.room().giver().is_none());
        let now = clock();
        a.room().offer(crate::together::room::Film { name: "x".into(), len: 9.0, ..Default::default() }, 0, false, now);
        let film = a.room().stand.film.clone().unwrap().id;
        a.room().report(&film, "same", false, "", -1, 0, now);
        a.room().give_at(Some(40_000));
        while b.room().giver().is_none_or(|g| g != (a.room().me.clone(), vec!["127.0.0.1:40000".parse().unwrap()])) {
            assert!(since.elapsed() < Duration::from_secs(20), "nothing is given");
            std::thread::sleep(Duration::from_millis(20));
        }
        a.room().give_at(None);
        while b.room().giver().is_some() {
            assert!(since.elapsed() < Duration::from_secs(20), "it is still given");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(b);
        while !a.room().is_alone() {
            assert!(since.elapsed() < Duration::from_secs(20), "nobody said goodbye");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Two rooms that meet in the real networks of this computer, and then one that only follows the address in the link.
    /// `cargo test --profile quick meets_at_home -- --ignored --nocapture`.
    #[test]
    #[ignore = "knocks in the network at home"]
    fn meets_at_home() {
        println!("{:?}", addresses());
        let a = Together::with("Ann", None, Vec::new(), false, || {});
        std::thread::sleep(Duration::from_millis(600));
        let link = a.room().link();
        println!("{link}");
        for near in [Vec::new(), crate::together::Secret::near(&link)] {
            let since = Instant::now();
            let b = Together::with("Bob", Some(a.secret()), near, false, || {});
            while b.room().is_alone() {
                assert!(since.elapsed() < Duration::from_secs(12), "they do not find each other");
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("met after {:.2} s", since.elapsed().as_secs_f32());
        }
    }

    /// Writes a link to the file `TOOLBOX_LINK_TO` and waits for a phone, or joins `TOOLBOX_ROOM_LINK`.
    #[test]
    #[ignore = "waits for a phone"]
    fn waits_for_a_phone() {
        let given = std::env::var("TOOLBOX_ROOM_LINK").ok();
        let secret = given.as_deref().and_then(crate::together::Secret::read).and_then(Result::ok);
        let near = given.as_deref().map(crate::together::Secret::near).unwrap_or_default();
        let a = Together::with("Windows", secret, near, false, || {});
        std::thread::sleep(Duration::from_millis(600));
        if let Ok(file) = std::env::var("TOOLBOX_LINK_TO") {
            std::fs::write(file, a.room().link()).unwrap();
        }
        let since = Instant::now();
        while a.room().is_alone() {
            assert!(since.elapsed() < Duration::from_secs(90), "nobody came, {:?}", a.search());
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("somebody came after {:.1} s: {:?}", since.elapsed().as_secs_f32(), a.room().people()[1]);
        a.room().write("Hello phone", clock());
        std::thread::sleep(Duration::from_secs(5));
    }

    /// Holds a room for a phone and does what is written into the file `TOOLBOX_ORDERS`, a line for each: `film <link>`,
    /// `play`, `pause`, `jump <milliseconds>`, `say <text>`, `talk` with a made-up camera and voice, `end`. Prints what it hears. The link is at the top.
    #[test]
    #[ignore = "waits for a phone"]
    fn holds_a_room_for_a_phone() {
        use crate::together::room::{Film, Source};
        let orders = std::env::var("TOOLBOX_ORDERS").unwrap();
        let given = std::env::var("TOOLBOX_ROOM_LINK").ok();
        let secret = given.as_deref().and_then(crate::together::Secret::read).and_then(Result::ok);
        let near = given.as_deref().map(crate::together::Secret::near).unwrap_or_default();
        let a = Together::with("Windows", secret, near, false, || {});
        std::thread::sleep(Duration::from_millis(600));
        println!("link {}", a.room().link());
        let mut call = a.call(|| {});
        let mut counted = (Instant::now(), 0);
        let (since, mut done, mut told) = (Instant::now(), 0, [const { String::new() }; 3]);
        let giver = crate::together::give::Giver::new(&a.secret(), false).unwrap();
        while since.elapsed() < Duration::from_secs(1500) {
            let all = std::fs::read_to_string(&orders).unwrap_or_default();
            // A line that is still being written has no end yet.
            let whole = all.rfind('\n').map_or("", |n| &all[..n]);
            for order in whole.lines().skip(done) {
                done += 1;
                println!("{:.1} order {order}", since.elapsed().as_secs_f32());
                let (word, rest) = order.trim().split_once(' ').unwrap_or((order.trim(), ""));
                if word == "talk" {
                    call.set_cam(true, true);
                    call.set_mic(true, true);
                    continue;
                }
                let (mut room, now) = (a.room(), clock());
                match word {
                    "film" => room.offer(Film { kind: Source::Web, name: "Test film".into(), link: rest.into(), len: 120.0, ..Default::default() }, 0, true, now),
                    // `file <path>`: a film of this computer, which the phone can get from here.
                    "file" => {
                        let (path, size) = (rest.to_owned(), std::fs::metadata(rest).unwrap().len());
                        room.offer(Film { kind: Source::File, name: "Home film.mkv".into(), size, len: 40.0, ..Default::default() }, 0, true, now);
                        let id = room.stand.film.as_ref().unwrap().id.clone();
                        room.report(&id, "same", false, "", -1, 0, now);
                        giver.set(Some((id, Arc::new(move |_| Some(Box::new(std::fs::File::open(&path).ok()?))))));
                        room.give_at(Some(giver.port));
                    }
                    // `get <path>`: the film that the phone gives, into a file.
                    "get" => {
                        let (film, ways) = (room.stand.film.clone().unwrap(), room.giver());
                        let secret = room.secret.clone();
                        drop(room);
                        println!("giver {ways:?}");
                        let Some((_, ways)) = ways else { continue };
                        match crate::together::give::Taken::new(&secret, &film.id, &film.name, ways) {
                            Err(why) => println!("not got: {why}"),
                            Ok(taken) => {
                                let begin = Instant::now();
                                let (host, path) = taken.link.strip_prefix("http://").unwrap().split_once('/').unwrap();
                                let mut s = std::net::TcpStream::connect(host).unwrap();
                                std::io::Write::write_all(&mut s, format!("GET /{path} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
                                let mut all = Vec::new();
                                let _ = std::io::Read::read_to_end(&mut s, &mut all);
                                let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                                std::fs::write(rest, &all[end..]).unwrap();
                                println!("got {} bytes in {:.1} s", all.len() - end, begin.elapsed().as_secs_f32());
                            }
                        }
                        continue;
                    }
                    "play" => room.play(true, now),
                    "pause" => room.play(false, now),
                    "jump" => room.jump(rest.parse().unwrap(), now),
                    "say" => room.write(rest, now),
                    "end" => return,
                    _ => println!("what is {word}?"),
                }
            }
            let (mut room, now) = (a.room(), clock());
            let (film, place) = (room.stand.film.as_ref().map(|f| f.id.clone()).unwrap_or_default(), room.stand.place(now));
            room.report(&film, "same", false, "", -1, place, now);
            let far = |p: &crate::together::room::Person| p.here.pos - place;
            let people: Vec<_> = room.people().into_iter().filter(|p| !p.me).collect();
            let news = [
                people.iter().map(|p| format!("{} film={} fit={} late={} why={} direct={}; ", p.here.name, p.here.film == film && !film.is_empty(), p.here.fit, p.here.late, p.here.why, p.trip.is_some())).collect::<String>(),
                format!("runs={} play={} hold={} skip={} what={}", room.stand.runs(), room.stand.play, room.stand.hold.len(), room.stand.skip.len(), room.stand.what),
                room.lines().last().map(|l| format!("{}: {} ({})", l.name, l.text, if l.did { "did" } else { "wrote" })).unwrap_or_default(),
            ];
            for (what, (new, old)) in ["people", "stand", "line"].iter().zip(news.into_iter().zip(&mut told)) {
                if new != *old {
                    println!("{:.1} {what} {new} | place {place} {:?}", since.elapsed().as_secs_f32(), people.iter().map(|p| (far(p), p.trip)).collect::<Vec<_>>());
                    *old = new;
                }
            }
            drop(room);
            if counted.0.elapsed() > Duration::from_secs(2) {
                for p in &people {
                    let face = call.face(&p.id);
                    if let Some((number, picture)) = &face.picture {
                        println!("{:.1} face {} {:?}, {:.1} pictures a second, speaks {}, trip {:?}", since.elapsed().as_secs_f32(), p.here.name, picture.resolution(), number.saturating_sub(counted.1) as f32 / counted.0.elapsed().as_secs_f32(), face.speaks(), p.trip);
                        counted.1 = *number;
                    }
                }
                counted.0 = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Asks the real public network: leaves an address there under a number made by chance, and finds it from a
    /// second socket. Run by hand: `cargo test --profile quick finds_the_public -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the internet"]
    fn finds_the_public_network() {
        let begin = dht::start();
        println!("{} computers to begin with", begin.len());
        let place = crate::together::keys::random();
        let mut people: Vec<(UdpSocket, Dht, Vec<SocketAddr>)> = (0..2)
            .map(|_| {
                let socket = UdpSocket::bind(dht::anywhere(false)).unwrap();
                socket.set_nonblocking(true).unwrap();
                let mut dht = Dht::new(place, false);
                dht.begin(begin.iter().copied());
                (socket, dht, Vec::new())
            })
            .collect();
        let since = Instant::now();
        let mut buffer = [0; 2048];
        while since.elapsed() < Duration::from_secs(50) {
            let now = clock();
            for (socket, dht, found) in &mut people {
                dht.tick(now, 12_000).iter().for_each(|(to, p)| drop(socket.send_to(p, to)));
                while let Some((n, from)) = receive(socket, &mut buffer) {
                    found.extend(dht.hear(from, &buffer[..n]));
                }
            }
            let own: Vec<_> = people.iter().map(|p| p.1.own()).collect();
            if own.iter().all(Option::is_some) && (0..2).all(|i| people[i].2.contains(&own[1 - i].unwrap())) {
                println!("found each other after {:.1} s, strict: {}", since.elapsed().as_secs_f32(), people[0].1.is_strict());
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for (_, dht, found) in &people {
            println!("rounds {}, left with {}, strict {}, found {}", dht.rounds, dht.left_with, dht.is_strict(), found.len());
        }
        panic!("they did not find each other");
    }
}
