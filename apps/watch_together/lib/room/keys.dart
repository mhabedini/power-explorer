/// The room link, and what is made from the secret in it: see "Protocol" in docs/design/watch-together.md, which the
/// Windows program keeps to as well.
library;

import 'dart:convert';
import 'dart:typed_data';

import 'cipher.dart';
import 'dht.dart' show At, isHome, keyOf, readAt;

final _salt = utf8.encode('watch-together 1');
const helloKind = 1, dataKind = 2;
const longest = 1200;
const _head = 13;

/// How many bytes a data packet has room for.
const roomInside = longest - _head - 16;

String hex(List<int> bytes) => bytes.map((b) => b.toRadixString(16).padLeft(2, '0')).join();

Uint8List unhex(String text) => Uint8List.fromList([for (var i = 0; i + 1 < text.length; i += 2) int.parse(text.substring(i, i + 2), radix: 16)]);

bool same(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

/// Where the one is before the other in the order of bytes.
bool isBefore(List<int> a, List<int> b) {
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return a[i] < b[i];
  }
  return false;
}

/// A link that is not whole, or of a newer version.
class BadLink implements Exception {
  const BadLink(this.text);
  final String text;
}

/// What a room is known by. Whoever has it is in.
class Secret {
  Secret(this.bytes);
  Secret.random() : bytes = randomBytes(16);
  final Uint8List bytes;

  String get link => 'watchtogether://join/1/${base64Url.encode(bytes).replaceAll('=', '')}';

  /// Finds the link of a room in a text, as other words often come with it. `null` when there is none.
  static Secret? read(String text) {
    final found = RegExp(r'watchtogether:/*([A-Za-z0-9_/-]*)', caseSensitive: false).firstMatch(text);
    if (found == null) return null;
    const broken = BadLink('This room link is not complete. Copy all of it.');
    final parts = found[1]!.replaceFirst(RegExp(r'/+$'), '').split('/');
    if (parts.length < 3 || parts[0] != 'join') throw broken;
    if (parts[1] != '1') throw const BadLink('This room was made by a newer version. Update the app to join it.');
    if (parts.length != 3 || parts[2].length != 22) throw broken;
    try {
      return Secret(base64Url.decode('${parts[2]}=='));
    } on FormatException {
      throw broken;
    }
  }

  /// The addresses in the home network that stand behind the key, for someone in the same home. Only such ones: a link
  /// must not send anybody elsewhere.
  static List<At> near(String text) {
    final list = RegExp(r'watchtogether:\S*?\?at=([0-9.:,]{1,200})', caseSensitive: false).firstMatch(text)?[1] ?? '';
    return list.split(',').map(readAt).nonNulls.where((a) => a.port >= 1024 && isHome(a.ip)).take(6).toList();
  }

  /// The link with the addresses of this device.
  String linkAt(List<At> own) => own.isEmpty ? link : '$link?at=${own.take(6).map(keyOf).join(',')}';

  Uint8List derive(String info, int length) => hkdf(_salt, bytes, utf8.encode(info), length);

  /// The number under which the people of the room look for each other.
  Uint8List get place => derive('place', 20);
}

typedef Hello = ({Uint8List member, Uint8List key, Uint8List echo});

/// Reads and writes hellos.
class Hellos {
  Hellos(Secret secret) : _hello = secret.derive('hello', 32), _mix = secret.derive('mix', 32);
  final Uint8List _hello, _mix;

  Uint8List write(Hello hello, {Uint8List? nonce}) {
    nonce ??= randomBytes(12);
    final inside = Uint8List.fromList([1, ...hello.member, ...hello.key, ...hello.echo, ...Uint8List(8)]);
    return Uint8List.fromList([helloKind, ...nonce, ...seal(_hello, nonce, [helloKind], inside)]);
  }

  /// `null` when it is not from someone with the link. [otherVersion] is called for one of another version.
  Hello? read(Uint8List packet, {void Function()? otherVersion}) {
    if (packet.length < 30 || packet.length > 300 || packet[0] != helloKind) return null;
    final inside = unseal(_hello, packet.sublist(1, 13), [helloKind], packet.sublist(13));
    if (inside == null) return null;
    if (inside[0] != 1 || inside.length != 81) {
      otherVersion?.call();
      return null;
    }
    return (member: inside.sublist(1, 9), key: inside.sublist(9, 41), echo: inside.sublist(41, 73));
  }

  /// The keys between two people. `null` when the other key gives nothing.
  Seal? agree(Uint8List private, Uint8List public, Uint8List other) {
    final shared = x25519(private, other);
    return shared == null ? null : sealFor(shared, public, other);
  }

  Seal sealFor(Uint8List shared, Uint8List own, Uint8List other) {
    final first = isBefore(own, other);
    final (low, high) = first ? (own, other) : (other, own);
    final all = hkdf(_mix, shared, [...utf8.encode('keys'), ...low, ...high], 72);
    final up = (all.sublist(0, 32), all.sublist(64, 68)), down = (all.sublist(32, 64), all.sublist(68, 72));
    final (out, back) = first ? (up, down) : (down, up);
    return Seal(out.$1, out.$2, back.$1, back.$2);
  }
}

/// Seals what goes to one person, and opens what comes from there.
class Seal {
  Seal(this._out, this._outTag, this._back, this.backTag);
  final Uint8List _out, _outTag, _back, backTag;
  int _sent = 0, _newest = 0;

  /// Those of the last 64 that have come.
  final _seen = <int>{};

  /// The smaller of the two tags, which both sides know this connection by.
  String get mark => hex(isBefore(_outTag, backTag) ? _outTag : backTag);

  static Uint8List _counted(int n) => (ByteData(12)..setUint64(4, n)).buffer.asUint8List();

  Uint8List close(Uint8List inside) {
    _sent++;
    final head = Uint8List.fromList([dataKind, ..._outTag, ..._counted(_sent).sublist(4)]);
    final sealed = seal(_out, _counted(_sent), head, inside);
    return Uint8List(_head + sealed.length)
      ..setRange(0, _head, head)
      ..setRange(_head, _head + sealed.length, sealed);
  }

  /// `null` for anything that is not from the other, or came before.
  Uint8List? open(Uint8List packet) {
    if (packet.length < _head + 16 || packet[0] != dataKind || !same(packet.sublist(1, 5), backTag)) return null;
    final head = packet.sublist(0, _head);
    final n = ByteData.sublistView(head).getUint64(5);
    if (n <= 0 || n <= _newest - 64 || _seen.contains(n)) return null;
    final inside = unseal(_back, _counted(n), head, Uint8List.sublistView(packet, _head));
    if (inside == null) return null;
    _seen.add(n);
    if (n > _newest) {
      _newest = n;
      _seen.removeWhere((s) => s <= n - 64);
    }
    return inside;
  }
}
