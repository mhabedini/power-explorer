import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart' hide Finder;
import 'package:watch_together/room/cipher.dart';
import 'package:watch_together/room/dht.dart';
import 'package:watch_together/room/keys.dart';
import 'package:watch_together/room/door.dart';
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/pipe.dart';
import 'package:watch_together/room/room.dart';

void main() {
  test('X25519 gives the numbers of RFC 7748', () {
    final k = unhex('a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4');
    final u = unhex('e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c');
    expect(hex(x25519(k, u)!), 'c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552');
    final b = unhex('5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb');
    expect(hex(publicOf(b)), 'de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f');
    final alice = unhex('8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a');
    expect(hex(x25519(b, alice)!), '4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742');
    final nine = Uint8List.fromList([9, ...Uint8List(31)]);
    expect(hex(x25519(nine, nine)!), '422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079');
    expect(x25519(b, Uint8List(32)), isNull);
  });

  test('ChaCha20-Poly1305 gives the numbers of RFC 8439', () {
    final key = unhex('808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f'), nonce = unhex('070000004041424344454647');
    final extra = unhex('50515253c0c1c2c3c4c5c6c7');
    final text = utf8.encode("Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.");
    final sealed = seal(key, nonce, extra, text);
    expect(hex(sealed.sublist(0, 16)), 'd31a8d34648e60db7b86afbc53ef7ec2');
    expect(hex(sealed.sublist(sealed.length - 16)), '1ae10b594f09e26a7e902ecbd0600691');
    expect(unseal(key, nonce, extra, sealed), text);
    sealed[3] ^= 1;
    expect(unseal(key, nonce, extra, sealed), isNull);
  });

  test('HKDF gives the numbers of RFC 5869', () {
    final out = hkdf(unhex('000102030405060708090a0b0c'), List.filled(22, 11), unhex('f0f1f2f3f4f5f6f7f8f9'), 42);
    expect(hex(out), '3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865');
  });

  test('writes the same as the Windows program', () {
    final v = jsonDecode(File('test/vectors.json').readAsStringSync()) as Map<String, dynamic>;
    final secret = Secret(unhex(v['secret'] as String));
    final hellos = Hellos(secret);
    Uint8List all(int b, int n) => Uint8List.fromList(List.filled(n, b));
    final hello = (member: all(0x11, 8), key: all(0x22, 32), echo: all(0x33, 32));
    final s = hellos.sealFor(all(0x44, 32), all(0x55, 32), all(0x66, 32));
    expect({
      'secret': hex(secret.bytes),
      'link': secret.link,
      'place': hex(secret.place),
      'hello': hex(hellos.write(hello, nonce: all(0x77, 12))),
      'data': hex(s.close(utf8.encode('hello there'))),
      'back_tag': hex(s.backTag),
    }, v);
    final back = hellos.sealFor(all(0x44, 32), all(0x66, 32), all(0x55, 32));
    expect(utf8.decode(back.open(unhex(v['data'] as String))!), 'hello there');
    expect(back.open(unhex(v['data'] as String)), isNull, reason: 'each only once');
    expect(hellos.read(unhex(v['hello'] as String))!.echo, all(0x33, 32));
  });

  test('reads room links', () {
    final secret = Secret.random();
    expect(Secret.read('Come!\n${secret.link}\nbye')!.bytes, secret.bytes);
    expect(Secret.read('https://example.com'), isNull);
    for (final bad in ['watchtogether://join/1/MDEy', 'watchtogether://join/2/MDEyMzQ1Njc4OWFiY2RlZg', 'watchtogether:', 'watchtogether://join/1/MDEyMzQ1Njc4OWFiY2RlZh']) {
      expect(() => Secret.read(bad), throwsA(isA<BadLink>()), reason: bad);
    }
  });

  test('the link tells where it is at home', () {
    final secret = Secret(Uint8List.fromList('0123456789abcdef'.codeUnits));
    final link = secret.linkAt([readAt('192.168.12.54:50123')!, readAt('10.1.0.2:50123')!]);
    expect(link, 'watchtogether://join/1/MDEyMzQ1Njc4OWFiY2RlZg?at=192.168.12.54:50123,10.1.0.2:50123');
    expect(Secret.read('Come!\n$link\nbye')!.bytes, secret.bytes);
    expect(Secret.near('Come!\n$link\nbye').map(keyOf), ['192.168.12.54:50123', '10.1.0.2:50123']);
    expect(Secret.near('${secret.link}?at=8.8.8.8:5000,x,10.0.0.1:80,127.0.0.1:5000'), isEmpty);
  });

  test('everything arrives in order over a bad line', () {
    final dice = Random(7);
    final a = Pipe(first: 0xFFFFFFF0), b = Pipe(first: 0xFFFFFFF0);
    final messages = [for (var i = 0; i < 60; i++) Uint8List.fromList(List.filled(i * 97 % 5000, i))];
    final came = <Uint8List>[];
    for (final m in messages) {
      expect(a.send(m), isTrue);
    }
    final flying = <(bool, Uint8List)>[];
    for (var now = 0; now < 200000 && !(a.isEmpty && came.length == messages.length); now += 20) {
      flying.addAll([for (final p in a.give(now)) (true, p)]);
      flying.addAll([for (final p in b.give(now)) (false, p)]);
      for (var n = flying.length ~/ 2 + 1; n > 0 && flying.isNotEmpty; n--) {
        final (toB, packet) = flying.removeAt(dice.nextInt(flying.length));
        expect(packet.length, lessThanOrEqualTo(roomInside));
        switch (dice.nextInt(6)) {
          case 0 || 1:
            continue;
          case 2:
            flying.add((toB, packet));
        }
        toB ? came.addAll(b.take(packet)) : a.take(packet);
      }
    }
    expect(came, messages);
  });

  test('a room is found and somebody opens the door', () async {
    Future<void> until(String what, bool Function() ok) async {
      for (var i = 0; i < 500 && !ok(); i++) {
        await Future<void>.delayed(const Duration(milliseconds: 20));
      }
      expect(ok(), isTrue, reason: what);
    }

    final ann = Room(Secret.random(), 'Ann', local: true), net = RoomNet(ann), finder = Finder(() {}, local: true);
    await net.open();
    // Other tests may have rooms here too, but none of Ann's.
    Near? anns() => finder.rooms.where((r) => r.name == 'Ann').firstOrNull;
    await Future<void>.delayed(const Duration(milliseconds: 2000));
    expect(anns(), isNull, reason: 'only a room that is shown can be found');
    ann.door.setOpen(true);
    await until('it is found', () => anns() != null);
    finder.ask(anns()!, 'Bob');
    await until('Ann hears it', () => ann.door.guests.isNotEmpty);
    final guest = ann.door.guests.single;
    await until('Bob sees the number', () => finder.asking!.state == Asking.waits);
    expect((guest.name, guest.code), ('Bob', finder.asking!.code));
    ann.door.answer(guest.id, true, clock());
    await until('Bob has the key', () => finder.asking!.state == Asking.yes);
    expect(finder.asking!.secret!.link, ann.secret.link);
    finder.ask(anns()!, 'Eve');
    await until('Eve asks', () => ann.door.guests.isNotEmpty);
    ann.door.answer(ann.door.guests.single.id, false, clock());
    await until('Eve is told', () => finder.asking!.state == Asking.no);
    finder.ask(anns()!, 'Eve');
    await Future<void>.delayed(const Duration(milliseconds: 1500));
    expect((ann.door.guests.length, finder.asking!.state), (0, Asking.knocks));
    ann.door.setOpen(false);
    await until('it is hidden again', () => anns() == null);
    finder.close();
    net.close();
  }, timeout: const Timeout(Duration(seconds: 60)));
}
