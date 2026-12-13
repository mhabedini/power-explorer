import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:watch_together/media/tube.dart';
import 'package:watch_together/room/keys.dart' hide same;
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';
import 'package:watch_together/room/watching.dart';

import 'media_test.dart' show FakePlayer;

/// A page of YouTube that does what it is told.
class FakeSight implements TubeSight {
  String page = '';
  void Function(String)? hear;
  final told = <String>[];
  int did = 0, state = -1;
  double time = 0;

  @override
  void load(String p, void Function(String) h) {
    page = p;
    hear = h;
    did = 0;
    state = -1;
    time = 0;
  }

  @override
  void run(String script) {
    final m = RegExp(r'^act\((\d+), function \(\) \{ (.*); \}\)$').firstMatch(script)!;
    did = int.parse(m[1]!);
    told.add(m[2]!);
    if (m[2] == 'p.playVideo()') state = 1;
    if (m[2] == 'p.pauseVideo()') state = 2;
    if (m[2]!.startsWith('p.seekTo(')) time = double.parse(RegExp(r'\d[\d.]*').firstMatch(m[2]!)![0]!);
  }

  @override
  void clear() => hear = null;

  void say({int? as}) => hear?.call(jsonEncode({'did': as ?? did, 'state': state, 'time': time, 'length': 212.4, 'name': 'A song'}));

  /// The film runs for a moment.
  void go([double by = 0.25]) {
    time += by;
    say();
  }
}

/// It loses most of a second with each jump, and knows no speeds in between.
class _Slow extends FakePlayer {
  @override
  bool get isFine => false;
  @override
  void seek(double s) => super.seek(s - 0.8);
}

Future<void> _wait(int ms) => Future.delayed(Duration(milliseconds: ms));

void main() {
  const id = 'dQw4w9WgXcQ';

  test('links of YouTube lead to one film', () {
    for (final link in ['https://www.youtube.com/watch?v=$id&t=43s&list=x', 'https://youtu.be/$id?si=abc', 'http://m.youtube.com/watch?app=x&v=$id', 'https://www.youtube.com/shorts/$id', 'https://music.youtube.com/watch?v=$id', 'https://www.youtube.com/live/$id?feature=share']) {
      expect(tubeId(link), id, reason: link);
    }
    for (final link in ['https://notyoutube.com/watch?v=$id', 'https://www.youtube.com/playlist?list=PL123', 'https://www.youtube.com/watch?v=short', "https://youtu.be/a');alert(1", 'magnet:?xt=1', 'https://youtube.com.example.org/watch?v=$id']) {
      expect(tubeId(link), isNull, reason: link);
    }
  });

  test('the film waits for an advertisement, and stops after it', () async {
    final sight = FakeSight(), p = TubePlayer(sight);
    await p.open(tubeLink(id));
    expect(sight.page, contains("videoId: '$id'"));
    sight.state = 1;
    sight.say();
    expect(p.loaded, isFalse, reason: 'an advertisement stands before the film');
    sight.go();
    expect((p.loaded, p.length, p.title), (true, 212.4, 'A song'));
    expect(sight.told, ['p.pauseVideo()'], reason: 'nobody has pressed play');
    p.play();
    sight.go();
    expect((p.waits, p.playing), (false, true));
    // Another one in the middle of the film: it says that it plays, but the film stands.
    await _wait(1100);
    sight.say();
    expect(p.waits, isTrue);
    sight.told.clear();
    p.pause();
    expect(sight.told, isEmpty, reason: 'a stopped advertisement never ends');
    await _wait(1600);
    sight.go();
    expect((p.waits, sight.told.last), (false, 'p.pauseVideo()'));
    p.dispose();
  });

  test('what was said before an order is not its result', () async {
    final sight = FakeSight(), p = TubePlayer(sight);
    await p.open(tubeLink(id));
    sight.state = 1;
    sight.go();
    sight.go();
    final before = sight.did;
    p.seek(100);
    final (late, there) = (sight.did, sight.time);
    sight.time = 5;
    sight.say(as: before);
    expect(p.time, closeTo(100, 0.3));
    sight.did = late;
    sight.time = there;
    sight.say();
    expect(p.time, closeTo(100, 0.3));
    p.setRate(1.02);
    expect(sight.told.last, startsWith('p.seekTo'), reason: 'YouTube has no such speed');
    p.setRate(1.5);
    expect(sight.told.last, 'p.setPlaybackRate(1.5)');
    p.dispose();
  });

  test('a touch on the film is for everybody', () async {
    final sight = FakeSight(), own = FakePlayer(), player = AnyPlayer(own, () => TubePlayer(sight));
    final room = Room(Secret.random(), 'Mina', local: true), w = Watching(room, player);
    expect(await w.offerLink('https://youtu.be/$id?si=who'), isTrue);
    expect((w.shows, w.shares, own.source), (true, false, null), reason: 'YouTube loads only in sight');
    sight.state = 1;
    sight.go();
    sight.go();
    w.tick();
    expect((room.stand.film!.link, room.stand.film!.name, room.stand.play), (tubeLink(id), 'A song', true));
    for (var i = 0; i < 8; i++) {
      await _wait(250);
      sight.go();
    }
    sight.state = 2;
    sight.say();
    expect(room.stand.play, isFalse);
    await _wait(1600);
    // It loads a little before it plays.
    sight.state = 3;
    sight.say();
    sight.state = 1;
    sight.go();
    expect(room.stand.play, isTrue);
    // Another kind of film is for the player of the device.
    await w.offerLink('https://example.com/a.mp4');
    expect((own.source, sight.hear, w.player.mustBeSeen), ('https://example.com/a.mp4', null, false));
    await w.close();
  });

  test('a player that is slow after a jump gets in step', () async {
    final slow = _Slow(), room = Room(Secret.random(), 'Mina', local: true), w = Watching(room, slow);
    await w.offerLink('https://example.com/a.mp4');
    w.tick();
    expect(w.shares, isTrue);
    slow.seek(3);
    final before = slow.jumps;
    await _wait(6500);
    final behind = slow.time - room.stand.place(clock()) / 1000;
    expect(behind.abs(), lessThan(0.3), reason: 'it knows by now how much it loses');
    expect(slow.jumps - before, lessThanOrEqualTo(3));
    // Standing still, it is sent to a place once, though it never arrives exactly.
    w.jump(100);
    w.toggle();
    final then = slow.jumps;
    await _wait(3500);
    expect(slow.jumps - then, lessThanOrEqualTo(1));
    await w.close();
  });

  test('a film that YouTube does not give away', () async {
    final sight = FakeSight(), w = Watching(Room(Secret.random(), 'Mina', local: true), AnyPlayer(FakePlayer(), () => TubePlayer(sight)));
    await w.offerLink(tubeLink(id));
    sight.hear!(jsonEncode({'wrong': 101}));
    w.tick();
    expect((w.trouble, w.shows, w.film), ('YouTube does not let this film play here. It may be gone, private, or only for YouTube itself.', false, null));
    sight.hear?.call('rubbish');
    sight.hear?.call('[1]');
    await w.close();
    expect(clock(), isPositive);
  });
}
