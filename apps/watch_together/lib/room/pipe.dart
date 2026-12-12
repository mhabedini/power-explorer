/// What goes between two people inside the sealed packets: loose messages that may be lost, and a stream of
/// messages that all arrive, in order. The same as `src/together/pipe.rs`.
library;

import 'dart:math';
import 'dart:typed_data';

import 'keys.dart';

const _piece = 1100, _window = 32, _early = 64, _waiting = 512, longestMessage = 32 << 10;

int _u32(int n) => n & 0xFFFFFFFF;

class _Piece {
  _Piece(this.number, this.last, this.bytes);
  final int number;
  final bool last;
  final Uint8List bytes;
  int? sent;
  int tries = 0;
}

/// The other does not keep to the rules.
class Foul implements Exception {}

class Pipe {
  Pipe({int first = 0}) : _numbered = first, _sentTo = first, _next = first;
  var _out = <_Piece>[];
  int _numbered, _sentTo, _next;
  final _loose = <Uint8List>[];

  /// Voices and cameras that wait to go out, and those that came. More wait only when nobody sends them on, and then
  /// they are old. Versions from before the talk skip them.
  final _media = <Uint8List>[];
  var came = <Uint8List>[];
  final _earlyOnes = <int, (bool, Uint8List)>{};
  var _whole = BytesBuilder();
  var _owes = false;

  /// How long an answer takes, in milliseconds. 0 when it is not known.
  int trip = 0;

  bool get isEmpty => _out.isEmpty;

  /// Puts a message in the stream. False when too much waits already.
  bool send(Uint8List message) {
    final pieces = max(1, (message.length + _piece - 1) ~/ _piece);
    if (message.length > longestMessage || _out.length + pieces > _waiting) return false;
    for (var i = 0; i < pieces; i++) {
      _out.add(_Piece(_numbered, i + 1 == pieces, message.sublist(i * _piece, min(message.length, (i + 1) * _piece))));
      _numbered = _u32(_numbered + 1);
    }
    return true;
  }

  void sendLoose(Uint8List message) {
    if (message.length <= _piece && _loose.length < 16) _loose.add(message);
  }

  void sendMedia(Uint8List piece) {
    if (piece.length <= _piece && _media.length < 160) _media.add(piece);
  }

  /// Takes what a packet held, and gives the messages that are whole.
  List<Uint8List> take(Uint8List inside) {
    if (inside.length < 8) throw Foul();
    final data = ByteData.sublistView(inside);
    _confirm(data.getUint32(0), data.getUint32(4));
    final found = <Uint8List>[];
    var at = 8;
    while (at < inside.length) {
      if (at + 3 > inside.length) throw Foul();
      final kind = inside[at], length = data.getUint16(at + 1);
      at += 3;
      if (at + length > inside.length) throw Foul();
      final part = inside.sublist(at, at + length);
      at += length;
      if (kind == 1) found.add(part);
      if (kind == 2) _takePiece(part, found);
      if (kind == 3) came.add(part);
    }
    return found;
  }

  void _takePiece(Uint8List part, List<Uint8List> found) {
    if (part.length < 5) throw Foul();
    final n = ByteData.sublistView(part).getUint32(0);
    _owes = true;
    if (_u32(n - _next) < _early) _earlyOnes.putIfAbsent(n, () => (part[4] == 1, part.sublist(5)));
    while (true) {
      final ready = _earlyOnes.remove(_next);
      if (ready == null) break;
      final (last, bytes) = ready;
      _next = _u32(_next + 1);
      _whole.add(bytes);
      if (_whole.length > longestMessage) throw Foul();
      if (last) {
        found.add(_whole.toBytes());
        _whole = BytesBuilder();
      }
    }
  }

  void _confirm(int next, int later) {
    if (_out.isEmpty) return;
    final first = _out.first.number, end = _u32(next - first);
    // Nobody can confirm what was not sent.
    if (end > _u32(_sentTo - first)) return;
    _out = _out.where((p) {
      if (_u32(p.number - first) < end) return false;
      final past = _u32(p.number - next - 1);
      return !(p.sent != null && past < 32 && (later >> past) & 1 == 1);
    }).toList();
  }

  /// What is to be sent now, each to be sealed as a packet.
  List<Uint8List> give(int now) {
    final parts = [for (final l in _loose) _part(1, l), for (final m in _media) _part(3, m)];
    _loose.clear();
    _media.clear();
    final patience = (2 * trip).clamp(200, 1500), first = _out.isEmpty ? 0 : _out.first.number;
    for (final p in _out.takeWhile((p) => _u32(p.number - first) < _window)) {
      final sent = p.sent;
      if (sent != null && now < sent + min(3000, patience << max(0, min(p.tries, 4) - 1))) continue;
      if (sent == null) _sentTo = _u32(p.number + 1);
      p.sent = now;
      p.tries++;
      final body = Uint8List(5 + p.bytes.length);
      ByteData.sublistView(body).setUint32(0, p.number);
      body[4] = p.last ? 1 : 0;
      body.setAll(5, p.bytes);
      parts.add(_part(2, body));
    }
    if (parts.isEmpty && !_owes) return const [];
    _owes = false;
    var later = 0;
    for (final n in _earlyOnes.keys) {
      final past = _u32(n - _next - 1);
      if (past < 32) later |= 1 << past;
    }
    final head = (ByteData(8)
          ..setUint32(0, _next)
          ..setUint32(4, later))
        .buffer
        .asUint8List();
    final packets = [BytesBuilder()..add(head)];
    for (final part in parts) {
      if (packets.last.length + part.length > roomInside) packets.add(BytesBuilder()..add(head));
      packets.last.add(part);
    }
    return [for (final p in packets) p.toBytes()];
  }

  static Uint8List _part(int kind, Uint8List body) => Uint8List.fromList([kind, body.length >> 8, body.length & 255, ...body]);
}
