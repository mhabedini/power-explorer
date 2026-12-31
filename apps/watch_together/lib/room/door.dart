/// Rooms that others in the same home can find without the link, when the user wants that. Whoever finds one asks to
/// come in, and somebody inside says yes or no. Only then does the key of the room go over, sealed for the one who
/// asked. The same as `src/together/door.rs` of the Windows program, see "Rooms that can be found" in
/// docs/design/watch-together.md.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'cipher.dart';
import 'dht.dart' show At, Packet, keyOf;
import 'give.dart' show isAtHome;
import 'keys.dart';
import 'net.dart' show Sender, clock, homeNetworks, knockAt, localPorts;
import 'room.dart' show mostPeople, tidy;

/// "Which rooms are there?" It is as long as the longest answer about, so that nobody can use a room to send much.
final _which = Uint8List(160)..setAll(0, 'WTQ1'.codeUnits);
final _here = 'WTR1'.codeUnits, _ask = 'WTA1'.codeUnits, _wait = 'WTW1'.codeUnits, _answer = 'WTY1'.codeUnits;

/// Who asked is gone when nothing is heard for so long. Who was not let in is not heard for a while.
const _gone = 8000, _refused = 60000;

/// So many can stand before the door at once.
const _waiting = 3;

/// No other packet begins like this.
bool isForDoor(Uint8List packet) => packet.length >= 4 && packet[0] == 0x57 && packet[1] == 0x54;

bool _begins(Uint8List packet, List<int> with_) => packet.length >= with_.length && same(Uint8List.sublistView(packet, 0, with_.length), with_);

Uint8List _join(List<List<int>> parts) => Uint8List.fromList([for (final p in parts) ...p]);

/// The two make their keys as those in a room do, but with a secret that everybody knows, as neither has another yet.
/// So a stranger in the same network could stand between them, and the number that both show is there to compare.
(Seal, int)? _agree(Uint8List private, Uint8List public, Uint8List other) {
  final seal = Hellos(Secret(Uint8List(16))).agree(private, public, other);
  return seal == null ? null : (seal, ByteData.sublistView(unhex(seal.mark)).getUint32(0) % 10000);
}

String codeText(int code) => code.toString().padLeft(4, '0');

/// Somebody who wants to come in. The number stands on their device too.
typedef Guest = ({String id, String name, int code});

class _Asked {
  _Asked(this.guest, this.public, this.seal, this.heard, this.ip);
  final Guest guest;
  final Uint8List public;
  final Seal seal;
  final String ip;
  bool? answer;
  int heard;
}

/// The door of a room, on the side of those who are in it.
class Door {
  /// The room can be found.
  bool get isOpen => _open;
  bool _open = false;
  var _tag = Uint8List(8);
  final _asked = <_Asked>[];
  final _refusals = <String, int>{};

  void setOpen(bool open) {
    if (open && !_open) _tag = randomBytes(8);
    _open = open;
    if (!open) _asked.removeWhere((a) => a.answer != true);
  }

  /// Who waits for an answer.
  List<Guest> get guests => [for (final a in _asked) if (a.answer == null) a.guest];

  void answer(String id, bool yes, int now) {
    for (final a in _asked.where((a) => a.guest.id == id)) {
      a.answer = yes;
      if (!yes) _refusals[a.ip] = now;
    }
  }

  /// Whether somebody went away meanwhile.
  bool tick(int now) {
    if (_asked.isEmpty && _refusals.isEmpty) return false;
    final before = guests.length;
    _asked.removeWhere((a) => now >= a.heard + _gone);
    _refusals.removeWhere((_, at) => now >= at + _refused);
    return guests.length != before;
  }

  /// Hears a packet for the door. [onNews] tells that somebody new is there.
  List<Uint8List> hear(At from, Uint8List packet, int now, {required String name, required int people, required Secret secret, bool local = false, void Function()? onNews}) {
    if (!isAtHome(from.ip, local: local) || packet.length > 400) return const [];
    if (_begins(packet, _which.sublist(0, 4))) {
      if (packet.length < _which.length || !_open || people >= mostPeople) return const [];
      return [_join([_here, _tag, [people], utf8.encode(name)])];
    }
    if (!_begins(packet, [..._ask, ..._tag]) || packet.length < 44) return const [];
    final public = packet.sublist(12, 44), id = hex(public);
    var a = _asked.where((a) => a.guest.id == id).firstOrNull;
    if (a == null) {
      if (!_open || guests.length >= _waiting || _asked.length >= 20 || _refusals.containsKey(from.ip.address)) return const [];
      final private = randomBytes(32), mine = publicOf(private), agreed = _agree(private, mine, public);
      if (agreed == null) return const [];
      a = _Asked((id: id, name: tidy(utf8.decode(packet.sublist(44), allowMalformed: true), 40), code: agreed.$2), mine, agreed.$1, now, from.ip.address);
      _asked.add(a);
      onNews?.call();
    }
    a.heard = now;
    return [
      _join([_wait, _tag, a.public]),
      if (a.answer case final yes?) _join([_answer, _tag, a.seal.close(Uint8List.fromList(yes ? [1, ...secret.bytes] : [0]))]),
    ];
  }
}

/// A room that was found, with the name of somebody who is in it.
typedef Near = ({Uint8List tag, String name, int people, At at, int seen});

enum Asking { knocks, waits, no, lost, yes }

/// The try to come into one of them.
class Try {
  Try(this.near, String name) : _name = utf8.encode(tidy(name, 40));
  final Near near;
  final List<int> _name;
  final Uint8List _private = randomBytes(32);
  late final Uint8List _public = publicOf(_private);
  Seal? _seal;
  Asking state = Asking.knocks;

  /// Stands on the device of who is asked, too.
  int? code;
  Secret? secret;
  final int _since = clock();
  late int _heard = _since;
  int _said = 0;

  /// Asks again and again until there is an answer. True when something has changed.
  bool _tick(int now, void Function(At, Uint8List) send) {
    if (state != Asking.knocks && state != Asking.waits) return false;
    if (now >= _heard + 10000 || now >= _since + 180000) {
      state = Asking.lost;
      return true;
    }
    if (now >= _said + 700) {
      _said = now;
      send(near.at, _join([_ask, near.tag, _public, _name]));
    }
    return false;
  }

  bool _hear(Uint8List packet, int now) {
    _heard = now;
    final rest = packet.sublist(12);
    if (_begins(packet, _wait) && rest.length == 32 && _seal == null) {
      final agreed = _agree(_private, _public, rest);
      if (agreed == null) return false;
      _seal = agreed.$1;
      code = agreed.$2;
      state = Asking.waits;
      return true;
    }
    if (_begins(packet, _answer) && state == Asking.waits) {
      final inside = _seal!.open(rest);
      if (inside == null || inside.isEmpty) return false;
      final yes = inside[0] == 1 && inside.length == 17;
      if (yes) secret = Secret(inside.sublist(1));
      state = yes ? Asking.yes : Asking.no;
      return true;
    }
    return false;
  }
}

/// Looks for rooms in the home, until it is closed.
class Finder {
  Finder(this.onNews, {this.local = false}) {
    unawaited(_open());
  }
  final void Function() onNews;
  final bool local;
  RawDatagramSocket? _socket;
  Timer? _timer;
  bool _closed = false;
  var _networks = <InternetAddress>[];
  int _knocked = 0, _looked = 0;
  final rooms = <Near>[];
  Try? asking;

  Future<void> _open() async {
    try {
      if (local) {
        for (var p = localPorts.$1; p < localPorts.$2 && _socket == null; p++) {
          _socket = await RawDatagramSocket.bind(InternetAddress.loopbackIPv4, p, reuseAddress: false).then<RawDatagramSocket?>((s) => s).catchError((_) => null);
        }
      } else {
        _socket = await RawDatagramSocket.bind(InternetAddress.anyIPv4, 0);
        _socket!.multicastHops = 1;
      }
    } on SocketException {
      return;
    }
    if (_closed) return _socket?.close();
    _socket?.listen(_receive, onError: (_) {});
    _timer = Timer.periodic(const Duration(milliseconds: 100), (_) => unawaited(_tick()));
  }

  void ask(Near near, String name) {
    asking = Try(near, name);
    onNews();
  }

  void cancel() {
    asking = null;
    onNews();
  }

  final _sender = Sender();
  void _send(At to, Uint8List packet) => _sender.send(_socket, to, packet);

  Future<void> _tick() async {
    _sender.again();
    final now = clock(), before = rooms.length;
    rooms.removeWhere((r) => now >= r.seen + 6000);
    if (asking?._tick(now, _send) == true || rooms.length != before) onNews();
    if (now < _knocked + 1500) return;
    _knocked = now;
    if (local) {
      for (var p = localPorts.$1; p < localPorts.$2; p++) {
        _send((ip: InternetAddress.loopbackIPv4, port: p), _which);
      }
      return;
    }
    if (now >= _looked + 10000) {
      _looked = now;
      _networks = [for (final (a, _) in await homeNetworks()) a];
    }
    final socket = _socket;
    if (!_closed && socket != null) knockAt(socket, _networks, _which, _send);
  }

  void _receive(RawSocketEvent e) {
    if (e != RawSocketEvent.read) return;
    for (var n = 0; n < 100; n++) {
      final d = _socket?.receive();
      if (d == null) return;
      if (d.data.length < 12 || d.data.length > 400 || !isForDoor(d.data) || !isAtHome(d.address, local: local)) continue;
      final from = (ip: d.address, port: d.port), tag = d.data.sublist(0, 12).sublist(4);
      if (_begins(d.data, _here)) {
        if (d.data.length < 13) continue;
        final near = (tag: tag, name: tidy(utf8.decode(d.data.sublist(13), allowMalformed: true), 40), people: d.data[12].clamp(1, mostPeople), at: from, seen: clock());
        final i = rooms.indexWhere((r) => same(r.tag, tag));
        if (i < 0) {
          if (rooms.length >= 20) continue;
          rooms.add(near);
          onNews();
        } else if (keyOf(rooms[i].at) == keyOf(from)) {
          // It is not taken over by another device, but the same one may be there in two networks.
          final old = rooms[i];
          rooms[i] = near;
          if ((old.name, old.people) != (near.name, near.people)) onNews();
        }
      } else if (asking case final a? when same(a.near.tag, tag) && keyOf(a.near.at) == keyOf(from)) {
        if (a._hear(d.data, clock())) onNews();
      }
    }
  }

  void close() {
    _closed = true;
    _timer?.cancel();
    _socket?.close();
  }
}

/// What a room says to a packet for its door.
List<Packet> answersTo(Door door, At from, Uint8List packet, int now, {required String name, required int people, required Secret secret, required bool local, void Function()? onNews}) =>
    [for (final a in door.hear(from, packet, now, name: name, people: people, secret: secret, local: local, onNews: onNews)) (from, a)];
