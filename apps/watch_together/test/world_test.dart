import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:watch_together/media/bencode.dart';
import 'package:watch_together/room/dht.dart';
import 'package:watch_together/room/keys.dart';
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';

At at(int i) => (ip: InternetAddress('10.9.9.${i + 1}'), port: 5000);

/// Rooms on a made-up network: slow, losing packets, with clocks that began at different times.
class World {
  World(List<String> names) {
    final secret = Secret.random();
    rooms = [for (final n in names) Room(secret, n)];
  }
  late List<Room?> rooms;
  final dice = Random(5);
  var now = 0, loss = 0;
  final flying = <(int, int, int, Uint8List)>[];
  var walls = <(int, int)>{};

  int clockOf(int i) => 1000000 * (i * i + 1) + now;
  Room room(int i) => rooms[i]!;
  int place(int i) => room(i).stand.place(clockOf(i));

  void send(int from, At to, Uint8List packet) {
    expect(packet.length, lessThanOrEqualTo(longest));
    final i = List.generate(rooms.length, at).indexWhere((a) => keyOf(a) == keyOf(to));
    if (i < 0 || walls.contains((from, i)) || walls.contains((i, from)) || dice.nextInt(100) < loss) return;
    flying.add((now + 40 + dice.nextInt(20), from, i, packet));
  }

  void run(int time, {List<int> late = const [], bool reports = false}) {
    for (var t = 0; t < time; t += 10) {
      now += 10;
      for (var i = 0; i < rooms.length; i++) {
        final r = rooms[i];
        if (r == null) continue;
        if (reports && t % 50 == 0) r.report(film: r.stand.film?.id ?? '', fit: 'same', late: late.contains(i), why: late.contains(i) ? 'net' : '', now: clockOf(i));
        for (final (to, p) in r.tick(clockOf(i))) {
          send(i, to, p);
        }
      }
      final due = flying.where((f) => f.$1 <= now).toList();
      flying.removeWhere((f) => f.$1 <= now);
      for (final (_, from, to, p) in due) {
        rooms[to]?.hear(at(from), p, clockOf(to));
      }
    }
  }

  void meet() {
    for (var i = 1; i < rooms.length; i++) {
      room(0).tryAt(at(i), clockOf(0));
      room(i).tryAt(at(0), clockOf(i));
    }
    run(3000);
  }
}

final film = Film(kind: Source.file, name: 'A film.mkv', len: 6000, size: 5, print: 'ab' * 16);
List<String> texts(Room r) => [for (final l in r.lines.where((l) => !l.did)) l.text];

void main() {
  test('everybody sees the same place', () {
    final w = World(['Ann', 'Bob'])..meet();
    w.room(0).offer(film, 60000, true, w.clockOf(0));
    w.run(500);
    expect(w.room(1).stand.runs, isFalse, reason: 'it waits for Bob');
    w.run(3000, reports: true);
    expect(w.room(1).stand.runs, isTrue);
    expect((w.place(0) - w.place(1)).abs(), lessThan(16));
    expect(w.place(0), inInclusiveRange(62000, 63000));
    w.room(1).jump(600000, w.clockOf(1));
    w.run(1000, reports: true);
    w.room(0).setSpeed(2, w.clockOf(0));
    w.run(1000, reports: true);
    expect((w.place(0) - w.place(1)).abs(), lessThan(26));
    w.room(1).play(false, w.clockOf(1));
    w.run(500, reports: true);
    expect(w.place(0), w.place(1));
    expect([for (final l in w.room(0).lines) l.text], ['came', 'film', 'jump', 'speed', 'pause']);
  });

  test('after its end, play begins anew', () {
    final w = World(['Ann', 'Bob'])..meet();
    w.room(0).offer(film, 5999000, true, w.clockOf(0));
    w.run(4000, reports: true);
    void press(int i) => w.room(i).play(!w.room(i).stand.plays(w.clockOf(i)), w.clockOf(i));
    expect(w.place(1), 6000000);
    expect(w.room(1).stand.plays(w.clockOf(1)), isFalse);
    press(1);
    press(0);
    w.run(1500, reports: true);
    expect(w.place(0), inInclusiveRange(500, 2500));
    expect((w.place(0) - w.place(1)).abs(), lessThan(26));
    w.room(0).jump(6000000, w.clockOf(0));
    w.room(0).play(false, w.clockOf(0));
    w.run(500, reports: true);
    press(1);
    w.run(1000, reports: true);
    expect(w.place(0), inInclusiveRange(500, 1500));
    expect(w.room(0).stand.runs, isTrue);
  });

  test('chat comes through a bad line, once and in order', () {
    final w = World(['Ann', 'Bob'])..loss = 30;
    w.meet();
    w.run(8000);
    final sent = <String>[];
    for (var i = 0; i < 10; i++) {
      sent.add('$i ${'سلام ' * 150}'.trim());
      w.room(i % 2).write(sent.last, w.clockOf(i % 2));
      w.run(1100);
    }
    w.run(6000);
    expect(texts(w.room(0)), sent);
    expect(texts(w.room(1)), sent);
  });

  test('it waits for who is late, or goes on without', () {
    final w = World(['Ann', 'Bob'])..meet();
    w.room(0).offer(film, 0, true, w.clockOf(0));
    w.run(2000, reports: true);
    w.run(1500, late: [1], reports: true);
    expect(w.room(0).stand.hold, [w.room(1).me]);
    w.run(1500, reports: true);
    expect(w.room(0).stand.runs, isTrue);
    w.run(1500, late: [1], reports: true);
    w.room(0).goOnWithout(w.clockOf(0));
    w.run(3000, late: [1], reports: true);
    expect(w.room(0).stand.runs, isTrue);
    w.run(500, reports: true);
    expect(w.room(0).stand.skip, isEmpty);
  });

  test('waiting never undoes what somebody did', () {
    for (var round = 0; round < 12; round++) {
      final w = World(['Ann', 'Bob'])..meet();
      w.room(0).offer(film, 0, true, w.clockOf(0));
      w.run(2000, reports: true);
      // Ann's device falls behind for as long as it takes to say so, and Bob jumps before he hears of it.
      while (w.room(0).stand.hold.isEmpty) {
        w.run(50, late: [0], reports: true);
      }
      w.room(1).jump(700000, w.clockOf(1));
      w.run(1500, reports: true);
      expect(w.room(0).stand.rev, w.room(1).stand.rev);
      expect(w.place(0), greaterThan(700000), reason: 'round $round');
    }
  });

  test('leaving never stops the others', () {
    for (final politely in [true, false]) {
      final w = World(['Ann', 'Bob'])..meet();
      w.room(0).offer(film, 0, true, w.clockOf(0));
      w.run(2000, reports: true);
      w.run(1500, late: [1], reports: true);
      expect(w.room(0).stand.runs, isFalse);
      final bye = politely ? w.room(1).leave() : const <Packet>[];
      w.rooms[1] = null;
      for (final (to, p) in bye) {
        w.send(1, to, p);
      }
      w.run(politely ? 1000 : 26000, reports: true);
      expect(w.room(0).stand.runs, isTrue);
      expect(w.room(0).isAlone, isTrue);
    }
  });

  test('a lost connection comes back, and one passes on for the others', () {
    final w = World(['Ann', 'Bob', 'Cid'])..walls = {(1, 2)};
    w.meet();
    w.run(5000);
    expect(w.room(1).people.length, 3);
    w.room(2).write('Hi Bob', w.clockOf(2));
    w.run(1000);
    expect(texts(w.room(1)), ['Hi Bob']);
    w.walls = {(0, 1), (1, 2)};
    w.run(30000);
    expect(w.room(1).isAlone, isTrue);
    w.walls = {(1, 2)};
    w.run(15000);
    expect(w.room(1).people.length, 3);
  });

  test('a bad guest cannot break anything', () {
    final w = World(['Ann', 'Eve'])..meet();
    w.room(0).offer(film, 0, true, w.clockOf(0));
    w.run(1000, reports: true);
    final before = w.room(0).stand;
    Map<String, Object?> stand(void Function(Map<String, Object?> e, Map<String, Object?> f) act) {
      final f = Map<String, Object?>.of(film.withIt(id: '00000001', by: w.room(1).me).toJson());
      final e = Stand(rev: 50, by: w.room(1).me, at: w.clockOf(1)).toEvent()..['film'] = f;
      act(e, f);
      return e;
    }

    for (final e in <Object?>[
      stand((e, f) => f['link'] = 'file:///etc/passwd'),
      stand((e, f) => f.addAll({'kind': 'web', 'link': '/etc/passwd'})),
      stand((e, f) => f.addAll({'kind': 'torrent', 'link': 'https://a/b'})),
      stand((e, f) => f['len'] = -5),
      stand((e, f) => f['id'] = '../../x'),
      stand((e, f) => e['rev'] = 1 << 49),
      stand((e, f) => e['pos'] = -1),
      stand((e, f) => e['at'] = 1 << 49),
      stand((e, f) => e['hold'] = ['me']),
      stand((e, f) => e['hold'] = 5),
      {'k': 'here', 'by': 5}, {'k': 'here', 'by': '0123456789abcdef', 'n': 1, 'got': 1e300, 'name': []}, null, [1], 'x', //
    ]) {
      w.room(0).debugEvent(e, w.clockOf(0));
      w.run(100, reports: true);
    }
    expect(w.room(0).stand.film!.name, before.film!.name);
    w.room(0).debugEvent(stand((e, f) {
      f['name'] = 'a\u202E\n<b>';
      e['speed'] = 1000;
    }), w.clockOf(0));
    expect((w.room(0).stand.film!.name, w.room(0).stand.speed), ('a <b>', 4.0));
  });

  /// It finds the computer in both of its networks, and hears only answers from where it sent its last packet to.
  test('an imitated phone hears the computer', () {
    final w = World(['Computer', 'Phone']);
    // Where the computer is for the phone, and the phone for the computer when it was called there.
    At other(int i) => (ip: InternetAddress('10.8.4.$i'), port: 5000);
    final ways = [at(0), other(1)], seen = [at(1), other(2)];
    w.room(0).offer(film, 60000, true, w.clockOf(0));
    w.room(1).tryAt(ways[0], w.clockOf(1));
    // It knocked in the second network.
    w.room(0).tryAt(other(3), w.clockOf(0));
    var last = 0;
    for (var i = 0; i < 200; i++) {
      w.now += 20;
      for (final (to, p) in w.room(1).tick(w.clockOf(1))) {
        last = keyOf(to) == keyOf(ways[1]) ? 1 : 0;
        w.room(0).hear(seen[last], p, w.clockOf(0));
      }
      for (final (to, p) in w.room(0).tick(w.clockOf(0))) {
        if (keyOf(to) == keyOf(other(3))) {
          w.room(1).hear(ways[1], p, w.clockOf(1));
        } else if (keyOf(to) == keyOf(seen[last])) {
          w.room(1).hear(ways[last], p, w.clockOf(1));
        }
      }
    }
    expect(w.room(1).people.length, 2);
    expect(w.room(1).stand.film?.name, film.name);
  });

  test('two rooms meet over real sockets', () async {
    final secret = Secret.random();
    final a = RoomNet(Room(secret, 'Ann', local: true)), b = RoomNet(Room(secret, 'Bob', local: true));
    await a.open();
    await b.open();
    Future<void> until(bool Function() ok) async {
      for (var i = 0; i < 600 && !ok(); i++) {
        await Future<void>.delayed(const Duration(milliseconds: 20));
      }
      expect(ok(), isTrue);
    }

    await until(() => !a.room.isAlone && !b.room.isAlone);
    a.room.write('Hello Bob', clock());
    await until(() => texts(b.room).contains('Hello Bob'));
    b.close();
    await until(() => a.room.isAlone);
    a.close();
  });

  /// With `WITH` set to a room link of the Windows program, which runs in a test beside this one.
  test('talks with the Windows program', () async {
    final link = Platform.environment['WITH'];
    if (link == null) return;
    final net = RoomNet(Room(Secret.read(link)!, 'Phone', local: true));
    await net.open();
    final room = net.room;
    Future<void> until(String what, bool Function() ok) async {
      for (var i = 0; i < 700 && !ok(); i++) {
        await Future<void>.delayed(const Duration(milliseconds: 20));
        room.report(film: room.stand.film?.id ?? '', fit: 'same', now: clock());
      }
      printOnFailure('$what: ${jsonEncode(room.stand.toEvent())}');
      expect(ok(), isTrue, reason: what);
    }

    await until('meets', () => !room.isAlone);
    await until('hears of the film', () => room.stand.film != null);
    await until('plays', () => room.stand.runs);
    room.write('سلام from the phone', clock());
    room.jump(123000, clock());
    await until('stays', () => room.stand.place(clock()) > 126000);
    room.play(false, clock());
    await until('chat', () => texts(room).contains('Hello phone'));
    net.close();
  });

  test('bencode reads what it writes, and no rubbish', () {
    final v = {'a': 1, 'b': [utf8.encode('x'), -5], 'c': {'d': utf8.encode('')}};
    expect(encode(decode(encode(v))), encode(v));
    for (final bad in ['', 'd', 'l', '99999999:a', 'd1:t4:abc', 'i5', 'di1ei2ee', 'llllllllllllllllllllle']) {
      expect(decode(utf8.encode(bad)), isNull, reason: bad);
    }
  });

  test('only people are spoken to', () {
    for (final (text, good) in [('9.9.9.9:5000', true), ('9.9.9.9:53', false), ('192.168.1.1:5000', false), ('127.0.0.1:5000', false), ('100.70.0.1:5000', false), ('[2001:4860::1]:5000', true), ('[fe80::1]:5000', false)]) {
      expect(isPublic(readAt(text)!), good, reason: text);
    }
  });

  /// With `HOME_LINK` set to the link of the Windows test `waits_for_a_phone`: in the real networks at home, or with `VIA` only through
  /// that port of this computer, as from a phone that is imitated on it.
  test('meets the Windows program at home', () async {
    final link = Platform.environment['HOME_LINK'], via = Platform.environment['VIA'];
    if (link == null) return;
    final net = RoomNet(Room(Secret.read(link)!, 'Phone', local: via != null), near: via == null ? const [] : [readAt('127.0.0.1:$via')!]);
    final since = Stopwatch()..start();
    await net.open();
    while (!net.room.isLinked && since.elapsed.inSeconds < 20) {
      await Future<void>.delayed(const Duration(milliseconds: 20));
    }
    // ignore: avoid_print
    print('met after ${since.elapsedMilliseconds} ms');
    expect(net.room.isLinked, isTrue);
    await Future<void>.delayed(const Duration(seconds: 2));
    expect(net.room.people.length, 2);
    net.close();
  });
}
