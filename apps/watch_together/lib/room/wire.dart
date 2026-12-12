/// Voices and pictures of cameras as they go over the network: cut into pieces that fit into a packet, and put together
/// again. What is lost is not sent anew, as it would come too late. The same as `src/together/call/wire.rs`.
library;

import 'dart:math';
import 'dart:typed_data';

const sound = 1, picture = 2;

/// A picture that needs no other.
const keyPicture = 3;

/// "Send me one of those": pictures were lost.
const askForKey = 9;

/// AAC with one channel at 48 000 Hz, 1024 samples each, and H.264.
const aac = 1, h264 = 2;

const _head = 12, _piece = 1000, _pieces = 200;

/// A stretch of sound or a picture, packed.
class Bit {
  const Bit({required this.what, required this.codec, this.turn = 0, required this.number, required this.time, required this.bytes});
  final int what, codec, number, time;

  /// How often the picture is to be turned by 90 degrees, clockwise.
  final int turn;
  final Uint8List bytes;
}

List<Uint8List> split(Bit bit) {
  final pieces = max(1, (bit.bytes.length + _piece - 1) ~/ _piece);
  if (pieces > _pieces) return const [];
  return [
    for (var i = 0; i < pieces; i++)
      () {
        final from = i * _piece, to = min(bit.bytes.length, from + _piece), out = Uint8List(_head + to - from);
        ByteData.sublistView(out)
          ..setUint8(0, bit.what)
          ..setUint8(1, bit.codec | bit.turn << 4)
          ..setUint32(2, bit.number)
          ..setUint8(6, i)
          ..setUint8(7, pieces)
          ..setUint32(8, bit.time);
        out.setRange(_head, out.length, bit.bytes, from);
        return out;
      }(),
  ];
}

class _Parts {
  _Parts(this.what, this.codec, this.turn, this.number, this.time, int pieces) : pieces = List.filled(pieces, null);
  final int what, codec, turn, number, time;
  final List<Uint8List?> pieces;
  int have = 0;
  bool get isWhole => have == pieces.length;
  Bit join() {
    final all = BytesBuilder(copy: false);
    for (final p in pieces) {
      all.add(p!);
    }
    return Bit(what: what, codec: codec, turn: turn, number: number, time: time, bytes: all.toBytes());
  }
}

/// What a joiner gives: something whole, so many stretches of sound that never came, or that a key is needed.
sealed class Out {
  const Out();
}

class Whole extends Out {
  const Whole(this.bit);
  final Bit bit;
}

class Lost extends Out {
  const Lost(this.count);
  final int count;
}

class Ask extends Out {
  const Ask();
}

/// Puts the sounds, or the pictures, of one person together and in order.
class Joiner {
  final _parts = <int, _Parts>{};
  int? _next;

  /// A key came and nothing was lost since, so that the next picture can be unpacked.
  bool _open = false;

  List<Out> take(Uint8List piece) {
    final out = <Out>[];
    if (piece.length < _head) return out;
    final data = ByteData.sublistView(piece), what = piece[0], n = data.getUint32(2), i = piece[6], pieces = piece[7];
    if (i >= pieces || pieces > _pieces || piece.length > _head + _piece + 200 || !const {sound, picture, keyPicture}.contains(what)) return out;
    final first = _next ??= n;
    // Too late, or from someone who began to count anew.
    if (n < first || n > first + 100000) return out;
    final parts = _parts.putIfAbsent(n, () => _Parts(what, piece[1] & 15, piece[1] >> 4 & 3, n, data.getUint32(8), pieces));
    if (i < parts.pieces.length && parts.pieces[i] == null) {
      parts.pieces[i] = piece.sublist(_head);
      parts.have++;
    }
    while (true) {
      final next = _next!;
      if (_parts[next]?.isWhole ?? false) {
        final bit = _parts.remove(next)!.join();
        _next = next + 1;
        _open |= bit.what == keyPicture;
        out.add(what == sound || _open ? Whole(bit) : const Ask());
        continue;
      }
      // A few may still come, in another order.
      final whole = [for (final p in _parts.values) if (p.isWhole) p.number]..sort();
      final key = whole.where((n) => _parts[n]!.what == keyPicture).firstOrNull;
      final int to;
      if (what == sound) {
        if (whole.length < 3) break;
        to = whole.first;
        out.add(Lost(to - next));
      } else if (key != null) {
        to = key;
      } else {
        if (whole.length < 3) break;
        _open = false;
        out.add(const Ask());
        to = _parts.keys.reduce(max) + 1;
      }
      _parts.removeWhere((n, _) => n < to);
      _next = to;
    }
    // Halves of pictures must not pile up.
    while (_parts.length > 32) {
      _parts.remove(_parts.keys.reduce(min));
    }
    return out;
  }
}
