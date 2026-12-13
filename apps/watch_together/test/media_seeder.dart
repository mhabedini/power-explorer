import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:watch_together/media/bencode.dart';

/// Someone who has all of a torrent, but sometimes lies.
Future<ServerSocket> seeder(Uint8List info, Uint8List all, int piece, {bool lies = false}) async {
  final hash = sha1.convert(info).bytes, server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((s) {
    s.setOption(SocketOption.tcpNoDelay, true);
    var held = <int>[], shaken = false, theirs = 0;
    void send(int kind, List<int> b) => s.add([...(ByteData(4)..setUint32(0, b.length + 1)).buffer.asUint8List(), kind, ...b]);
    s.listen((d) {
      held.addAll(d);
      if (!shaken) {
        if (held.length < 68) return;
        shaken = true;
        s.add([19, ...'BitTorrent protocol'.codeUnits, 0, 0, 0, 0, 0, 0x10, 0, 0, ...hash, ...List.filled(20, 7)]);
        held = held.sublist(68);
        send(20, [0, ...encode({'m': {'ut_metadata': 3}, 'metadata_size': info.length})]);
        final n = (all.length + piece - 1) ~/ piece, bits = Uint8List((n + 7) ~/ 8);
        for (var i = 0; i < n; i++) {
          bits[i >> 3] |= 128 >> (i % 8);
        }
        send(5, bits);
        send(1, []);
      }
      while (held.length >= 4) {
        final b = Uint8List.fromList(held), n = ByteData.sublistView(b).getUint32(0);
        if (b.length < 4 + n) return;
        held = held.sublist(4 + n);
        if (n == 0) continue;
        final m = ByteData.sublistView(b, 5, 4 + n);
        if (b[4] == 6) {
          final i = m.getUint32(0), at = m.getUint32(4), length = m.getUint32(8);
          final bytes = Uint8List.fromList(all.sublist(i * piece + at, i * piece + at + length));
          if (lies) bytes[0] ^= 1;
          send(7, [...b.sublist(5, 13), ...bytes]);
        } else if (b[4] == 20 && b[5] == 0) {
          theirs = ((decode(b.sublist(6, 4 + n))! as Map)['m'] as Map)['ut_metadata'] as int;
        } else if (b[4] == 20) {
          final i = (decode(b.sublist(6, 4 + n))! as Map)['piece'] as int;
          send(20, [theirs, ...encode({'msg_type': 1, 'piece': i, 'total_size': info.length}), ...info.sublist(i * 16384, min(info.length, (i + 1) * 16384))]);
        }
      }
    }, onError: (_) {}, onDone: s.destroy);
    s.done.catchError((_) {});
  });
  return server;
}
