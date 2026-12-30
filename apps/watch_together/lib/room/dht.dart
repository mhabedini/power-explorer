/// Finds others through the public network of torrents (Mainline DHT, BEP 5). It only asks, and is no part of the
/// network for others. The same as `src/together/dht.rs`.
library;

import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import '../media/bencode.dart';
import 'cipher.dart';
import 'keys.dart';

/// Rooms reach only as far as the network at home, as `INTERNET` in `src/together/mod.rs` says for Windows. The two go
/// together. Torrents search in the public network all the same.
const overInternet = bool.fromEnvironment('INTERNET');

/// Where the search begins.
const startAt = [('dht.transmissionbt.com', 6881), ('router.bittorrent.com', 6881), ('router.utorrent.com', 6881), ('dht.libtorrent.org', 25401), ('router.silotis.us', 6881)];
const _atOnce = 8, _patience = 2500, _nearest = 8, _most = 160;

/// An address on the internet or in the network at home.
typedef At = ({InternetAddress ip, int port});

String keyOf(At at) => at.ip.type == InternetAddressType.IPv6 ? '[${at.ip.address}]:${at.port}' : '${at.ip.address}:${at.port}';

At? readAt(String text) {
  final cut = text.lastIndexOf(':');
  if (cut < 0) return null;
  final ip = InternetAddress.tryParse(text.substring(0, cut).replaceAll(RegExp(r'[\[\]]'), '')), port = int.tryParse(text.substring(cut + 1));
  return ip == null || port == null || port < 1 || port > 65535 ? null : (ip: ip, port: port);
}

/// An address as six or eighteen bytes.
At? unpackAt(Uint8List b) {
  if (b.length != 6 && b.length != 18) return null;
  return (ip: InternetAddress.fromRawAddress(b.sublist(0, b.length - 2)), port: b[b.length - 2] << 8 | b.last);
}

bool isPrivate(InternetAddress ip) {
  final b = ip.rawAddress;
  if (b.length == 16) return b[0] == 0xFE && b[1] & 0xC0 == 0x80 || b[0] & 0xFE == 0xFC;
  return b[0] == 10 || b[0] == 172 && b[1] & 0xF0 == 16 || b[0] == 192 && b[1] == 168 || b[0] == 169 && b[1] == 254;
}

/// One of the networks that homes have.
bool isHome(InternetAddress ip) => ip.type == InternetAddressType.IPv4 && isPrivate(ip) && ip.rawAddress[0] != 169;

/// An address on the internet, where somebody may be. The ports below belong to servers.
bool isPublic(At at) {
  final b = at.ip.rawAddress;
  if (at.port < 1024) return false;
  if (b.length == 16) return b[0] & 0xE0 == 0x20;
  final document = b[0] == 192 && b[1] == 0 && b[2] == 2 || b[0] == 198 && b[1] == 51 && b[2] == 100 || b[0] == 203 && b[1] == 0 && b[2] == 113;
  return !(isPrivate(at.ip) || document || b[0] == 0 || b[0] == 127 || b[0] >= 224 || b[0] == 100 && b[1] & 0xC0 == 64);
}

enum _State { fresh, asked, answered, silent }

class _Node {
  _Node(this.far, this.at);
  Uint8List far;
  final At at;
  var state = _State.fresh;
  var token = Uint8List(0);
}

typedef Packet = (At, Uint8List);

class Dht {
  Dht(this.place, {required this.six, this.leaves = true});
  final Uint8List place;
  final bool six;

  /// One's own address is left there too.
  final bool leaves;
  final _me = randomBytes(20);
  final _nodes = <_Node>[];
  final _asked = <String, (String, int)>{};
  int? _next = 0;
  int _begun = 0;
  final _own = <String, int>{};
  int rounds = 0, leftWith = 0;

  static final _farthest = Uint8List.fromList(List.filled(20, 255));

  void begin(Iterable<At> all) {
    for (final at in all.where(_mine)) {
      _add(_farthest, at);
    }
  }

  bool _mine(At at) => (at.ip.type == InternetAddressType.IPv6) == six;
  bool get isEmpty => _nodes.isEmpty;

  void _add(Uint8List far, At at) {
    final key = keyOf(at);
    if (_nodes.any((n) => keyOf(n.at) == key)) return;
    var i = 0;
    while (i < _nodes.length && isBefore(_nodes[i].far, far)) {
      i++;
    }
    _nodes.insert(i, _Node(far, at));
    if (_nodes.length > _most) _nodes.removeLast();
  }

  Uint8List _far(Uint8List id) => Uint8List.fromList([for (var i = 0; i < 20; i++) id[i] ^ place[i]]);

  /// One's own address on the internet, as most say.
  String? get own => _own.isEmpty ? null : _own.entries.reduce((a, b) => b.value > a.value ? b : a).key;

  /// The router uses another port for each partner, so that nobody can find this one.
  bool get isStrict {
    final all = _own.values.fold(0, (a, b) => a + b), most = _own.values.fold(0, max);
    return all >= 6 && most * 2 < all;
  }

  Packet _question(At to, int now, String name, Map<String, Object> more) {
    final t = randomBytes(4);
    _asked[hex(t)] = (keyOf(to), now);
    return (to, encode({'a': {'id': _me, 'info_hash': place, ...more}, 'q': name, 'ro': 1, 't': t, 'y': 'q'}));
  }

  /// What is to be sent now. [every] is the time from one search to the next.
  List<Packet> tick(int now, int every) {
    for (final t in [for (final q in _asked.entries) if (now >= q.value.$2 + _patience) q.key]) {
      final to = _asked.remove(t)!.$1;
      for (final n in _nodes) {
        if (n.state == _State.asked && keyOf(n.at) == to) n.state = _State.silent;
      }
    }
    final next = _next;
    if (next != null) {
      if (now < next && !(rounds > 0 && now >= _begun + every)) return const [];
      _next = null;
      _begun = now;
      _nodes.removeWhere((n) => n.state == _State.silent && !same(n.far, _farthest));
      for (final n in _nodes) {
        n.state = _State.fresh;
      }
      _asked.clear();
      _own.clear();
    }
    final out = <Packet>[];
    final busy = _nodes.where((n) => n.state == _State.asked).length;
    final alive = _nodes.where((n) => n.state != _State.silent).take(_nearest + 4).toList();
    final ask = alive.where((n) => n.state == _State.fresh).take(max(0, _atOnce - busy)).toList();
    for (final n in ask) {
      n.state = _State.asked;
      out.add(_question(n.at, now, 'get_peers', {'want': [six ? 'n6' : 'n4']}));
    }
    if (ask.isEmpty && (busy == 0 || alive.take(_nearest).every((n) => n.state == _State.answered))) {
      final near = _nodes.where((n) => n.state == _State.answered && n.token.isNotEmpty).take(_nearest).toList();
      leftWith = near.length;
      rounds++;
      _next = max(_begun, now - every) + (near.isEmpty ? min(5000, every) : every);
      if (leaves) {
        for (final n in near) {
          out.add(_question(n.at, now, 'announce_peer', {'implied_port': 1, 'port': 1, 'token': n.token}));
        }
      }
    }
    return out;
  }

  /// Takes a packet, and gives the addresses that stand under the number that is looked for.
  List<At> hear(At from, Uint8List packet) {
    final said = decode(packet);
    if (said is! Map<String, Object?>) return const [];
    final t = said['t'];
    if (t is! Uint8List || _asked[hex(t)]?.$1 != keyOf(from)) return const [];
    _asked.remove(hex(t));
    final node = _nodes.where((n) => n.state == _State.asked && keyOf(n.at) == keyOf(from)).firstOrNull;
    final answer = said['r'];
    if (answer is! Map<String, Object?>) {
      node?.state = _State.silent;
      return const [];
    }
    if (said['ip'] case final Uint8List ip) {
      final own = unpackAt(ip);
      if (own != null && _own.length < 50) _own.update(keyOf(own), (n) => n + 1, ifAbsent: () => 1);
    }
    if (node == null) return const [];
    node.state = _State.answered;
    if (answer['token'] case final Uint8List token when token.length <= 64) node.token = token;
    if (answer['id'] case final Uint8List id when id.length == 20) {
      node.far = _far(id);
      _nodes.sort((a, b) => isBefore(a.far, b.far) ? -1 : isBefore(b.far, a.far) ? 1 : 0);
    }
    final each = six ? 38 : 26;
    if (answer[six ? 'nodes6' : 'nodes'] case final Uint8List all) {
      for (var i = 0; i + each <= min(all.length, 16 * each); i += each) {
        final at = unpackAt(all.sublist(i + 20, i + each));
        if (at != null && isPublic(at)) _add(_far(all.sublist(i, i + 20)), at);
      }
    }
    final values = answer['values'];
    if (values is! List) return const [];
    return [for (final v in values.whereType<Uint8List>().take(50)) unpackAt(v)].nonNulls.where(_mine).toList();
  }
}

/// The addresses of the computers to begin with.
Future<List<At>> startNodes() async {
  final found = await Future.wait(startAt.map((s) => InternetAddress.lookup(s.$1).then((l) => [for (final ip in l) (ip: ip, port: s.$2)]).catchError((_) => <At>[])));
  return found.expand((l) => l).toList();
}
