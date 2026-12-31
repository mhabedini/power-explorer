/// A film goes from one device of a room to another in the same home network, so that only one of them needs a copy or
/// the internet. The same as `src/together/give.rs` of the Windows program, see "Films inside the home" in
/// docs/design/watch-together.md. All of it runs in isolates of its own, so that the pictures and the room are never held up.
library;

import 'dart:async';
import 'dart:io';
import 'dart:isolate';
import 'dart:math';
import 'dart:typed_data';

import 'cipher.dart';
import 'dht.dart' show At, isHome, keyOf, readAt;
import 'keys.dart';

/// How much of the film goes in one frame.
const _piece = 64 << 10;
const _longestFrame = _piece + 64;

/// A sign of life while nothing of the film comes, and how long without one until the connection is taken for dead.
const _alive = Duration(seconds: 4), _silence = Duration(seconds: 12);

/// How long the film is asked for anew before the player hears that it is gone.
const _patience = Duration(seconds: 45);
const _many = 16;

/// Only devices of the same home, and in tests this one.
bool isAtHome(InternetAddress ip, {bool local = false}) => isHome(ip) || local && ip.isLoopback;

/// A piece of the film from a place on. `null` when it cannot be read.
typedef ReadFilm = Future<Uint8List?> Function(int from, int length);

/// Takes the frames out of what a socket brings. The socket rests while nobody asks.
class _Frames {
  _Frames(Stream<Uint8List> from) : _from = StreamIterator(from);
  final StreamIterator<Uint8List> _from;
  Uint8List _held = Uint8List(0);
  int _at = 0;

  Future<Uint8List> _take(int n, Duration patience) async {
    final out = Uint8List(n);
    for (var i = 0; i < n;) {
      if (_at == _held.length) {
        if (!await _from.moveNext().timeout(patience)) throw const SocketException.closed();
        _held = _from.current;
        _at = 0;
      }
      final some = min(n - i, _held.length - _at);
      out.setRange(i, i + some, _held, _at);
      i += some;
      _at += some;
    }
    return out;
  }

  Future<Uint8List> next([Duration patience = _silence]) async {
    final n = ByteData.sublistView(await _take(4, patience)).getUint32(0);
    if (n > _longestFrame) throw const FormatException();
    return _take(n, patience);
  }
}

Uint8List _framed(Uint8List bytes) => Uint8List(4 + bytes.length)
  ..buffer.asByteData().setUint32(0, bytes.length)
  ..setRange(4, 4 + bytes.length, bytes);

// --- Who has the film ---

/// Gives one film to those in the room.
class Giver {
  Giver._(this._isolate, this._tell, this.port, this._news);
  final Isolate _isolate;
  final SendPort _tell;
  final int port;
  final ReceivePort _news;
  ReadFilm? _read;

  /// The id of the film that is given.
  String? film;

  static Future<Giver> start(Secret secret, {bool local = false}) async {
    final news = ReceivePort(), begun = Completer<(SendPort, int)>();
    late final Giver giver;
    news.listen((m) async {
      switch (m) {
        case (final SendPort tell, final int port):
          begun.complete((tell, port));
        case (final int n, final int from, final int length):
          final bytes = await giver._read?.call(from, length).catchError((_) => null);
          giver._tell.send((n, bytes));
        case null:
          if (!begun.isCompleted) begun.completeError(const SocketException('no port'));
      }
    });
    final isolate = await Isolate.spawn(_giving, (news.sendPort, secret.bytes, local), onExit: news.sendPort);
    try {
      final (tell, port) = await begun.future;
      return giver = Giver._(isolate, tell, port, news);
    } on Object {
      news.close();
      rethrow;
    }
  }

  /// A film of [size] bytes that [read] reads, or one that this device has under an [address] of its own.
  void give(String id, {String? address, ReadFilm? read, int size = 0}) {
    film = id;
    _read = read;
    _tell.send((id, address, size));
  }

  void rest() {
    if (film == null) return;
    film = _read = null;
    _tell.send((null, null, 0));
  }

  void close() {
    film = _read = null;
    _isolate.kill(priority: Isolate.immediate);
    _news.close();
  }
}

Future<void> _giving((SendPort, Uint8List, bool) of) async {
  final (main, secret, local) = of;
  final hellos = Hellos(Secret(secret)), news = ReceivePort();
  final server = await ServerSocket.bind(local ? InternetAddress.loopbackIPv4 : InternetAddress.anyIPv4, 0);
  (String?, String?, int) film = (null, null, 0);
  final asked = <int, Completer<Uint8List?>>{};
  var n = 0, busy = 0;
  news.listen((m) {
    switch (m) {
      case (final int n, final Uint8List? bytes):
        asked.remove(n)?.complete(bytes);
      case (final String? id, final String? address, final int size):
        film = (id, address, size);
    }
  });

  Future<Uint8List?> read(int from, int length) {
    final of = asked[++n] = Completer();
    main.send((n, from, length));
    return of.future;
  }

  Future<void> give(Socket socket) async {
    socket.setOption(SocketOption.tcpNoDelay, true);
    final frames = _Frames(socket);
    Future<void> say(Uint8List frame) {
      socket.add(_framed(frame));
      return socket.flush().timeout(const Duration(seconds: 30));
    }

    // Only who has the link of the room can write a hello, and only who wrote it can read what follows.
    final hello = hellos.read(await frames.next());
    if (hello == null || hello.key.every((b) => b == 0)) return;
    final private = randomBytes(32), public = publicOf(private);
    await say(hellos.write((member: randomBytes(8), key: public, echo: hello.key)));
    final seal = hellos.agree(private, public, hello.key), ask = seal?.open(await frames.next());
    if (seal == null || ask == null || ask.length != 20) return;
    final id = hex(ask.sublist(0, 4)), places = ByteData.sublistView(ask);
    final (now, address, known) = film;
    var at = places.getUint64(4), to = places.getUint64(12);
    if (now != id) return say(seal.close(Uint8List.fromList([1])));
    HttpClient? client;
    StreamIterator<List<int>>? body;
    try {
      var size = known;
      if (address != null) {
        client = HttpClient();
        final q = await client.getUrl(Uri.parse(address));
        if (at < to || to < 0) q.headers.set('range', 'bytes=$at-');
        if (at == 0 && to == 0) q.headers.set('range', 'bytes=0-0');
        final r = await q.close();
        size = int.tryParse(r.headers.value('content-range')?.split('/').last ?? '') ?? r.contentLength;
        body = StreamIterator(r);
      }
      if (size <= 0) return await say(seal.close(Uint8List.fromList([1])));
      await say(seal.close((ByteData(9)..setUint64(1, size)).buffer.asUint8List()));
      // Numbers beyond the sign mean "to the end".
      if (to < 0 || to > size) to = size;
      while (at < to && at >= 0 && film.$1 == id) {
        Uint8List? some;
        if (body != null) {
          // What is still on its way to this device takes its time.
          final more = body.moveNext();
          while (!await more.then((_) => true).timeout(_alive, onTimeout: () => false)) {
            if (film.$1 != id) return;
            await say(seal.close(Uint8List(0)));
          }
          if (await more) some = Uint8List.fromList(body.current);
        } else {
          some = await read(at, min(_piece, to - at));
        }
        if (some == null || some.isEmpty) return;
        for (var i = 0; i < some.length && at < to; i += _piece) {
          final part = Uint8List.sublistView(some, i, min(some.length, min(i + _piece, i + to - at)));
          await say(seal.close(part));
          at += part.length;
        }
      }
      // The other closes it, once all of it is there.
      await frames.next(const Duration(seconds: 10));
    } finally {
      unawaited(body?.cancel());
      client?.close(force: true);
    }
  }

  server.listen((socket) async {
    if (!isAtHome(socket.remoteAddress, local: local) || busy >= _many) return socket.destroy();
    busy++;
    try {
      await give(socket);
    } on Object {
      // The other closes it whenever the player there jumps.
    }
    busy--;
    socket.destroy();
  }, onError: (_) {});
  main.send((news.sendPort, server.port));
}

// --- Who wants it ---

/// Why a film cannot be had.
class NotGiven implements Exception {
  const NotGiven(this.text);
  final String text;
}

/// The film of somebody else in the home, under an address of this device for the player.
class Taken {
  Taken._(this._isolate, this._tell, this.address);
  final Isolate _isolate;
  final SendPort _tell;
  final String address;

  /// Asks whether the film can be had, which takes a moment.
  static Future<Taken> from(Secret secret, String film, String name, List<At> ways) async {
    final news = ReceivePort();
    final isolate = await Isolate.spawn(_taking, (news.sendPort, secret.bytes, film, name, [for (final w in ways) keyOf(w)]), onExit: news.sendPort);
    final first = await news.first;
    if (first case (final SendPort tell, final String address)) return Taken._(isolate, tell, address);
    isolate.kill(priority: Isolate.immediate);
    throw NotGiven(first is String ? first : 'The other device cannot be reached. Look whether its firewall lets Power Explorer or the app through.');
  }

  /// The other may have got another address.
  void setWays(List<At> ways) => _tell.send([for (final w in ways) keyOf(w)]);

  void close() => _isolate.kill(priority: Isolate.immediate);
}

/// The other does not give it any more.
class _Over implements Exception {
  const _Over();
}

typedef _Line = ({Socket socket, _Frames frames, Seal seal, int size});

Future<void> _taking((SendPort, Uint8List, String, String, List<String>) of) async {
  final (main, secret, film, name, first) = of;
  final hellos = Hellos(Secret(secret)), news = ReceivePort();
  var ways = first;
  news.listen((m) => ways = m as List<String>);

  Future<_Line> askAt(At at, int from, int to) async {
    final socket = await Socket.connect(at.ip, at.port, timeout: const Duration(seconds: 2));
    try {
      socket.setOption(SocketOption.tcpNoDelay, true);
      // It is told below, where it is read from.
      unawaited(socket.done.catchError((_) => null));
      final frames = _Frames(socket), private = randomBytes(32), public = publicOf(private);
      socket.add(_framed(hellos.write((member: randomBytes(8), key: public, echo: Uint8List(32)))));
      final hello = hellos.read(await frames.next());
      final seal = hello == null || !same(hello.echo, public) ? null : hellos.agree(private, public, hello.key);
      if (seal == null) throw const FormatException();
      final ask = Uint8List(20)..setRange(0, 4, unhex(film));
      ByteData.sublistView(ask)
        ..setUint64(4, from)
        ..setUint64(12, to);
      socket.add(_framed(seal.close(ask)));
      // The film may have to be opened there first.
      final answer = seal.open(await frames.next(const Duration(seconds: 30)));
      if (answer == null) throw const FormatException();
      if (answer.length != 9 || answer[0] != 0) throw const _Over();
      return (socket: socket, frames: frames, seal: seal, size: ByteData.sublistView(answer).getUint64(1));
    } on Object {
      socket.destroy();
      rethrow;
    }
  }

  Future<_Line> ask(int from, int to) async {
    Object last = const SocketException.closed();
    for (final at in ways.map(readAt).nonNulls) {
      try {
        return await askAt(at, from, to);
      } on _Over catch (e) {
        last = e;
      } on Object {
        // Perhaps the next one.
      }
    }
    throw last;
  }

  /// Tries again for a while when the network was gone for a moment.
  Future<_Line?> patient(int from, int to, bool Function() gone) async {
    final since = Stopwatch()..start();
    while (!gone()) {
      try {
        return await ask(from, to);
      } on _Over {
        return null;
      } on Object {
        if (since.elapsed > _patience) return null;
        await Future<void>.delayed(const Duration(milliseconds: 500));
      }
    }
    return null;
  }

  try {
    (await ask(0, 0)).socket.destroy();
  } on _Over {
    return main.send('Your friend does not send this film any more.');
  } on Object {
    return main.send(0);
  }

  final word = hex(randomBytes(12)), server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);

  Future<void> serve(HttpRequest q) async {
    final r = q.response;
    var gone = false;
    try {
      if (!q.uri.path.startsWith('/$word/')) {
        r.statusCode = 404;
        return await r.close();
      }
      unawaited(r.done.then((_) => gone = true).catchError((_) => gone = true));
      final whole = await patient(0, 0, () => gone), size = whole?.size ?? 0;
      whole?.socket.destroy();
      if (size == 0) {
        r.statusCode = 503;
        return await r.close();
      }
      final m = RegExp(r'^bytes=(\d*)-(\d*)$').firstMatch(q.headers.value('range') ?? '');
      final a = int.tryParse(m?[1] ?? ''), b = int.tryParse(m?[2] ?? '');
      final from = a ?? (b == null ? 0 : max(0, size - b)), to = a == null || b == null ? size : min(b + 1, size);
      if (from >= to) {
        r.statusCode = 416;
        r.headers.set('content-range', 'bytes */$size');
        return await r.close();
      }
      if (m != null) {
        r.statusCode = 206;
        r.headers.set('content-range', 'bytes $from-${to - 1}/$size');
      }
      r.headers
        ..set('accept-ranges', 'bytes')
        ..set('content-type', 'application/octet-stream');
      r.contentLength = to - from;
      r.bufferOutput = false;
      if (q.method == 'HEAD') return await r.close();
      for (var at = from; at < to && !gone;) {
        final line = await patient(at, to, () => gone);
        if (line == null) break;
        try {
          while (at < to && !gone) {
            final piece = line.seal.open(await line.frames.next());
            if (piece == null) break;
            if (piece.isEmpty) continue;
            r.add(piece);
            await r.flush();
            at += piece.length;
          }
        } on Object {
          // It is asked for anew from here on.
        } finally {
          line.socket.destroy();
        }
      }
      await r.close();
    } on Object {
      // The player closed it, as it does at every jump.
    }
  }

  server.listen(serve, onError: (_) {});
  main.send((news.sendPort, 'http://127.0.0.1:${server.port}/$word/${Uri.encodeComponent(name.isEmpty ? 'film' : name)}'));
}
