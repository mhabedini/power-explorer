//! Rooms on a made-up network: slow, losing packets, with clocks that began at different times.

use super::*;

struct World {
    rooms: Vec<Option<Room>>,
    /// What each one's clock says at the start.
    clocks: Vec<u64>,
    now: u64,
    flying: Vec<(u64, usize, usize, Vec<u8>)>,
    /// Of a hundred packets so many are lost.
    loss: u64,
    seed: u64,
    /// Pairs that cannot reach each other.
    walls: Vec<(usize, usize)>,
}

fn at(i: usize) -> SocketAddr {
    SocketAddr::from(([10, 9, 9, i as u8 + 1], 5000))
}

impl World {
    fn new(names: &[&str]) -> Self {
        let secret = Secret::new();
        let rooms: Vec<_> = names.iter().map(|n| Some(Room::new(secret.clone(), n, false))).collect();
        let clocks = (0..names.len() as u64).map(|i| 1_000_000 * (i * i + 1)).collect();
        Self { rooms, clocks, now: 0, flying: Vec::new(), loss: 0, seed: 5, walls: Vec::new() }
    }

    fn meet(&mut self) {
        let now = self.clocks[0] + self.now;
        (1..self.rooms.len()).for_each(|i| self.rooms[0].as_mut().unwrap().try_at(at(i), now));
        (1..self.rooms.len()).for_each(|i| {
            let now = self.clocks[i] + self.now;
            self.rooms[i].as_mut().unwrap().try_at(at(0), now);
        });
        self.run(3000);
    }

    fn dice(&mut self) -> u64 {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.seed >> 33
    }

    fn run(&mut self, time: u64) {
        for _ in 0..time / 10 {
            self.now += 10;
            for i in 0..self.rooms.len() {
                let now = self.clocks[i] + self.now;
                let Some(room) = &mut self.rooms[i] else { continue };
                for (to, packet) in room.tick(now) {
                    self.send(i, to, packet);
                }
            }
            let due: Vec<_> = self.flying.extract_if(.., |f| f.0 <= self.now).collect();
            for (_, from, to, packet) in due {
                let now = self.clocks[to] + self.now;
                if let Some(room) = &mut self.rooms[to] {
                    room.hear(at(from), &packet, now);
                }
            }
        }
    }

    fn send(&mut self, from: usize, to: SocketAddr, packet: Vec<u8>) {
        assert!(packet.len() <= keys::LONGEST);
        let Some(to) = (0..self.rooms.len()).find(|&i| at(i) == to) else { return };
        let wall = self.walls.contains(&(from, to)) || self.walls.contains(&(to, from));
        if !wall && self.dice() % 100 >= self.loss {
            let slow = 40 + self.dice() % 20;
            self.flying.push((self.now + slow, from, to, packet));
        }
    }

    fn act(&mut self, i: usize, act: impl FnOnce(&mut Room, u64)) {
        let now = self.clocks[i] + self.now;
        act(self.rooms[i].as_mut().unwrap(), now);
    }

    fn room(&self, i: usize) -> &Room {
        self.rooms[i].as_ref().unwrap()
    }

    fn place(&self, i: usize) -> i64 {
        self.room(i).stand.place(self.clocks[i] + self.now)
    }

    /// Everybody says how they stand: ready, unless given.
    fn report(&mut self, late: &[usize]) {
        for i in 0..self.rooms.len() {
            if self.rooms[i].is_some() {
                let film = self.room(i).stand.film.as_ref().map_or(String::new(), |f| f.id.clone());
                self.act(i, |r, now| r.report(&film, "same", late.contains(&i), if late.contains(&i) { "net" } else { "" }, -1, 0, now));
            }
        }
    }

    fn run_with(&mut self, time: u64, late: &[usize]) {
        for _ in 0..time / 50 {
            self.report(late);
            self.run(50);
        }
    }
}

fn film() -> Film {
    Film { name: "A film.mkv".into(), len: 6000.0, size: 5, print: "ab".repeat(16), ..Default::default() }
}

fn texts(room: &Room) -> Vec<String> {
    room.lines().iter().filter(|l| !l.did).map(|l| l.text.clone()).collect()
}

#[test]
fn everybody_sees_the_same_place() {
    let mut w = World::new(&["Ann", "Bob"]);
    w.meet();
    assert_eq!(w.room(0).people().iter().map(|p| p.here.name.as_str()).collect::<Vec<_>>(), ["Ann", "Bob"]);
    w.act(0, |r, now| r.offer(film(), 60_000, true, now));
    w.run(500);
    assert!(!w.room(0).stand.runs() && !w.room(1).stand.runs(), "it waits for Bob");
    w.run_with(3000, &[]);
    let (a, b) = (w.place(0), w.place(1));
    assert!(w.room(1).stand.runs() && (a - b).abs() <= 15 && (62_000..63_000).contains(&a), "{a} {b}");
    // Bob jumps, Ann makes it faster, Bob pauses.
    w.act(1, |r, now| r.jump(600_000, now));
    w.run_with(1000, &[]);
    w.act(0, |r, now| r.set_speed(2.0, now));
    w.run_with(1000, &[]);
    assert!((w.place(0) - w.place(1)).abs() <= 25 && (602_500..603_200).contains(&w.place(0)), "{} {}", w.place(0), w.place(1));
    w.act(1, |r, now| r.play(false, now));
    w.run_with(500, &[]);
    assert!(w.place(0) == w.place(1) && !w.room(0).stand.play);
    let did: Vec<_> = w.room(0).lines().iter().filter(|l| l.did).map(|l| (l.name.as_str(), l.text.as_str())).collect();
    assert_eq!(did, [("Bob", "came"), ("Ann", "film"), ("Bob", "jump"), ("Ann", "speed"), ("Bob", "pause")]);
}

#[test]
fn after_its_end_play_begins_anew() {
    let mut w = World::new(&["Ann", "Bob"]);
    w.meet();
    let end = (film().len * 1000.0) as i64;
    w.act(0, |r, now| r.offer(film(), end - 1000, true, now));
    w.run_with(4000, &[]);
    let now = w.clocks[1] + w.now;
    assert!(w.place(1) == end && w.room(1).stand.is_over(now) && !w.room(1).stand.plays(now));
    // Both press at once, and the friend must not pause what the other began.
    w.act(1, |r, now| r.play(!r.stand.plays(now), now));
    w.act(0, |r, now| r.play(!r.stand.plays(now), now));
    w.run_with(1500, &[]);
    assert!((500..2500).contains(&w.place(0)) && (w.place(0) - w.place(1)).abs() <= 25, "{} {}", w.place(0), w.place(1));
    // The same when it was paused there.
    w.act(0, |r, now| r.jump(end, now));
    w.act(0, |r, now| r.play(false, now));
    w.run_with(500, &[]);
    w.act(1, |r, now| r.play(true, now));
    w.run_with(1000, &[]);
    assert!((500..1500).contains(&w.place(0)) && w.room(0).stand.runs(), "{}", w.place(0));
}

#[test]
fn both_press_at_once_and_agree() {
    let mut w = World::new(&["Ann", "Bob", "Cid"]);
    w.meet();
    w.act(0, |r, now| r.offer(film(), 0, true, now));
    w.run_with(2000, &[]);
    for round in 0..10 {
        w.act(0, |r, now| r.jump(1000 * round, now));
        w.act(1, |r, now| r.play(round % 2 == 0, now));
        w.act(2, |r, now| r.jump(50_000 + round, now));
        w.run_with(600, &[]);
        let same = |i: usize| (w.room(i).stand.rev, w.room(i).stand.by.clone(), w.room(i).stand.play);
        assert!(same(0) == same(1) && same(1) == same(2));
        assert!((w.place(0) - w.place(2)).abs() <= 30);
    }
}

#[test]
fn chat_comes_through_a_bad_line_once_and_in_order() {
    let mut w = World::new(&["Ann", "Bob"]);
    w.loss = 30;
    w.meet();
    w.run(8000);
    let long = "سلام ".repeat(150);
    for i in 0..12 {
        w.act(i % 2, |r, now| r.write(&format!("{i} {long}"), now));
        w.run(1100);
    }
    w.run(6000);
    let expected: Vec<String> = (0..12).map(|i| format!("{i} {long}").trim().to_owned()).collect();
    assert_eq!(texts(w.room(0)), expected);
    assert_eq!(texts(w.room(1)), expected);
}

#[test]
fn it_waits_for_who_is_late_or_goes_on_without() {
    let mut w = World::new(&["Ann", "Bob"]);
    w.meet();
    w.act(0, |r, now| r.offer(film(), 0, true, now));
    w.run_with(2000, &[]);
    assert!(w.room(0).stand.runs());
    // A moment is nothing.
    w.run_with(500, &[1]);
    assert!(w.room(0).stand.runs());
    w.run_with(200, &[]);
    w.run_with(1500, &[1]);
    let bob = w.room(1).me.clone();
    assert_eq!(w.room(0).stand.hold, [bob.clone()]);
    let stopped = w.place(0);
    w.run_with(1000, &[1]);
    assert_eq!(w.place(0), stopped);
    w.run_with(1500, &[]);
    assert!(w.room(0).stand.runs() && w.place(0) > stopped);
    // Late again, and this time Ann goes on.
    w.run_with(1500, &[1]);
    w.act(0, |r, now| r.go_on_without(now));
    w.run_with(3000, &[1]);
    assert!(w.room(0).stand.runs() && w.room(1).stand.skip == [bob]);
    w.run_with(500, &[]);
    assert!(w.room(0).stand.skip.is_empty(), "Bob caught up");
    // Nobody is waited for.
    w.act(1, |r, now| r.set_wait(false, now));
    w.run_with(2000, &[1]);
    assert!(w.room(0).stand.runs());
}

#[test]
fn leaving_never_stops_the_others() {
    for politely in [true, false] {
        let mut w = World::new(&["Ann", "Bob"]);
        w.meet();
        w.act(0, |r, now| r.offer(film(), 0, true, now));
        w.run_with(2000, &[]);
        w.run_with(1500, &[1]);
        assert!(!w.room(0).stand.runs(), "it waits for Bob");
        let mut bob = w.rooms[1].take().unwrap();
        if politely {
            for (to, p) in bob.leave() {
                w.send(1, to, p);
            }
        }
        w.run_with(if politely { 1000 } else { 26_000 }, &[]);
        assert!(w.room(0).stand.runs(), "politely: {politely}");
        assert!(w.room(0).is_alone());
        assert_eq!(w.room(0).lines().last().unwrap().text, "left");
    }
}

#[test]
fn a_lost_connection_comes_back() {
    let mut w = World::new(&["Ann", "Bob"]);
    w.meet();
    w.act(0, |r, now| r.offer(film(), 0, true, now));
    w.run_with(2000, &[]);
    w.walls = vec![(0, 1)];
    w.run_with(30_000, &[]);
    assert!(w.room(0).is_alone() && w.room(1).is_alone() && w.room(0).stand.runs());
    w.act(0, |r, now| r.write("Are you there?", now));
    w.act(0, |r, now| r.jump(1_000_000, now));
    w.run_with(1000, &[]);
    w.walls.clear();
    w.run_with(15_000, &[]);
    assert_eq!(w.room(1).people().len(), 2);
    assert_eq!(texts(w.room(1)), ["Are you there?"]);
    assert!((w.place(0) - w.place(1)).abs() <= 25 && w.place(1) > 1_000_000);
}

/// Bob and Cid only reach Ann, who passes everything on.
#[test]
fn one_passes_on_what_the_others_say() {
    let mut w = World::new(&["Ann", "Bob", "Cid"]);
    w.walls = vec![(1, 2)];
    w.meet();
    w.run(5000);
    assert_eq!(w.room(1).people().len(), 3);
    w.act(1, |r, now| r.offer(film(), 5000, true, now));
    w.act(2, |r, now| r.write("Hi Bob", now));
    w.run_with(3000, &[]);
    assert_eq!(texts(w.room(1)), ["Hi Bob"]);
    assert!((w.place(1) - w.place(2)).abs() <= 30 && w.room(2).stand.runs());
    let cid = w.rooms[2].take().unwrap().leave();
    cid.into_iter().for_each(|(to, p)| w.send(2, to, p));
    w.run_with(1000, &[]);
    assert_eq!(w.room(1).people().len(), 2);
}

#[test]
fn others_find_each_other_through_one() {
    let mut w = World::new(&["Ann", "Bob", "Cid", "Dan"]);
    w.meet();
    w.run(4000);
    for i in 0..4 {
        let direct = w.room(i).people().iter().filter(|p| p.trip.is_some()).count();
        assert_eq!(direct, 3, "person {i}");
    }
}

#[test]
fn who_comes_later_sees_the_film_and_the_chat() {
    let mut w = World::new(&["Ann", "Bob", "Cid"]);
    let cid = w.rooms[2].take();
    w.act(0, |r, now| r.offer(film(), 90_000, true, now));
    w.act(0, |r, now| (0..60).for_each(|i| r.write(&i.to_string(), now)));
    w.run_with(4000, &[]);
    w.act(0, |r, now| r.try_at(at(1), now));
    w.run_with(4000, &[1]);
    assert!(!w.room(0).stand.runs(), "the first friend is waited for");
    w.run_with(1000, &[]);
    assert_eq!(texts(w.room(1)), (10..60).map(|i| i.to_string()).collect::<Vec<_>>());
    assert!((w.place(0) - w.place(1)).abs() <= 25 && w.room(0).stand.runs(), "and then it goes on");
    w.rooms[2] = cid;
    w.act(0, |r, now| r.try_at(at(2), now));
    w.run_with(4000, &[2]);
    assert!(w.room(0).people().len() == 3 && w.room(0).stand.hold.is_empty(), "it does not stop for Cid, who comes later");
}

/// Two ways to the same person, as in one home with two networks.
#[test]
fn a_second_way_to_the_same_person_is_closed() {
    let secret = Secret::new();
    let (mut a, mut b) = (Room::new(secret.clone(), "Ann", false), Room::new(secret, "Bob", false));
    let ways = |i: u8| (SocketAddr::from(([10, 9, 9, i], 5000)), SocketAddr::from(([192, 168, 1, i], 5000)));
    a.try_at(ways(2).0, 0);
    a.try_at(ways(2).1, 0);
    for now in (0..10_000).step_by(20) {
        for (to, p) in a.tick(now) {
            b.hear(if to == ways(2).0 { ways(1).0 } else { ways(1).1 }, &p, now);
        }
        for (to, p) in b.tick(now) {
            a.hear(if to == ways(1).0 { ways(2).0 } else { ways(2).1 }, &p, now);
        }
    }
    for r in [&a, &b] {
        assert_eq!(r.links.iter().filter(|l| l.live).count(), 1);
        assert_eq!(r.people().len(), 2);
    }
    assert_eq!(a.links.iter().find(|l| l.live).unwrap().mark, b.links.iter().find(|l| l.live).unwrap().mark);
}

/// Nobody is called or heard outside of the home, also when a friend names such an address.
#[test]
fn a_room_stays_at_home() {
    let secret = Secret::new();
    let (mut a, mut b) = (Room::new(secret.clone(), "Ann", false), Room::new(secret, "Bob", false));
    let (far, near) = (SocketAddr::from(([9, 9, 9, 9], 5000)), SocketAddr::from(([192, 168, 1, 9], 5000)));
    let far_six = "[2001:4860:4860::8888]:5000".parse().unwrap();
    a.try_at(far, 0);
    a.try_at(far_six, 0);
    assert!(a.tick(0).is_empty());
    b.try_at(near, 0);
    let hello = b.tick(0).remove(0).1;
    for from in [far, far_six, (far.ip(), 80).into()] {
        a.hear(from, &hello, 100);
        a.hear(from, &b.knock(), 100);
        assert!(a.links.is_empty() && a.tick(200).is_empty(), "{from}");
    }
    a.hear(near, &hello, 300);
    assert_eq!(a.links.len(), 1);
}

#[test]
fn strangers_and_old_packets_get_nowhere() {
    let mut w = World::new(&["Ann", "Bob"]);
    let hello = w.rooms[1].as_mut().map(|r| {
        r.try_at(at(0), 0);
        r.tick(0).remove(0).1
    });
    w.meet();
    let hello = hello.unwrap();
    // The old hello from another place, again and again.
    for i in 0..2000u64 {
        w.act(0, |r, now| r.hear(SocketAddr::from(([10, 7, 7, (i % 250) as u8], 6000)), &hello, now + i));
    }
    w.run(1000);
    assert_eq!(w.room(0).people().len(), 2);
    assert!(w.room(0).links.len() <= LINKS);
    // Someone with another room's key.
    let mut stranger = Room::new(Secret::new(), "Eve", false);
    stranger.try_at(at(0), 0);
    let packet = stranger.tick(0).remove(0).1;
    let before = w.room(0).links.len();
    w.act(0, |r, now| r.hear(at(9), &packet, now));
    assert_eq!(w.room(0).links.len(), before);
}

/// Somebody with the link sends what no program of ours would.
#[test]
fn a_bad_guest_cannot_break_anything() {
    let mut w = World::new(&["Ann", "Eve"]);
    w.meet();
    w.act(0, |r, now| r.offer(film(), 0, true, now));
    w.run_with(1000, &[]);
    let eve = w.room(1).me.clone();
    let before = w.room(0).stand.clone();
    let stand = |change: &dyn Fn(&mut Value)| {
        let mut e = serde_json::to_value(Stand { rev: 50, by: eve.clone(), at: 2_000_000, film: Some(Film { id: "00000001".into(), by: eve.clone(), ..film() }), ..Default::default() }).unwrap();
        (e["k"], e["n"]) = ("room".into(), 0.into());
        change(&mut e);
        json!({"t": "say", "e": e})
    };
    let bad = [
        stand(&|e| e["film"]["link"] = "file:///C:/Windows/system.ini".into()),
        stand(&|e| (e["film"]["kind"], e["film"]["link"]) = ("web".into(), "C:\\Windows".into())),
        stand(&|e| (e["film"]["kind"], e["film"]["link"]) = ("web".into(), "https://a/ b".into())),
        stand(&|e| (e["film"]["kind"], e["film"]["link"]) = ("torrent".into(), "https://a/b".into())),
        stand(&|e| e["film"]["len"] = (-5).into()),
        stand(&|e| e["film"]["id"] = "../../x".into()),
        stand(&|e| e["rev"] = u64::MAX.into()),
        stand(&|e| e["pos"] = i64::MIN.into()),
        stand(&|e| e["at"] = i64::MAX.into()),
        stand(&|e| e["at"] = i64::MIN.into()),
        stand(&|e| e["hold"] = json!(["me"])),
        stand(&|e| e["hold"] = json!(vec!["0123456789abcdef"; 500])),
        json!({"t": "say", "e": {"k": "here", "by": 5}}),
        json!({"t": "say", "e": {"k": "here", "by": "0123456789abcdef", "n": 1, "got": 1e300}}),
        json!({"t": "say"}), json!({"t": 5}), json!([1, 2]), json!("x"),
        json!({"t": "peers", "list": ["127.0.0.1:5000", "x", 5, "9.9.9.9:53", "0.0.0.0:0"]}),
        json!({"t": "pong", "a": i64::MIN, "b": i64::MAX}),
    ];
    for message in &bad {
        w.act(1, |r, _| r.links[0].send(message));
        w.run_with(300, &[]);
    }
    assert_eq!(w.room(0).people().len(), 2, "still connected");
    assert_eq!((w.room(0).stand.film.clone(), w.room(0).stand.speed), (before.film, 1.0));
    assert_eq!(w.room(0).links.len(), 1, "no address of a server or of this computer is tried");
    // What is allowed is made harmless.
    w.act(1, |r, _| r.links[0].send(&stand(&|e| (e["film"]["name"], e["speed"]) = ("a\u{202E}\n<b>".into(), 1000.0.into()))));
    w.run_with(300, &[]);
    assert_eq!(w.room(0).stand.film.as_ref().unwrap().name, "a <b>");
    assert_eq!(w.room(0).stand.speed, 4.0);
    // Chat without end.
    for i in 0..100 {
        w.act(1, |r, now| r.write(&format!("spam {i}"), now));
    }
    w.run_with(3000, &[]);
    assert!(texts(w.room(0)).len() <= PAST + 10, "{}", texts(w.room(0)).len());
}

#[test]
fn a_room_has_its_limit() {
    let names = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let mut w = World::new(&names);
    // Everybody knows only the first, and hears of the others from there.
    w.meet();
    w.run(20_000);
    let inside = (0..9).filter(|&i| w.room(i).people().len() == PEOPLE).count();
    assert!(inside >= 7, "{inside}");
    assert!((0..9).all(|i| w.room(i).people().len() <= PEOPLE + 1));
}

/// Word for word as the phone app writes it.
#[test]
fn the_phone_is_understood() {
    let mut w = World::new(&["Ann", "Phone"]);
    w.meet();
    let by = w.room(1).me.clone();
    let text = r#"{"k":"room","n":0,"rev":2,"by":"BY","film":{"id":"8e506ae0","kind":"file","name":"x","len":600.0,"size":0,"print":"","link":"","by":"BY"},"play":true,"speed":1.0,"pos":123000,"at":2000500,"hold":[],"skip":[],"wait":true,"what":"jump"}"#;
    let e: Value = serde_json::from_str(&text.replace("BY", &by)).unwrap();
    w.act(1, |r, _| r.links[0].send(&json!({"t": "say", "e": e})));
    w.run(500);
    assert_eq!((w.room(0).stand.what.as_str(), w.room(0).stand.rev), ("jump", 2));
}

/// Bob does something just when a program makes the film wait. Whoever has the larger number, it counts.
#[test]
fn waiting_never_undoes_what_somebody_did() {
    for round in 0..12 {
        let mut w = World::new(&["Ann", "Bob"]);
        w.meet();
        w.act(0, |r, now| r.offer(film(), 0, true, now));
        w.run_with(2000, &[]);
        let ann = w.room(0).me.clone();
        w.act(0, |r, now| r.change(now, "hold", |s| s.hold.push(ann)));
        w.act(1, |r, now| match round % 3 {
            0 => r.jump(700_000, now),
            1 => r.set_speed(1.5, now),
            _ => r.play(false, now),
        });
        w.run_with(1500, &[]);
        let s = &w.room(0).stand;
        assert_eq!((s.rev, &s.by), (w.room(1).stand.rev, &w.room(1).stand.by));
        match round % 3 {
            0 => assert!(w.place(0) > 700_000 && s.runs(), "round {round}"),
            1 => assert!(s.speed == 1.5 && s.runs(), "round {round}"),
            _ => assert!(!s.play, "round {round}"),
        }
    }
}

/// A phone that is imitated on a computer with two networks: it finds the computer in both, and hears only answers
/// from where it sent its last packet to.
#[test]
fn an_imitated_phone_hears_the_computer() {
    let mut w = World::new(&["Computer", "Phone"]);
    // Where the computer is for the phone, and the phone for the computer when it was called there.
    let other = |ip: u8| SocketAddr::from(([10, 8, 4, ip], 5000));
    let (ways, seen) = ([at(0), other(1)], [at(1), other(2)]);
    w.act(0, |r, now| r.offer(film(), 60_000, true, now));
    w.act(1, |r, now| r.try_at(ways[0], now));
    // It knocked in the second network.
    w.act(0, |r, now| r.try_at(other(3), now));
    let mut last = 0;
    for _ in 0..200 {
        w.now += 20;
        let (computer, phone) = (w.clocks[0] + w.now, w.clocks[1] + w.now);
        for (to, packet) in w.rooms[1].as_mut().unwrap().tick(phone) {
            last = (to == ways[1]) as usize;
            w.act(0, |r, now| r.hear(seen[last], &packet, now));
        }
        for (to, packet) in w.rooms[0].as_mut().unwrap().tick(computer) {
            if to == other(3) {
                w.act(1, |r, now| r.hear(ways[1], &packet, now));
            } else if to == seen[last] {
                w.act(1, |r, now| r.hear(ways[last], &packet, now));
            }
        }
    }
    assert_eq!(w.room(1).people().len(), 2);
    assert_eq!(w.room(1).stand.film.as_ref().map(|f| &f.name), Some(&film().name));
}
