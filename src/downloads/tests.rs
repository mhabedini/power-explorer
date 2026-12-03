//! The list as a whole, with a web server and other people that are on this computer.

use super::*;
use crate::media::torrent::Net;
use crate::media::web::tests::{Site, data, site, store_in};
use crate::scratch::Scratch;
use librqbit::{AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, Session, SessionOptions, create_torrent, limits::LimitsConfig, spawn_utils::BlockingSpawner};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::rc::Rc;

struct Place {
    /// Goes with the last that has it.
    base: Rc<Scratch>,
    manager: &'static Manager,
}

fn place(name: &str, peers: Vec<SocketAddr>) -> Place {
    let base = Rc::new(Scratch::new(&format!("list {name}")));
    let shelf = Shelf::new(base.join("torrents"), Net { open: false, peers });
    let manager = Manager::new(base.join("list"), store_in(&base.join("web")), shelf);
    let place = Place { base, manager };
    place.set(|_| ());
    place
}

impl Place {
    fn set(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = (*self.manager.settings()).clone();
        (settings.notices, settings.folder) = (false, Some(self.base.join("to")));
        change(&mut settings);
        self.do_(Order::Settings(Box::new(settings)));
    }

    fn do_(&self, order: Order) {
        self.manager.order(order);
        self.manager.look();
    }

    fn add(&self, link: &str) {
        self.do_(Order::Add(Box::new(New { link: link.into(), folder: self.base.join("to"), start: true, ..Default::default() })));
    }

    fn until(&self, what: &str, mut done: impl FnMut(&View) -> bool) {
        let start = Instant::now();
        loop {
            self.manager.look();
            let view = self.manager.view();
            if done(&view) {
                return;
            }
            let rows: Vec<_> = view.rows.iter().map(|r| (&r.name, r.state, r.have, &r.error)).collect();
            assert!(start.elapsed() < Duration::from_secs(25), "too slow: {what}, {rows:?}");
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn row(&self, id: &str) -> Row {
        self.manager.row(id).unwrap_or_else(|| panic!("{id} is not in the list"))
    }
}

fn files(site: &Site, names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("{}/{n}", site.address)).collect()
}

fn one(id: &str) -> Vec<String> {
    vec![id.to_owned()]
}

#[test]
fn the_queue_keeps_its_order() {
    let place = place("queue", Vec::new());
    let body = data(3 << 20);
    let kind = "application/zip";
    let site = site(["/a.zip", "/b.zip", "/c.zip", "/d.zip", "/e.zip"].map(|n| (n, kind, body.clone())).into(), true);
    // So slow that none is done before all are added, on a busy computer too.
    site.slow.store(60_000, Relaxed);
    let links = files(&site, &["a.zip", "b.zip", "c.zip", "d.zip", "e.zip"]);
    place.set(|s| (s.at_once, s.connections) = (2, 2));
    for link in &links {
        place.add(link);
    }
    let order = |view: &View| view.rows.iter().map(|r| r.name.chars().next().unwrap()).collect::<String>();
    let runs = |view: &View| view.rows.iter().filter(|r| r.state.runs()).map(|r| r.name.chars().next().unwrap()).collect::<String>();
    place.until("two run", |v| runs(v) == "ab");
    assert_eq!(order(&place.manager.view()), "abcde");
    // The last goes before the third, the fourth begins whatever the number at once.
    place.do_(Order::Move(one(&links[4]), Some(links[2].clone())));
    assert_eq!(order(&place.manager.view()), "abecd");
    place.do_(Order::Now(one(&links[3])));
    place.until("three run", |v| runs(v) == "abd");
    place.do_(Order::PauseAll);
    place.until("rest", |v| v.rows.iter().all(|r| r.state == State::Paused) && !v.is_busy());
    std::thread::sleep(Duration::from_millis(400));
    let sent = site.sent.load(Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(site.sent.load(Relaxed), sent, "nothing comes while all are paused");

    // Another start of the program finds the same list, and what was paused stays so.
    place.manager.note_all();
    let again = Manager::new(place.base.join("list"), place.manager.web, place.manager.shelf);
    assert_eq!(order(&again.view()), "abecd");
    assert!(again.view().rows.iter().all(|r| r.state == State::Paused) && again.settings().at_once == 2);

    site.slow.store(0, Relaxed);
    let mut most = 0;
    place.do_(Order::ResumeAll);
    place.until("the end", |v| {
        most = most.max(v.running());
        v.rows.iter().all(|r| r.done)
    });
    assert!(most <= 2, "{most}");
    for link in &links {
        assert!(std::fs::read(place.row(link).file.unwrap()).unwrap() == body);
    }
}

#[test]
fn what_is_removed_can_come_back() {
    let place = place("undo", Vec::new());
    let body = data(1 << 20);
    let site = site(vec![("/a.mp4", "video/mp4", body.clone()), ("/b.pdf", "application/pdf", body.clone())], true);
    let links = files(&site, &["a.mp4", "b.pdf"]);
    place.set(|s| s.by_kind = true);
    let sum = "0".repeat(64);
    place.do_(Order::Add(Box::new(New { link: links[0].clone(), folder: place.base.join("to"), check: Some((Sum::Sha256, sum)), start: true, ..Default::default() })));
    place.add(&links[1]);
    place.until("both", |v| v.rows.len() == 2 && v.rows.iter().all(|r| r.done));
    place.until("the checksum", |v| v.rows.iter().any(|r| r.right == Some(false)));
    let (film, book) = (place.row(&links[0]), place.row(&links[1]));
    assert_eq!((film.kind, book.kind), (Kind::Video, Kind::Documents));
    assert!(film.plays.is_some() && book.plays.is_none() && film.state == State::Finished);

    place.do_(Order::Remove(links.clone()));
    let view = place.manager.view();
    assert!(view.rows.is_empty() && view.undo == 2 && film.file.as_ref().unwrap().exists());
    place.do_(Order::Undo);
    assert_eq!((place.manager.view().rows.len(), place.row(&links[1]).file), (2, book.file.clone()));

    place.do_(Order::Folder(links[1].clone(), place.base.join("moved")));
    place.until("the move", |v| v.rows.iter().any(|r| r.folder.ends_with("moved") && r.state == State::Finished));
    assert!(place.base.join("moved").join("b.pdf").exists() && !book.file.unwrap().exists());

    place.do_(Order::Delete(links.clone()));
    assert!(place.manager.view().rows.is_empty() && !film.file.unwrap().exists() && !place.base.join("moved").join("b.pdf").exists());
}

/// What went wrong is told and stays in the list until the user does something about it.
#[test]
fn mends_what_went_wrong() {
    let place = place("mend", Vec::new());
    let body = data(2 << 20);
    let site = site(vec![("/f.zip", "application/zip", body.clone()), ("/other/f.zip", "application/zip", body.clone())], true);
    let gone = format!("{}/none.zip", site.address);
    let login = format!("{}/f.zip?login", site.address);
    place.add(&gone);
    place.add(&login);
    place.until("both fail", |v| v.rows.iter().filter(|r| r.state == State::Failed).count() == 2);
    place.manager.look();
    assert!(place.row(&gone).error.unwrap().contains("nothing at this link"));
    place.do_(Order::Access(login.clone(), Access { user: "me".into(), password: "secret".into(), ..Default::default() }));
    place.do_(Order::Address(gone.clone(), format!("{}/other/f.zip", site.address)));
    place.until("both come", |v| v.rows.iter().all(|r| r.done));
    for link in [&gone, &login] {
        assert!(std::fs::read(place.row(link).file.unwrap()).unwrap() == body);
    }
    let list = std::fs::read_to_string(place.base.join("list").join("list.json")).unwrap();
    assert!(!list.contains("secret"));
}

#[test]
fn rests_outside_its_hours() {
    let place = place("hours", Vec::new());
    let site = site(vec![("/a.zip", "application/zip", data(1 << 20)), ("/b.zip", "application/zip", data(1 << 20))], true);
    let links = files(&site, &["a.zip", "b.zip"]);
    // On no day at all.
    let hours = Hours { on: true, days: [false; 7], ..Default::default() };
    place.set(|s| s.queue = hours);
    place.add(&links[0]);
    place.add(&links[1]);
    std::thread::sleep(Duration::from_millis(200));
    place.manager.look();
    let view = place.manager.view();
    assert!(view.resting && view.rows.iter().all(|r| r.state == State::Waiting) && site.asked.load(Relaxed) == 0);
    place.do_(Order::Now(one(&links[1])));
    place.until("the second", |v| v.rows.iter().any(|r| r.id == links[1] && r.done));
    assert_eq!(place.row(&links[0]).state, State::Waiting);
    place.set(|s| (s.queue.on, s.then) = (false, Then::Sleep));
    place.until("the first", |v| v.rows.iter().all(|r| r.done));
    place.until("the warning", |v| v.ending.is_some());
    place.do_(Order::Stay);
    place.manager.look();
    assert!(place.manager.view().ending.is_none());
}

/// A film that a player has begun is in the list by itself, and the rest of it can be fetched.
#[test]
fn takes_up_what_a_player_began() {
    let place = place("player", Vec::new());
    let body = data(8 << 20);
    let site = site(vec![("/film.mp4", "video/mp4", body.clone())], true);
    site.slow.store(4000, Relaxed);
    let link = files(&site, &["film.mp4"]).remove(0);
    let opened = place.manager.web.open(&link, &AtomicBool::new(false)).unwrap();
    place.until("it is seen", |v| v.rows.len() == 1);
    let row = place.row(&link);
    assert!(row.from_player && !row.done);
    drop(opened);
    place.until("it rests", |v| v.rows[0].state == State::Paused);
    assert!(place.row(&link).have < body.len() as u64);
    site.slow.store(0, Relaxed);
    place.do_(Order::Rest(link.clone(), None));
    place.until("the rest", |v| v.rows[0].done);
    assert!(std::fs::read(place.row(&link).file.unwrap()).unwrap() == body);
}

/// Another program of torrents on this computer.
async fn other(folder: &Path, bytes: Vec<u8>, peers: Option<Vec<SocketAddr>>, up: Option<u32>) -> (Arc<Session>, SocketAddr) {
    other_at("127.0.0.1:0".parse().unwrap(), folder, bytes, peers, up).await
}

async fn other_at(listen_addr: SocketAddr, folder: &Path, bytes: Vec<u8>, peers: Option<Vec<SocketAddr>>, up: Option<u32>) -> (Arc<Session>, SocketAddr) {
    let options = SessionOptions {
        dht: None,
        listen: Some(ListenerOptions { listen_addr, ..Default::default() }),
        disable_local_service_discovery: true,
        disable_trackers: true,
        ratelimits: LimitsConfig { upload_bps: up.and_then(NonZeroU32::new), download_bps: None },
        ..Default::default()
    };
    let session = Session::new_with_opts(folder.to_owned(), options).await.unwrap();
    let add = AddTorrentOptions { overwrite: true, output_folder: Some(folder.to_string_lossy().into_owned()), initial_peers: peers, ..Default::default() };
    let handle = session.add_torrent(AddTorrent::from_bytes(bytes), Some(add)).await.unwrap().into_handle().unwrap();
    handle.wait_until_initialized().await.unwrap();
    let address = session.listen_addr().unwrap();
    (session, address)
}

/// Some files of a torrent are fetched from one, then the rest, then all of it is sent to another
/// until as much was sent as it is large.
#[test]
fn a_torrent_comes_and_goes_on_to_others() {
    let base = Scratch::new("others");
    let from = base.join("from").join("Pack");
    std::fs::create_dir_all(from.join("more")).unwrap();
    let (big, small) = (data(16 << 20), data(3 << 20));
    std::fs::write(from.join("big.bin"), &big).unwrap();
    std::fs::write(from.join("more").join("small.bin"), &small).unwrap();
    let (_giver, bytes, address) = web::runtime().block_on(async {
        let made = create_torrent(&from, CreateTorrentOptions { piece_length: Some(256 << 10), ..Default::default() }, &BlockingSpawner::new(2)).await.unwrap();
        let bytes = made.as_bytes().unwrap().to_vec();
        let (giver, address) = other(&from, bytes.clone(), None, Some(5 << 20)).await;
        (giver, bytes, address)
    });
    let place = place("torrent", vec![address]);
    place.set(|s| (s.listen, s.port, s.ratio, s.hours) = (true, 0, 1.0, 0));
    let manager = place.manager;
    let kept = manager.shelf.keep(&bytes, Some(&place.base.join("look"))).unwrap();
    let hash = kept.hash.clone();
    let small_one = kept.parts.iter().position(|p| p.path.ends_with("small.bin")).unwrap();
    manager.shelf.forget(&hash);

    let new = New { link: "x.torrent".into(), torrent: Some(Arc::new(bytes.clone())), wanted: Some(vec![small_one]), folder: place.base.join("to"), start: true, ..Default::default() };
    manager.watch(Some(&hash));
    place.do_(Order::Add(Box::new(new)));
    place.until("the small file", |v| v.rows.iter().any(|r| r.done));
    let row = place.row(&hash);
    let to = row.folder.clone();
    assert!(to.starts_with(place.base.join("to")) && row.size == Some(small.len() as u64));
    assert!(std::fs::read(to.join("more").join("small.bin")).unwrap() == small);

    // Now all of it. What is shown while it comes adds up.
    place.do_(Order::Wanted(hash.clone(), vec![0, 1]));
    let mut seen = (0, false, false);
    place.until("the big file", |v| {
        if let Some(d) = &v.detail {
            seen.0 = seen.0.max(d.peers.len());
            seen.1 |= d.peers.iter().any(|p| p.1 > 0 && p.0.address == address.to_string());
            seen.2 |= d.pieces.as_ref().is_some_and(|p| p.have.len() == 76 && p.have.contains(&true) && p.have.contains(&false));
        }
        v.rows[0].done && v.rows[0].size == Some((big.len() + small.len()) as u64)
    });
    assert_eq!(seen, (1, true, true));
    assert!(std::fs::read(to.join("big.bin")).unwrap() == big);

    // Someone else gets all of it from here.
    place.until("it is open to others", |v| v.rows[0].state == State::Uploading && manager.shelf.port().is_some());
    let port = manager.shelf.port().unwrap();
    let taker = base.join("taker");
    std::fs::create_dir_all(&taker).unwrap();
    let (session, _) = web::runtime().block_on(other(&taker, bytes, Some(vec![SocketAddr::from(([127, 0, 0, 1], port))]), None));
    let mut up = 0;
    place.until("the ratio", |v| {
        up = up.max(v.rows[0].up);
        v.rows[0].state == State::Finished
    });
    assert!(place.row(&hash).sent >= (big.len() + small.len()) as u64 && up > 0);
    assert!(std::fs::read(taker.join("big.bin")).unwrap() == big);
    web::runtime().block_on(session.stop());

    // The whole folder, by the user's wish.
    place.do_(Order::Delete(one(&hash)));
    assert!(place.manager.view().rows.is_empty() && !to.exists());
}

/// Nobody has it when it is added. It waits, holds up no other, is still there after a new start, and
/// comes by itself once someone has it.
#[test]
fn a_torrent_waits_for_someone_who_has_it() {
    let base = Scratch::new("waits");
    let film = data(3 << 20);
    std::fs::write(base.join("film.mkv"), &film).unwrap();
    let maker = Shelf::new(base.join("maker"), Net { open: false, peers: Vec::new() });
    let file = base.join("film.torrent");
    let hash = maker.make(&base.join("film.mkv"), &file, Vec::new(), &AtomicBool::new(false)).unwrap().hash;
    let bytes = std::fs::read(&file).unwrap();
    // A port that nobody answers at for now.
    let address = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let place = place("waits", vec![address]);
    place.set(|s| s.at_once = 1);
    place.add(&format!("magnet:?xt=urn:btih:{}&dn=My+film&tr=udp%3A%2F%2Fone.example%3A80", hash.to_uppercase()));
    place.until("it looks", |v| v.rows.first().is_some_and(|r| r.state == State::Looking));
    let row = place.row(&hash);
    assert_eq!((row.name.as_str(), row.torrent, row.have, row.size), ("My film", true, 0, None));
    assert!(!place.manager.view().is_coming(), "the computer may sleep while nobody has it");
    let body = data(100_000);
    let site = site(vec![("/other.zip", "application/zip", body)], true);
    let link = files(&site, &["other.zip"]).remove(0);
    place.add(&link);
    place.until("the other one", |v| v.rows.iter().any(|r| r.id == link && r.done));
    place.do_(Order::Trackers(hash.clone(), vec!["udp://two.example:80/a b".into()]));
    place.manager.watch(Some(&hash));
    place.until("the trackers", |v| v.detail.as_ref().is_some_and(|d| d.trackers == ["udp://one.example:80", "udp://two.example:80/a b"]));
    place.do_(Order::Pause(one(&hash)));
    assert_eq!((place.row(&hash).state, place.row(&hash).error), (State::Paused, None));
    place.manager.note_all();

    let shelf = Shelf::new(place.base.join("torrents2"), Net { open: false, peers: vec![address] });
    let second = Place { base: place.base.clone(), manager: Manager::new(place.base.join("list"), place.manager.web, shelf) };
    assert_eq!(second.row(&hash).name, "My film");
    second.do_(Order::Resume(one(&hash)));
    second.until("it looks again", |v| v.rows.iter().any(|r| r.id == hash && r.state == State::Looking));
    let _giver = web::runtime().block_on(other_at(address, &base, bytes, None, None));
    second.until("all of it", |v| v.rows.iter().any(|r| r.id == hash && r.done));
    let row = second.row(&hash);
    assert!(row.folder.starts_with(second.base.join("to")) && std::fs::read(row.folder.join("film.mkv")).unwrap() == film);
}

/// Paused in the middle, taken up by another start of the program, with another limit.
#[test]
fn a_torrent_goes_on_where_it_was() {
    let base = Scratch::new("goes on");
    let film = data(20 << 20);
    std::fs::write(base.join("film.mkv"), &film).unwrap();
    let place = place("goes on", Vec::new());
    // Made here, as from the menu.
    let maker = Shelf::new(base.join("maker"), Net { open: false, peers: Vec::new() });
    let file = base.join("film.torrent");
    maker.make(&base.join("film.mkv"), &file, vec!["udp://tracker.example:80".into()], &AtomicBool::new(false)).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let (_giver, address) = web::runtime().block_on(other(&base, bytes.clone(), None, Some(6 << 20)));
    let shelf = |n: usize| Shelf::new(place.base.join("torrents"), Net { open: n > 9, peers: vec![address] });
    let first = Manager::new(place.base.join("list"), place.manager.web, shelf(1));
    let place = Place { base: place.base.clone(), manager: first };
    let new = New { link: "x".into(), torrent: Some(Arc::new(bytes)), folder: place.base.join("to"), start: true, ..Default::default() };
    place.do_(Order::Add(Box::new(new)));
    place.until("some", |v| v.rows.first().is_some_and(|r| r.have > 5 << 20));
    let hash = place.manager.view().rows[0].id.clone();
    assert_eq!(place.manager.shelf.trackers(&hash), ["udp://tracker.example:80"]);
    place.do_(Order::Pause(one(&hash)));
    place.until("a pause", |v| v.rows[0].state == State::Paused);
    std::thread::sleep(Duration::from_millis(500));
    place.manager.look();
    let had = place.row(&hash).have;
    assert!(had > 5 << 20 && had < film.len() as u64);
    place.manager.note_all();

    let second = Place { base: place.base.clone(), manager: Manager::new(place.base.join("list"), place.manager.web, shelf(2)) };
    assert_eq!(second.row(&hash).state, State::Paused);
    second.do_(Order::Resume(one(&hash)));
    second.until("going on", |v| v.rows[0].have > had);
    // A new limit starts it anew, without losing anything.
    second.do_(Order::Limit(hash.clone(), 50_000));
    second.until("the limit", |v| v.rows[0].limit == 50_000 && v.rows[0].state == State::Downloading);
    assert!(second.row(&hash).have + (1 << 20) >= had, "{} of {had}", second.row(&hash).have);
    second.until("the end", |v| v.rows[0].done);
    assert!(std::fs::read(second.row(&hash).file.unwrap()).unwrap() == film);
    second.do_(Order::Recheck(hash.clone()));
    second.until("checked again", |v| v.rows[0].done);
    // It is sent to others, also after the program was started again.
    second.until("uploading", |v| v.rows[0].state == State::Uploading);
    second.manager.note_all();
    let third = Place { base: place.base.clone(), manager: Manager::new(place.base.join("list"), place.manager.web, shelf(3)) };
    for _ in 0..60 {
        third.manager.look();
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(third.row(&hash).state, State::Uploading);
}

/// Someone who could not be reached is asked again soon. The library alone would wait for ten seconds or more.
#[test]
fn a_stuck_torrent_looks_for_people_anew() {
    let base = Scratch::new("stuck");
    std::fs::write(base.join("film.mkv"), data(3 << 20)).unwrap();
    let maker = Shelf::new(base.join("maker"), Net { open: false, peers: Vec::new() });
    let file = base.join("film.torrent");
    maker.make(&base.join("film.mkv"), &file, Vec::new(), &AtomicBool::new(false)).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let address = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let place = place("stuck", vec![address]);
    let new = New { link: "x".into(), torrent: Some(Arc::new(bytes.clone())), folder: place.base.join("to"), start: true, ..Default::default() };
    place.do_(Order::Add(Box::new(new)));
    place.until("it looks", |v| v.rows.first().is_some_and(|r| r.state == State::Looking));
    // Windows takes two seconds to say that nobody answers.
    std::thread::sleep(Duration::from_millis(2500));
    let _giver = web::runtime().block_on(other_at(address, &base, bytes, None, None));
    let start = Instant::now();
    place.until("all of it", |v| v.rows[0].done);
    assert!(start.elapsed() < Duration::from_secs(7), "{:?}", start.elapsed());
}

#[test]
fn a_torrent_is_stuck_when_nothing_comes() {
    let start = Instant::now();
    let after = |n: u32| start + STUCK * n;
    let mut flow = Flow::new(start);
    assert!(!flow.is_stuck(5, 0, 0, after(0)));
    assert!(!flow.is_stuck(5, 0, 0, after(1) - Duration::from_millis(1)) && flow.is_stuck(5, 0, 0, after(1)));
    // Less and less often.
    assert!(!flow.is_stuck(5, 0, 0, after(2)) && flow.is_stuck(5, 0, 0, after(3)));
    assert!(!flow.is_stuck(5, 0, 0, after(6)) && flow.is_stuck(5, 0, 0, after(7)));
    // Something came, though no piece is complete.
    assert!(!flow.is_stuck(5, 900, 1, after(50)));
    assert!(!flow.is_stuck(5, 0, 1, after(54)), "someone is there");
    assert!(flow.is_stuck(5, 0, 1, after(55)));
    let woke = after(60);
    flow.wake(woke);
    assert!(!flow.is_stuck(5, 0, 1, woke + STUCK_AWAKE / 2) && flow.is_stuck(5, 0, 1, woke + STUCK_AWAKE));
    assert!(!flow.is_stuck(5, 0, 1, woke + STUCK_AWAKE * 2), "only once so soon");
}

#[test]
fn a_new_folder_has_a_name_that_windows_allows() {
    assert_eq!(folder_name("Trip: day 1/2?"), "Trip  day 1 2");
    assert_eq!(folder_name(" ..end. "), "end");
    assert_eq!(folder_name("..\\.."), folder_name("New folder"), "never the folder above");
    assert_eq!(folder_name_of("My film.mp4"), "My film");
    assert_eq!(folder_name_of("Program 2.10"), "Program 2.10", "a number is no kind of file");
    assert_eq!(folder_name_of("Mr. Bean goes away"), "Mr. Bean goes away");
    assert_eq!(folder_name_of(".hidden"), "hidden");
}
