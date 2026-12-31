//! A film goes from one device of a room to another in the same home network, so that only one of them needs a copy or
//! the internet. Who has it listens on a port of its own; who wants it makes an address on its own computer that the
//! player reads like any other. See "Films inside the home" in docs/design/watch-together.md.

use super::keys::{Hello, Hellos, Pair, Seal, Secret, hex, random};
use super::lock;
use crate::media::ffmpeg::Body;
use std::io::{Error, ErrorKind, Read, Result, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How much of the film goes in one frame.
const PIECE: usize = 64 << 10;
/// The longest frame, with what the seal adds.
const FRAME: usize = PIECE + 64;
/// A sign of life while nothing of the film comes.
const ALIVE: Duration = Duration::from_secs(4);
/// Without one for so long, the connection is taken for dead.
const SILENCE: Duration = Duration::from_secs(12);
/// How long the film is asked for anew before the player hears that it is gone.
const PATIENCE: Duration = Duration::from_secs(45);
const MANY: usize = 16;

/// Opens the film to be read. It is called for every place that somebody reads at.
pub type Opener = Arc<dyn Fn(&AtomicBool) -> Option<Box<dyn Body>> + Send + Sync>;

/// Only devices of the same home, and in tests this computer.
pub fn is_home(at: &IpAddr, local: bool) -> bool {
    matches!(at, IpAddr::V4(ip) if ip.is_private() || local && ip.is_loopback())
}

fn write_frame(to: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let mut all = Vec::with_capacity(4 + bytes.len());
    all.extend((bytes.len() as u32).to_be_bytes());
    all.extend(bytes);
    to.write_all(&all)
}

fn read_frame(from: &mut TcpStream) -> Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > FRAME {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn wrong() -> Error {
    ErrorKind::InvalidData.into()
}

// --- Who has the film ---

/// Gives one film to those in the room. Dropping it ends that.
pub struct Giver {
    pub port: u16,
    film: Arc<Mutex<Option<(String, Opener)>>>,
    stop: Arc<AtomicBool>,
}

impl Giver {
    pub fn new(secret: &Secret, local: bool) -> Result<Self> {
        let listener = TcpListener::bind((if local { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED }, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (film, stop) = (Arc::<Mutex<Option<(String, Opener)>>>::default(), Arc::new(AtomicBool::new(false)));
        let (films, end, hellos) = (film.clone(), stop.clone(), Arc::new(secret.hellos()));
        std::thread::spawn(move || {
            let busy = Arc::new(AtomicUsize::new(0));
            while !end.load(Relaxed) {
                let Ok((stream, from)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                };
                if !is_home(&from.ip(), local) || busy.load(Relaxed) >= MANY {
                    continue;
                }
                busy.fetch_add(1, Relaxed);
                let (films, end, hellos, busy) = (films.clone(), end.clone(), hellos.clone(), busy.clone());
                std::thread::spawn(move || {
                    // The other closes it whenever the player there jumps.
                    let _ = give(stream, &hellos, &films, &end);
                    busy.fetch_sub(1, Relaxed);
                });
            }
        });
        Ok(Self { port, film, stop })
    }

    /// What is given from now on: the id of the film in the room, and how to read it.
    pub fn set(&self, film: Option<(String, Opener)>) {
        *lock(&self.film) = film;
    }

    pub fn gives(&self) -> Option<String> {
        lock(&self.film).as_ref().map(|f| f.0.clone())
    }
}

impl Drop for Giver {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.set(None);
    }
}

fn give(mut stream: TcpStream, hellos: &Hellos, films: &Mutex<Option<(String, Opener)>>, end: &AtomicBool) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    // Only who has the link of the room can write a hello, and only who wrote it can read what follows.
    let hello = hellos.read(&read_frame(&mut stream)?).and_then(std::result::Result::ok).filter(|h| h.key != [0; 32]).ok_or_else(wrong)?;
    let pair = Pair::new();
    write_frame(&mut stream, &hellos.write(&Hello { member: random(), key: pair.public, echo: hello.key }))?;
    let mut seal = hellos.agree(pair, &hello.key).ok_or_else(wrong)?;
    let asked = seal.open(&read_frame(&mut stream)?).filter(|a| a.len() == 20).ok_or_else(wrong)?;
    let id = hex(&asked[..4]);
    let number = |at: usize| u64::from_be_bytes(asked[at..at + 8].try_into().expect("8 bytes"));
    let film = lock(films).as_ref().filter(|f| f.0 == id).map(|f| f.1.clone());
    let Some(mut body) = film.and_then(|open| open(end)) else { return write_frame(&mut stream, &seal.close(&[1])) };
    let Some(size) = body.size() else { return write_frame(&mut stream, &seal.close(&[1])) };
    write_frame(&mut stream, &seal.close(&[&[0][..], &size.to_be_bytes()].concat()))?;
    let (mut at, to) = (number(4), number(12).min(size));
    if at < to {
        body.seek(SeekFrom::Start(at))?;
    }
    let mut piece = vec![0; PIECE];
    let mut told = Instant::now();
    while at < to {
        if end.load(Relaxed) || lock(films).as_ref().is_none_or(|f| f.0 != id) {
            return Ok(());
        }
        let most = PIECE.min((to - at) as usize);
        match body.read(&mut piece[..most]) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                write_frame(&mut stream, &seal.close(&piece[..n]))?;
                (at, told) = (at + n as u64, Instant::now());
            }
            // It is still on its way to this computer.
            Err(e) if e.kind() == ErrorKind::Interrupted => {
                if told.elapsed() > ALIVE {
                    write_frame(&mut stream, &seal.close(&[]))?;
                    told = Instant::now();
                }
            }
            Err(e) => return Err(e),
        }
    }
    // The other closes it, once all of it is there.
    let _ = stream.read(&mut [0]);
    Ok(())
}

// --- Who wants it ---

/// The film of somebody else in the home, under an address of this computer. Dropping it takes that away.
pub struct Taken {
    pub link: String,
    /// Where it may be had. This changes when the other gets another address.
    pub ways: Arc<Mutex<Vec<SocketAddr>>>,
    stop: Arc<AtomicBool>,
}

struct Way {
    hellos: Hellos,
    ways: Arc<Mutex<Vec<SocketAddr>>>,
    film: [u8; 4],
    /// The part of the address that no other program knows.
    word: String,
    stop: Arc<AtomicBool>,
}

enum Trouble {
    /// The other does not give it any more.
    Over,
    Lost,
}

impl From<Error> for Trouble {
    fn from(_: Error) -> Self {
        Trouble::Lost
    }
}

impl Way {
    /// Asks for a part of the film. Gives the size of all of it too.
    fn ask(&self, from: u64, to: u64) -> std::result::Result<(TcpStream, Seal, u64), Trouble> {
        let ways = lock(&self.ways).clone();
        let mut last = Trouble::Lost;
        for at in ways {
            if self.stop.load(Relaxed) {
                break;
            }
            match self.ask_at(at, from, to) {
                Ok(got) => return Ok(got),
                Err(Trouble::Over) => last = Trouble::Over,
                Err(Trouble::Lost) => {}
            }
        }
        Err(last)
    }

    fn ask_at(&self, at: SocketAddr, from: u64, to: u64) -> std::result::Result<(TcpStream, Seal, u64), Trouble> {
        let mut stream = TcpStream::connect_timeout(&at, Duration::from_secs(2))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(SILENCE))?;
        stream.set_write_timeout(Some(SILENCE))?;
        let pair = Pair::new();
        let own = pair.public;
        write_frame(&mut stream, &self.hellos.write(&Hello { member: random(), key: own, echo: [0; 32] }))?;
        let hello = self.hellos.read(&read_frame(&mut stream)?).and_then(std::result::Result::ok).filter(|h| h.echo == own).ok_or(Trouble::Lost)?;
        let mut seal = self.hellos.agree(pair, &hello.key).ok_or(Trouble::Lost)?;
        write_frame(&mut stream, &seal.close(&[&self.film[..], &from.to_be_bytes(), &to.to_be_bytes()].concat()))?;
        // The film may have to be opened there first.
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let answer = seal.open(&read_frame(&mut stream)?).ok_or(Trouble::Lost)?;
        stream.set_read_timeout(Some(SILENCE))?;
        match answer.split_first() {
            Some((0, size)) => Ok((stream, seal, u64::from_be_bytes(size.try_into().map_err(|_| Trouble::Lost)?))),
            _ => Err(Trouble::Over),
        }
    }

    /// Answers the player.
    fn serve(&self, mut player: TcpStream) -> Result<()> {
        player.set_nonblocking(false)?;
        player.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut head = Vec::new();
        let mut some = [0; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = player.read(&mut some)?;
            if n == 0 || head.len() > 16 << 10 {
                return Ok(());
            }
            head.extend(&some[..n]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let mut words = head.split_whitespace();
        let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let say = |player: &mut TcpStream, what: &str, more: &str| player.write_all(format!("HTTP/1.1 {what}\r\n{more}Connection: close\r\n\r\n").as_bytes());
        if !matches!(method, "GET" | "HEAD") || !path.starts_with(&format!("/{}/", self.word)) {
            return say(&mut player, "404 Not Found", "Content-Length: 0\r\n");
        }
        let range = head.lines().find_map(|l| l.split_once(':').filter(|h| h.0.eq_ignore_ascii_case("range")).map(|h| h.1.trim().to_owned()));
        let (a, b) = range.as_deref().and_then(|r| r.strip_prefix("bytes=")?.split_once('-')).map_or((None, None), |(a, b)| (a.parse::<u64>().ok(), b.parse::<u64>().ok()));
        // What is asked for from the end needs the size first.
        let size = match self.patient(|| self.ask(0, 0)) {
            Some((_, _, size)) => size,
            None => return say(&mut player, "503 Service Unavailable", "Content-Length: 0\r\n"),
        };
        let (from, last) = match (a, b) {
            (Some(a), b) => (a, b.unwrap_or(u64::MAX).min(size.saturating_sub(1))),
            (None, Some(b)) => (size.saturating_sub(b), size.saturating_sub(1)),
            _ => (0, size.saturating_sub(1)),
        };
        if from > last || size == 0 {
            return say(&mut player, "416 Range Not Satisfiable", &format!("Content-Range: bytes */{size}\r\nContent-Length: 0\r\n"));
        }
        let mut more = format!("Accept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nETag: \"{}\"\r\nContent-Length: {}\r\n", hex(&self.film), last - from + 1);
        if range.is_some() {
            more += &format!("Content-Range: bytes {from}-{last}/{size}\r\n");
        }
        say(&mut player, if range.is_some() { "206 Partial Content" } else { "200 OK" }, &more)?;
        if method == "HEAD" {
            return Ok(());
        }
        // The player reads as fast as it plays, which can be slow.
        player.set_write_timeout(None)?;
        let (mut at, to) = (from, last + 1);
        while at < to {
            let Some((mut stream, mut seal, _)) = self.patient(|| self.ask(at, to)) else { return Ok(()) };
            while at < to && !self.stop.load(Relaxed) {
                let Some(piece) = read_frame(&mut stream).ok().and_then(|f| seal.open(&f)) else { break };
                let piece = &piece[..piece.len().min((to - at) as usize)];
                player.write_all(piece)?;
                at += piece.len() as u64;
            }
            if self.stop.load(Relaxed) {
                break;
            }
        }
        Ok(())
    }

    /// Tries again for a while when the network was gone for a moment.
    fn patient<T>(&self, ask: impl Fn() -> std::result::Result<T, Trouble>) -> Option<T> {
        let since = Instant::now();
        while !self.stop.load(Relaxed) {
            match ask() {
                Ok(got) => return Some(got),
                Err(Trouble::Over) => return None,
                Err(Trouble::Lost) if since.elapsed() > PATIENCE => return None,
                Err(Trouble::Lost) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
        None
    }
}

impl Taken {
    /// Asks whether the film can be had, which takes a moment, and makes the address for the player.
    pub fn new(secret: &Secret, film: &str, name: &str, ways: Vec<SocketAddr>) -> std::result::Result<Self, String> {
        let number = u32::from_str_radix(film, 16).unwrap_or(0).to_be_bytes();
        let (ways, stop, word) = (Arc::new(Mutex::new(ways)), Arc::new(AtomicBool::new(false)), hex(&random::<12>()));
        let way = Arc::new(Way { hellos: secret.hellos(), ways: ways.clone(), film: number, word: word.clone(), stop: stop.clone() });
        match way.ask(0, 0) {
            Ok(_) => {}
            Err(Trouble::Over) => return Err("Your friend does not send this film any more.".into()),
            Err(Trouble::Lost) => return Err("The other device cannot be reached. Look whether its firewall lets Power Explorer or the app through.".into()),
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        std::thread::spawn(move || {
            while !way.stop.load(Relaxed) {
                match listener.accept() {
                    Ok((player, _)) => {
                        let way = way.clone();
                        std::thread::spawn(move || way.serve(player));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(15)),
                }
            }
        });
        let name = crate::media::links::encoded(if name.is_empty() { "film" } else { name });
        Ok(Self { link: format!("http://127.0.0.1:{port}/{word}/{name}"), ways, stop })
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A film in memory. A part of it is not there at first.
    struct Slow {
        all: Arc<Vec<u8>>,
        at: usize,
        waits: u32,
    }

    impl Body for Slow {
        fn read(&mut self, to: &mut [u8]) -> Result<usize> {
            if self.waits > 0 && self.at >= 200_000 {
                self.waits -= 1;
                std::thread::sleep(Duration::from_millis(5));
                return Err(ErrorKind::Interrupted.into());
            }
            let n = to.len().min(self.all.len() - self.at);
            to[..n].copy_from_slice(&self.all[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
        fn seek(&mut self, to: SeekFrom) -> Result<u64> {
            if let SeekFrom::Start(n) = to {
                self.at = n as usize;
            }
            Ok(self.at as u64)
        }
        fn size(&self) -> Option<u64> {
            Some(self.all.len() as u64)
        }
    }

    fn get(link: &str, range: &str) -> (String, Vec<u8>) {
        let (host, path) = link.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n{range}\r\n").unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..end]).into_owned(), all[end + 4..].to_vec())
    }

    #[test]
    fn a_film_goes_through_the_home() {
        let all: Arc<Vec<u8>> = Arc::new((0..700_001u32).map(|i| (i * 7 + i / 251) as u8).collect());
        let (secret, film) = (Secret::new(), all.clone());
        let giver = Giver::new(&secret, true).unwrap();
        let ways = vec![SocketAddr::from((Ipv4Addr::LOCALHOST, giver.port))];
        assert!(Taken::new(&secret, "0a0b0c0d", "x.mkv", ways.clone()).is_err_and(|e| e.contains("any more")), "nothing is given yet");
        giver.set(Some(("0a0b0c0d".into(), Arc::new(move |_| Some(Box::new(Slow { all: film.clone(), at: 0, waits: 20 }))))));
        // Without the link of the room there is nothing to be had, nor another film.
        assert!(Taken::new(&Secret::new(), "0a0b0c0d", "x.mkv", ways.clone()).is_err());
        assert!(Taken::new(&secret, "0a0b0c0e", "x.mkv", ways.clone()).is_err());
        let taken = Taken::new(&secret, "0a0b0c0d", "My film.mkv", ways).unwrap();
        assert!(taken.link.ends_with("/My%20film.mkv"), "{}", taken.link);
        let (head, body) = get(&taken.link, "");
        assert!(head.starts_with("HTTP/1.1 200") && body == *all, "{head}");
        let (head, body) = get(&taken.link, "Range: bytes=199990-500000\r\n");
        assert!(head.contains("206") && head.contains("bytes 199990-500000/700001") && body == all[199_990..=500_000], "{head}");
        assert_eq!(get(&taken.link, "range: bytes=-11\r\n").1, all[699_990..]);
        assert!(get(&taken.link, "Range: bytes=700001-\r\n").0.contains("416"));
        assert!(get(&taken.link.replace("/My", "x/My"), "").0.contains("404"));
        giver.set(None);
        assert!(get(&taken.link, "").0.contains("503"));
    }
}
