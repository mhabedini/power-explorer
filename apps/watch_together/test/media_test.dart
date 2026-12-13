import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:watch_together/media/bencode.dart';
import 'package:watch_together/media/player.dart';
import 'package:watch_together/media/torrent.dart';
import 'package:watch_together/room/give.dart';
import 'package:watch_together/room/keys.dart' hide same;
import 'package:watch_together/room/keys.dart' as keys show same;
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';
import 'package:watch_together/room/watching.dart';

import 'media_seeder.dart';

class FakePlayer extends FilmPlayer {
  String? source;
  @override
  bool loaded = false, playing = false, waits = false, ended = false, failed = false;
  @override
  double? length = 600;
  double _time = 0, rate = 1;
  int _at = clock();
  int jumps = 0;
  @override
  double get time => _time + (playing && !waits ? (clock() - _at) / 1000 * rate : 0);
  void _mark() {
    _time = time;
    _at = clock();
  }

  @override
  Future<void> open(String s) async {
    source = s;
    loaded = true;
    playing = false;
    _time = 0;
  }

  @override
  void play() {
    _mark();
    playing = true;
  }

  @override
  void pause() {
    _mark();
    playing = false;
  }

  @override
  void seek(double s) {
    _time = s;
    _at = clock();
    jumps++;
  }

  @override
  void setRate(double r) {
    _mark();
    rate = r;
  }

  void stall(bool on) {
    _mark();
    waits = on;
  }

  @override
  Future<void> stop() async => loaded = false;
}

Future<void> until(String what, bool Function() ok, {int seconds = 12}) async {
  for (var i = 0; i < seconds * 50 && !ok(); i++) {
    await Future<void>.delayed(const Duration(milliseconds: 20));
  }
  expect(ok(), isTrue, reason: what);
}

void main() {
  test('a film of a torrent comes from others, checked, and jumps come first', () async {
    final dice = Random(3), film = Uint8List.fromList(List.generate(3 << 20, (_) => dice.nextInt(256)));
    const piece = 32768;
    final all = Uint8List.fromList([...'read me'.codeUnits, ...film]);
    final info = encode({
      'name': 'A torrent', 'piece length': piece, //
      'files': [{'length': 7, 'path': ['a.txt']}, {'length': film.length, 'path': ['films', 'a film.mp4']}],
      'pieces': Uint8List.fromList([for (var i = 0; i < all.length; i += piece) ...sha1.convert(all.sublist(i, min(all.length, i + piece))).bytes]),
    });
    final honest = await seeder(info, all, piece), liar = await seeder(info, all, piece, lies: true);
    final folder = await Directory.systemTemp.createTemp('watch-torrent-');
    final link = 'magnet:?xt=urn:btih:${sha1.convert(info)}&so=1&dn=a%20film.mp4';
    final t = Torrent(Magnet.read(link)!, folder, search: false, peers: [for (final s in [liar, honest]) (ip: s.address, port: s.port)]);
    final address = await t.open(patience: const Duration(seconds: 10));
    expect((t.part.name, t.magnet.linkOf(t.index!, t.part.name)), ('a film.mp4', link));
    final client = HttpClient();
    Future<(int, Uint8List)> get(Uri u, [String? range]) async {
      final q = await client.getUrl(u);
      if (range != null) q.headers.set('range', range);
      final r = await q.close(), b = BytesBuilder();
      await r.forEach(b.add);
      return (r.statusCode, b.toBytes());
    }

    final (code, late) = await get(address, 'bytes=2500000-2600000');
    expect((code, keys.same(late, film.sublist(2500000, 2600001))), (206, true));
    expect(t.share, lessThan(1), reason: 'only what was asked for first');
    final (_, whole) = await get(address);
    expect(keys.same(whole, film), isTrue);
    expect((await get(address, 'bytes=-10')).$2, film.sublist(film.length - 10));
    expect((await get(address.replace(path: '/x/film.mp4'))).$1, 404);
    client.close(force: true);
    await t.close();
    expect(await t.file.exists(), isFalse);
    await honest.close();
    await liar.close();
    await folder.delete();
  });

  test('reads magnet links and torrent files', () {
    final m = Magnet.read('Look: magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT&dn=x&tr=udp%3A%2F%2Ft.example.org%3A1%2Fannounce end')!;
    expect(hex(m.hash), '000102030405060708090a0b0c0d0e0f10111213');
    expect(m.trackers, ['udp://t.example.org:1/announce']);
    expect(Magnet.read('magnet:?xt=urn:btih:zz'), isNull);
    expect(Contents.read({'piece length': 16384, 'pieces': Uint8List(20), 'name': Uint8List(0), 'length': 1 << 40}), isNull, reason: 'too few pieces');
    expect(openTrackers(['https://t.example.org/announce', 'https://t.example.org/announce?key=1', 'https://t.example.org/abc/announce', 'http://192.168.1.1/announce', 'file:///x']), ['https://t.example.org/announce']);
  });

  test('nothing private goes to the others', () {
    expect(toShare('https://me:secret@example.com/a.mp4?x=1'), 'https://example.com/a.mp4?x=1');
    expect(toShare('content://x/1'), isNull);
    expect(pageTrouble('https://www.instagram.com/p/abc/'), startsWith('Instagram'));
    expect(pageTrouble('https://www.youtube.com/@someone'), startsWith('This page of YouTube'));
    expect(pageTrouble('https://youtu.be/dQw4w9WgXcQ') ?? pageTrouble('https://notyoutube.com/a.mp4'), isNull);
    expect(isOutside('nas.local') || isOutside('192.168.1.5') || isOutside('localhost') || isOutside('2130706433'), isFalse);
  });

  test('the fingerprint is the one of the Windows program', () async {
    final film = Uint8List.fromList([for (var i = 0; i < 300000; i++) (i * 7 ~/ 5) & 255]);
    Future<(int, String)?> print(Uint8List f) => printOf((from, n) async => (f.sublist(min(from, f.length), min(from + n, f.length)), f.length));
    expect(await print(film), (300000, 'b8933735c8127110287c5a3e439d4d41'));
    expect((await print(Uint8List.fromList('short'.codeUnits)))!.$2, '942f80361978b31a49115f581f7c3a83');
  });

  test('a film goes through the home', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    HttpOverrides.global = null;
    final dice = Random(5), film = Uint8List.fromList(List.generate(3 << 20 | 77, (_) => dice.nextInt(256)));
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(const MethodChannel('watch_together/film'), (call) async {
      final from = call.arguments['from'] as int, length = call.arguments['length'] as int;
      return {'bytes': film.sublist(min(from, film.length), min(from + length, film.length)), 'size': film.length};
    });
    final secret = Secret.random(), one = FakePlayer(), two = FakePlayer();
    final a = Watching(Room(secret, 'Ann', local: true), one), b = Watching(Room(secret, 'Bob', local: true), two);
    await a.net.open();
    await b.net.open();
    await until('meet', () => !a.room.isAlone && !b.room.isAlone);
    await a.offerFile((source: 'content://films/1', name: 'My film.mkv'));
    await until('Bob is asked', () => b.isAsked);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect((a.canGive, b.giver), (true, null), reason: 'only when the user wants it');
    a.setGive(true);
    await until('it is given', () => b.giver == a.room.me);
    await b.takeNear();
    expect((b.shares, b.trouble, two.source!.startsWith('http://127.0.0.1:')), (true, null, true));
    expect(two.source, endsWith('/My%20film.mkv'));
    await until('it is the same film', () => b.fit == 'same');
    expect(b.canGive, isFalse, reason: 'it is not passed on');
    Future<(int, String?, Uint8List)> get(String address, [String? range]) async {
      final client = HttpClient(), q = await client.getUrl(Uri.parse(address));
      if (range != null) q.headers.set('range', 'bytes=$range');
      final r = await q.close(), all = BytesBuilder();
      await r.forEach(all.add);
      client.close();
      return (r.statusCode, r.headers.value('content-range'), all.toBytes());
    }

    final all = await get(two.source!), part = await get(two.source!, '1000000-1099999'), end = await get(two.source!, '-9');
    expect((all.$1, keys.same(all.$3, film)), (200, true));
    expect((part.$1, part.$2, keys.same(part.$3, film.sublist(1000000, 1100000))), (206, 'bytes 1000000-1099999/${film.length}', true));
    expect(keys.same(end.$3, film.sublist(film.length - 9)), isTrue);
    expect((await get(two.source!, '${film.length}-')).$1, 416);
    expect((await get(two.source!.replaceFirst(RegExp(r'/[0-9a-f]{24}/'), '/${'0' * 24}/'))).$1, 404);
    a.setGive(false);
    await until('not any more', () => b.giver == null);
    expect((await get(two.source!)).$1, 503);

    // What this device has under an address of its own, as a torrent.
    final giver = await Giver.start(secret, local: true), server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((q) async {
      final from = int.parse(RegExp(r'\d+').firstMatch(q.headers.value('range')!)![0]!);
      q.response
        ..statusCode = 206
        ..headers.set('content-range', 'bytes $from-${film.length - 1}/${film.length}');
      await q.response.close().catchError((_) => null);
    }, onError: (_) {});
    giver.give('0000000b', address: 'http://127.0.0.1:${server.port}/film');
    final at = (ip: InternetAddress.loopbackIPv4, port: giver.port);
    (await Taken.from(secret, '0000000b', 'x', [at])).close();
    await expectLater(Taken.from(secret, '0000000c', 'x', [at]), throwsA(isA<NotGiven>().having((e) => e.text, 'text', startsWith('Your friend'))));
    await expectLater(Taken.from(Secret.random(), '0000000b', 'x', [at]), throwsA(isA<NotGiven>().having((e) => e.text, 'text', startsWith('The other'))));
    giver.close();
    await server.close(force: true);
    await b.close();
    await a.close();
  }, timeout: const Timeout(Duration(seconds: 50)));

  test('two players keep in step', () async {
    final secret = Secret.random(), one = FakePlayer(), two = FakePlayer()..length = 601;
    final a = Watching(Room(secret, 'Ann', local: true), one), b = Watching(Room(secret, 'Bob', local: true), two);
    await a.net.open();
    await b.net.open();
    await until('meet', () => !a.room.isAlone && !b.room.isAlone);
    expect(await a.offerLink('https://me:pw@example.com/film.mp4'), isTrue);
    await until('Bob is asked', () => b.isAsked);
    expect((two.source, b.film!.link), (null, 'https://example.com/film.mp4'));
    await until('it waits', () => !one.playing);
    await b.openTheirs();
    await until('both play', () => one.playing && two.playing);
    expect(b.fit, 'like');
    b.jump(300);
    await until('in step', () => one.jumps > 0 && (one.time - two.time).abs() < 0.06 && one.time > 300);
    two.stall(true);
    await until('Ann waits for Bob', () => !one.playing);
    two.stall(false);
    // At the end, play begins anew for both.
    await until('both play again', () => one.playing && two.playing);
    a.jump(599.6);
    await until('the end', () => a.room.stand.isOver(clock()) && b.room.stand.isOver(clock()));
    for (final p in [one, two]) {
      p.pause();
      p.ended = true;
    }
    b.toggle();
    await until('it begins anew', () => one.playing && two.playing && one.time < 5 && two.time < 5 && a.room.stand.runs);
    await until('and goes on', () => one.playing && two.playing);
    a.toggle();
    await until('both stand still', () => !one.playing && !two.playing);
    a.toggle();
    a.setSpeed(1.5);
    await until('both are faster', () => (one.rate - 1.5).abs() < 0.1 && (two.rate - 1.5).abs() < 0.1);
    await b.close();
    await until('Bob is gone', () => a.room.isAlone);
    expect(one.playing, isTrue);
    await a.close();
  }, timeout: const Timeout(Duration(seconds: 60)));
}
