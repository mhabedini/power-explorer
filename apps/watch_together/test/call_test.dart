import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:watch_together/room/call.dart';
import 'package:watch_together/room/keys.dart';
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';
import 'package:watch_together/room/wire.dart';

/// The part of the system, which only writes down what it is told.
class FakeMachine extends Machine {
  final told = <(String, Map<String, Object>)>[];
  final taken = <(int, int, int, int)>[];
  bool allows = true;
  @override
  Future<bool> turn(String what, bool on, {bool madeUp = false}) async => allows;
  @override
  void take(int what, int turn, int who, Uint8List bytes) => taken.add((what, turn, who, bytes.length));
  @override
  void tell(String what, Map<String, Object> more) => told.add((what, more));
}

Bit _bit(int what, int n, int size) => Bit(what: what, codec: what == sound ? aac : h264, turn: what == sound ? 0 : 3, number: n, time: n * 66, bytes: Uint8List.fromList(List.generate(size, (i) => (i * 7 + n) & 255)));

List<String> _said(Iterable<Out> all) => [
      for (final o in all)
        switch (o) {
          Whole(:final bit) => '${bit.number}',
          Lost(:final count) => 'lost $count',
          Ask() => 'ask',
        },
    ];

void main() {
  test('pieces are written as the Windows program writes them', () {
    final p = split(Bit(what: keyPicture, codec: h264, turn: 1, number: 0x01020304, time: 0x0A0B0C0D, bytes: Uint8List(1001)));
    expect((p.length, p[0].length, p[1].length), (2, 1012, 13));
    expect(p[1], [3, 0x12, 1, 2, 3, 4, 1, 2, 10, 11, 12, 13, 0]);
    expect(split(_bit(picture, 1, 200001)), isEmpty, reason: 'larger than anybody takes');
  });

  test('a mixed order is put right, and what is lost is not waited for', () {
    final order = Random(4), j = Joiner(), pieces = [for (var n = 0; n < 4; n++) ...split(_bit(n == 0 ? keyPicture : picture, n, 3500))]..sort((a, b) => a[5] - b[5]);
    // The first piece says where the counting begins. After it nothing is in order.
    pieces.setRange(1, pieces.length, pieces.sublist(1)..shuffle(order));
    final out = [for (final p in pieces) ...j.take(p)];
    expect(_said(out), ['0', '1', '2', '3']);
    final first = (out.first as Whole).bit;
    expect(first.bytes, _bit(keyPicture, 0, 3500).bytes);
    expect(first.turn, 3);

    final s = Joiner();
    expect(_said([for (final n in [0, 1, 3, 4, 5, 6]) ...s.take(split(_bit(sound, n, 120)).single)]), ['0', '1', 'lost 1', '3', '4', '5', '6']);
  });

  test('after a lost picture only a key helps', () {
    final j = Joiner();
    List<String> give(int what, int n) => _said([for (final p in split(_bit(what, n, 1500))) ...j.take(p)]);
    expect(give(picture, 0), ['ask'], reason: 'it came in the middle');
    expect(give(keyPicture, 1), ['1']);
    expect([...give(picture, 3), ...give(picture, 4)], isEmpty);
    expect(give(picture, 5), ['ask']);
    expect(give(picture, 6), ['ask']);
    expect(give(keyPicture, 7), ['7']);
    expect(give(picture, 8), ['8']);
    expect(give(keyPicture, 20), ['20'], reason: 'a key is gone to at once');
    expect(j.take(Uint8List(5)), isEmpty);
  });

  test('two phones hear and see each other, and only when they want to', () async {
    final secret = Secret.random(), a = Room(secret, 'Ann', local: true), b = Room(secret, 'Bob', local: true), am = FakeMachine(), bm = FakeMachine();
    final ac = Call(a, am), bc = Call(b, bm), na = RoomNet(a), nb = RoomNet(b);
    await na.open();
    await nb.open();
    Future<void> until(String what, bool Function() ok) async {
      for (var i = 0; i < 400; i++) {
        ac.tick();
        bc.tick();
        if (ok()) return;
        await Future<void>.delayed(const Duration(milliseconds: 20));
      }
      fail(what);
    }

    await until('meet', () => a.people.length == 2 && b.people.length == 2 && a.watchers.length == 1);
    am.onPacked!(sound, 0, Uint8List(100));
    await ac.setMic(true);
    await ac.setCam(true);
    await until('the others know', () => bc.faces.length == 1);
    expect(am.told.last.$1, 'send');
    expect(am.told.last.$2, {'bits': 420000, 'key': true}, reason: 'who comes new needs a key');
    am.onPacked!(sound, 0, Uint8List(120));
    am.onPacked!(keyPicture, 1, Uint8List(5000));
    await until('it comes', () => bm.taken.length == 2);
    expect(bm.taken, [(sound, 0, 1, 120), (keyPicture, 1, 1, 5000)]);
    bm.onNews!('loud', {'who': 1, 'loud': 0.3});
    expect(bc.seen(a.me).speaks, isTrue);
    bm.onNews!('ask', {'who': 1});
    final asked = am.told.length;
    await until('a key is asked for', () => am.told.length > asked);
    expect(am.told.last.$2['key'], isTrue);
    bc.setSees(false);
    await until('nobody looks', () => a.watchers.isEmpty);
    ac.tick();
    expect(am.told.last.$2['bits'], 0);
    am.allows = false;
    await ac.setCam(true);
    expect(ac.cam, isFalse);
    expect(ac.trouble, startsWith('The camera is not allowed'));
    ac.close();
    expect(a.here.call, isNull);
    bc.close();
    na.close();
    nb.close();
  });
}
