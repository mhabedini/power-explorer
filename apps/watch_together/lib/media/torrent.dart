/// A small torrent client that only fetches: one film of one torrent, the part that is watched first, checked
/// against the hashes, and handed to the player over an address on this device. Nothing is sent to others.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';

import '../room/cipher.dart';
import '../room/dht.dart';
import '../room/keys.dart';
import '../room/net.dart' show clock;
import 'bencode.dart';

const _block = 16384, _mostPeers = 30, _ahead = 24;
const _films = {'mp4', 'm4v', 'mov', 'mkv', 'webm', 'avi', 'ts', '3gp', 'mpg', 'mpeg', 'wmv', 'flv'};

bool isFilm(String name) => _films.contains(name.split('.').last.toLowerCase());

class TorrentTrouble implements Exception {
  const TorrentTrouble(this.text);
  final String text;
}

/// What stands in a magnet link.
class Magnet {
  Magnet(this.hash, {this.index, this.name = '', this.trackers = const []});
  final Uint8List hash;
  final int? index;
  final String name;
  final List<String> trackers;

  static Magnet? read(String text) {
    final at = text.toLowerCase().indexOf('magnet:?');
    if (at < 0) return null;
    final parts = <(String, String)>[];
    for (final p in text.substring(at + 8).split(RegExp(r'\s')).first.split('&')) {
      final cut = p.indexOf('=');
      if (cut < 0) continue;
      try {
        parts.add((p.substring(0, cut), Uri.decodeQueryComponent(p.substring(cut + 1))));
      } on ArgumentError {
        // Not written as links are.
      }
    }
    String? first(String name) => parts.where((p) => p.$1 == name).firstOrNull?.$2;
    final hash = _hash(RegExp(r'^urn:btih:([a-z0-9]+)$', caseSensitive: false).firstMatch(first('xt') ?? '')?[1] ?? '');
    if (hash == null) return null;
    return Magnet(hash, index: int.tryParse(first('so') ?? ''), name: first('dn') ?? '', trackers: [for (final p in parts) if (p.$1 == 'tr' || p.$1.startsWith('tr.')) p.$2].take(20).toList());
  }

  static Uint8List? _hash(String t) {
    if (RegExp(r'^[0-9a-fA-F]{40}$').hasMatch(t)) return unhex(t);
    if (!RegExp(r'^[a-zA-Z2-7]{32}$').hasMatch(t)) return null;
    var held = BigInt.zero;
    for (final c in t.toUpperCase().codeUnits) {
      held = held << 5 | BigInt.from(c >= 65 ? c - 65 : c - 24);
    }
    return unhex(held.toRadixString(16).padLeft(40, '0'));
  }

  String linkOf(int index, String name) =>
      'magnet:?xt=urn:btih:${hex(hash)}&so=$index&dn=${Uri.encodeComponent(name)}${openTrackers(trackers).map((t) => '&tr=${Uri.encodeComponent(t)}').join()}';
}

/// Those that can be told to others. Ones with a personal key in them stay here, and so do those of the own network.
List<String> openTrackers(List<String> all) => all
    .where((t) {
      final u = Uri.tryParse(t);
      return u != null && const {'udp', 'http', 'https'}.contains(u.scheme) && const {'', '/', '/announce'}.contains(u.path) && !u.hasQuery && u.userInfo.isEmpty && isOutside(u.host) && t.length < 200;
    })
    .take(8)
    .toList();

/// A host on the internet, as far as its name tells, and not one in the own network.
bool isOutside(String host) {
  final ip = InternetAddress.tryParse(host);
  if (ip != null) return isPublic((ip: ip, port: 5000));
  final h = host.toLowerCase();
  return h.contains('.') && !h.endsWith('.local') && !h.endsWith('.localhost') && !h.endsWith('.') && h.contains(RegExp('[a-z]')) && !h.startsWith('0x');
}

typedef Part = ({String name, int start, int size});

/// What is in a torrent.
class Contents {
  Contents(this.name, this.piece, this.hashes, this.parts) : size = parts.fold(0, (a, p) => a + p.size);
  final String name;
  final int piece, size;
  final Uint8List hashes;
  final List<Part> parts;
  int get pieces => hashes.length ~/ 20;
  int sizeOf(int i) => min(piece, size - i * piece);

  static Contents? read(Object? info) {
    if (info is! Map<String, Object?>) return null;
    final piece = info['piece length'], hashes = info['pieces'];
    if (piece is! int || piece < _block || piece > 64 << 20 || hashes is! Uint8List || hashes.isEmpty || hashes.length % 20 != 0) return null;
    String text(Object? b) => b is Uint8List ? utf8.decode(b, allowMalformed: true) : '';
    final name = text(info['name']), parts = <Part>[];
    var at = 0;
    void add(String name, Object? length) {
      if (length is int && length >= 0) parts.add((name: name, start: at, size: length));
      at += length is int ? max(0, length) : 0;
    }

    if (info['files'] case final List files) {
      for (final f in files) {
        if (f is! Map<String, Object?>) return null;
        final path = f['path'];
        add(path is List && path.isNotEmpty ? text(path.last) : '', f['length']);
      }
    } else {
      add(name, info['length']);
    }
    final c = Contents(name, piece, hashes, parts);
    return c.size > 0 && (c.size + piece - 1) ~/ piece == c.pieces ? c : null;
  }

  /// The film that is meant: the one of the link, or the largest.
  int? film(int? wanted) {
    if (wanted != null && wanted >= 0 && wanted < parts.length) return isFilm(parts[wanted].name) ? wanted : null;
    int? best;
    for (var i = 0; i < parts.length; i++) {
      if (isFilm(parts[i].name) && (best == null || parts[i].size > parts[best].size)) best = i;
    }
    return best;
  }
}

/// A piece that is being fetched.
class _Work {
  _Work(this.i, int size) : bytes = Uint8List(size), asked = {}, have = {};
  final int i;
  final Uint8List bytes;

  /// Blocks by their place, and when they were asked for.
  final Map<int, int> asked;
  final Set<int> have;

  /// Who sent something of it.
  final from = <_Peer>{};
  int get blocks => (bytes.length + _block - 1) ~/ _block;
  bool get done => have.length == blocks;
}

class _Peer {
  _Peer(this.socket);
  final Socket socket;
  var held = Uint8List(0);
  bool shaken = false, choked = true, dead = false;
  int metadataId = 0;
  final has = <int>{};
  bool hasAll = false;
  final asked = <(int, int)>{};
  int heard = clock(), wrong = 0;
  void send(int kind, [List<int> body = const []]) {
    final head = ByteData(5)
      ..setUint32(0, body.length + 1)
      ..setUint8(4, kind);
    _put([...head.buffer.asUint8List(), ...body]);
  }

  void _put(List<int> bytes) {
    if (dead) return;
    try {
      socket.add(bytes);
    } on Object {
      dead = true;
    }
  }
}

class Torrent {
  Torrent(this.magnet, this.folder, {List<At> peers = const [], this.search = true}) {
    _known.addAll({for (final p in peers) keyOf(p): p});
  }

  /// From a torrent file.
  static Torrent? fromFile(Uint8List bytes, Directory folder) {
    final read = decodeWith(bytes, 'info');
    if (read == null || read.$2 == null) return null;
    final (all, info) = read;
    final contents = Contents.read(all['info']);
    if (contents == null) return null;
    final trackers = <String>[
      if (all['announce'] case final Uint8List t) latin1.decode(t),
      if (all['announce-list'] case final List l) ...l.whereType<List>().expand((t) => t.whereType<Uint8List>()).map(latin1.decode),
    ];
    return Torrent(Magnet(Uint8List.fromList(sha1.convert(info!).bytes), trackers: trackers.toSet().take(20).toList()), folder)..contents = contents;
  }

  final Magnet magnet;
  final Directory folder;

  /// Whether others are looked for, and not only those that are given.
  final bool search;
  Contents? contents;
  int? index;
  final _id = Uint8List.fromList([...ascii.encode('-WT0100-'), ...randomBytes(12)]);
  final _known = <String, At>{}, _tried = <String, int>{};
  final _peers = <_Peer>[];
  var _connecting = 0;
  /// Those that can be read, and those that are whole but may still be on their way to the file.
  final _have = <int>{}, _whole = <int>{}, _works = <int, _Work>{};
  final _metadata = <int, Uint8List>{};
  int _metadataSize = 0, _reader = 0, _came = 0, _fresh = 0;
  int speed = 0;
  RandomAccessFile? _file;
  Future<void> _writing = Future.value();
  Timer? _timer;
  HttpServer? _server;
  late final _word = hex(randomBytes(12));
  final _news = StreamController<void>.broadcast();
  RawDatagramSocket? _udp;
  Dht? _dht;
  bool closed = false;
  int _trackersAt = 0, _speedAt = 0;

  int get people => _peers.where((p) => p.shaken).length;
  Part get part => contents!.parts[index!];
  int get _first => part.start ~/ contents!.piece;
  int get _last => (part.start + part.size - 1) ~/ contents!.piece;

  /// 0 to 1.
  double get share => contents == null || index == null ? 0 : _have.length / (_last - _first + 1);
  File get file => File('${folder.path}/${hex(magnet.hash)}-$index');

  /// Looks for others and for what is in it. Gives the address for the player.
  Future<Uri> open({Duration patience = const Duration(minutes: 2)}) async {
    _timer = Timer.periodic(const Duration(milliseconds: 100), (_) => _tick());
    if (search) unawaited(_beginSearch());
    final end = DateTime.now().add(patience);
    while (contents == null) {
      if (closed) throw const TorrentTrouble('');
      if (DateTime.now().isAfter(end)) throw const TorrentTrouble('Nobody who has this torrent could be found. Try again later.');
      await _news.stream.first.timeout(const Duration(seconds: 1), onTimeout: () {});
    }
    index = contents!.film(magnet.index);
    if (index == null) throw const TorrentTrouble('There is no film in this torrent.');
    await folder.create(recursive: true);
    if (closed) throw const TorrentTrouble('');
    _file = await file.open(mode: FileMode.write);
    _server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    _server!.listen(_serve, onError: (_) {});
    // The end holds the index of many films.
    _reader = 0;
    return Uri.parse('http://127.0.0.1:${_server!.port}/$_word/film.${part.name.split('.').last.toLowerCase()}');
  }

  Future<void> close() async {
    closed = true;
    _timer?.cancel();
    _udp?.close();
    for (final p in _peers) {
      p.dead = true;
      p.socket.destroy();
    }
    await _server?.close(force: true);
    await _writing;
    await _file?.close();
    if (index != null && await file.exists()) await file.delete();
    if (!_news.isClosed) await _news.close();
  }

  // --- Others ---

  Future<void> _beginSearch() async {
    try {
      final udp = await RawDatagramSocket.bind(InternetAddress.anyIPv4, 0);
      if (closed) return udp.close();
      _udp = udp;
      final dht = _dht = Dht(magnet.hash, six: false, leaves: false);
      udp.listen((e) {
        if (e != RawSocketEvent.read) return;
        for (Datagram? d; (d = udp.receive()) != null;) {
          final from = (ip: d!.address, port: d.port);
          _hearTracker(from, d.data);
          dht.hear(from, d.data).where(isPublic).forEach(_know);
        }
      }, onError: (_) {});
      dht.begin(await startNodes());
    } on SocketException {
      // The trackers may still know somebody.
    }
  }

  void _know(At at) {
    if (_known.length < 400) _known.putIfAbsent(keyOf(at), () => at);
  }

  final _asks = <String, Uri>{};

  Future<void> _askTrackers() async {
    for (final u in magnet.trackers.map(Uri.tryParse).nonNulls) {
      if (u.scheme == 'udp') {
        try {
          final ip = (await InternetAddress.lookup(u.host, type: InternetAddressType.IPv4)).first, t = randomBytes(4);
          _asks[hex(t)] = u;
          _sendUdp((ip: ip, port: u.port), [0, 0, 4, 0x17, 0x27, 0x10, 0x19, 0x80, 0, 0, 0, 0, ...t]);
        } on Object {
          continue;
        }
      } else if (u.scheme.startsWith('http')) {
        unawaited(_askHttp(u));
      }
    }
  }

  void _sendUdp(At to, List<int> bytes) {
    try {
      _udp?.send(bytes, to.ip, to.port);
    } on SocketException {
      // Like one that was lost.
    }
  }

  void _hearTracker(At from, Uint8List d) {
    if (d.length < 16) return;
    final t = hex(d.sublist(4, 8));
    if (!_asks.containsKey(t)) return;
    final action = ByteData.sublistView(d).getUint32(0);
    if (action == 0) {
      final next = randomBytes(4);
      _asks[hex(next)] = _asks.remove(t)!;
      _sendUdp(from, [...d.sublist(8, 16), 0, 0, 0, 1, ...next, ...magnet.hash, ..._id, ...Uint8List(8), ...(ByteData(8)..setInt64(0, 1 << 40)).buffer.asUint8List(), ...Uint8List(8), 0, 0, 0, 2, ...Uint8List(4), ...randomBytes(4), 0, 0, 0, 80, 0, 1]);
    } else if (action == 1 && d.length >= 20) {
      _asks.remove(t);
      _takePeers(d.sublist(20), tracker: true);
    }
  }

  void _takePeers(Uint8List all, {bool tracker = false}) {
    for (var i = 0; i + 6 <= min(all.length, 1200); i += 6) {
      final at = unpackAt(all.sublist(i, i + 6))!;
      if (isPublic(at) || !search) _know(at);
    }
  }

  Future<void> _askHttp(Uri u) async {
    String raw(List<int> b) => b.map((c) => '%${c.toRadixString(16).padLeft(2, '0')}').join();
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 10);
    try {
      final more = 'info_hash=${raw(magnet.hash)}&peer_id=${raw(_id)}&port=1&uploaded=0&downloaded=0&left=1&compact=1&numwant=80&event=started';
      final answer = await (await client.getUrl(Uri.parse('$u${u.hasQuery ? '&' : '?'}$more'))).close().timeout(const Duration(seconds: 15));
      final body = BytesBuilder();
      await for (final part in answer) {
        body.add(part);
        if (body.length > 1 << 20) return;
      }
      if (decode(body.toBytes()) case {'peers': final Uint8List peers}) _takePeers(peers, tracker: true);
    } on Object {
      // Many trackers of old links are gone.
    } finally {
      client.close(force: true);
    }
  }

  Future<void> _connect(At at) async {
    _connecting++;
    try {
      final socket = await Socket.connect(at.ip, at.port, timeout: const Duration(seconds: 6));
      if (closed) return socket.destroy();
      // Many small questions, none of which should wait for the next.
      socket.setOption(SocketOption.tcpNoDelay, true);
      final p = _Peer(socket);
      _peers.add(p);
      unawaited(socket.done.catchError((_) {}));
      p._put([19, ...ascii.encode('BitTorrent protocol'), 0, 0, 0, 0, 0, 0x10, 0, 0, ...magnet.hash, ..._id]);
      socket.listen((d) => _hear(p, d), onError: (_) => p.dead = true, onDone: () => p.dead = true, cancelOnError: true);
    } on Object {
      // Not there any more.
    } finally {
      _connecting--;
    }
  }

  void _hear(_Peer p, Uint8List data) {
    if (p.dead) return;
    p.heard = clock();
    p.held = p.held.isEmpty ? data : Uint8List.fromList([...p.held, ...data]);
    if (!p.shaken) {
      if (p.held.length < 68) return;
      if (p.held[0] != 19 || !same(p.held.sublist(28, 48), magnet.hash)) return _drop(p);
      final knows = p.held[25] & 0x10 != 0;
      p.shaken = true;
      p.held = p.held.sublist(68);
      if (knows) p.send(20, [0, ...encode({'m': {'ut_metadata': 1}})]);
      p.send(2);
    }
    var at = 0;
    while (p.held.length - at >= 4) {
      final length = ByteData.sublistView(p.held, at).getUint32(0);
      if (length > 4 << 20) return _drop(p);
      if (p.held.length - at < 4 + length) break;
      if (length > 0) _message(p, p.held[at + 4], Uint8List.sublistView(p.held, at + 5, at + 4 + length));
      if (p.dead) return;
      at += 4 + length;
    }
    if (at > 0) p.held = p.held.sublist(at);
  }

  void _drop(_Peer p) {
    p.dead = true;
    p.socket.destroy();
  }

  void _message(_Peer p, int kind, Uint8List b) {
    final d = ByteData.sublistView(b);
    switch (kind) {
      case 0:
        p.choked = true;
        _forget(p);
      case 1:
        p.choked = false;
      case 4 when b.length == 4:
        p.has.add(d.getUint32(0));
      case 5:
        for (var i = 0; i < b.length * 8; i++) {
          if (b[i >> 3] >> (7 - i % 8) & 1 == 1) p.has.add(i);
        }
      case 7 when b.length > 8:
        _takeBlock(p, d.getUint32(0), d.getUint32(4), Uint8List.sublistView(b, 8));
      case 20 when b.isNotEmpty:
        _extension(p, b[0], b.sublist(1));
    }
  }

  void _extension(_Peer p, int kind, Uint8List b) {
    final said = decode(b);
    if (said is! Map<String, Object?>) return;
    if (kind == 0) {
      final m = said['m'], size = said['metadata_size'];
      if (m is Map<String, Object?> && m['ut_metadata'] is int) p.metadataId = m['ut_metadata']! as int;
      if (size is int && size > 0 && size <= 16 << 20 && _metadataSize == 0) _metadataSize = size;
      if (contents == null && p.metadataId > 0) {
        for (var i = 0; i * _block < _metadataSize; i++) {
          if (!_metadata.containsKey(i)) p.send(20, [p.metadataId, ...encode({'msg_type': 0, 'piece': i})]);
        }
      }
    } else if (kind == 1 && said['msg_type'] == 1 && contents == null) {
      final i = said['piece'];
      if (i is! int || i < 0 || i * _block >= _metadataSize) return;
      _metadata[i] = b.sublist(lengthOf(b));
      final whole = BytesBuilder();
      for (var n = 0; n * _block < _metadataSize; n++) {
        final part = _metadata[n];
        if (part == null) return;
        whole.add(part);
      }
      final bytes = whole.toBytes();
      if (same(sha1.convert(bytes).bytes, magnet.hash)) {
        contents = Contents.read(decode(bytes));
        _tell();
      }
      // From somebody who lies. Another one is asked.
      if (contents == null) {
        _metadata.clear();
        _metadataSize = 0;
        _drop(p);
      }
    }
  }

  void _tell() {
    if (!_news.isClosed) _news.add(null);
  }

  // --- Pieces ---

  void _forget(_Peer p) {
    for (final (i, at) in p.asked) {
      _works[i]?.asked.remove(at);
    }
    p.asked.clear();
  }

  void _takeBlock(_Peer p, int i, int at, Uint8List bytes) {
    if (!p.asked.remove((i, at))) return;
    final w = _works[i];
    if (w == null || at + bytes.length > w.bytes.length || bytes.length != min(_block, w.bytes.length - at)) return;
    w.bytes.setAll(at, bytes);
    w.have.add(at);
    w.asked.remove(at);
    w.from.add(p);
    _fresh += bytes.length;
    if (w.done) _finish(w);
    _ask(p);
  }

  void _finish(_Work w) {
    _works.remove(w.i);
    final c = contents!;
    if (!same(sha1.convert(w.bytes).bytes, c.hashes.sublist(w.i * 20, w.i * 20 + 20))) {
      // From somebody who lies, or whose device is broken. With several it takes a few to know who.
      for (final p in w.from) {
        if (w.from.length == 1 || ++p.wrong >= 3) _drop(p);
      }
      return;
    }
    _whole.add(w.i);
    // Only what belongs to the film goes to the memory of the device.
    final from = w.i * c.piece, start = max(from, part.start), end = min(from + w.bytes.length, part.start + part.size);
    _writing = _writing.then((_) async {
      if (closed) return;
      await _file!.setPosition(start - part.start);
      await _file!.writeFrom(w.bytes, start - from, end - from);
      _have.add(w.i);
      _tell();
    }).catchError((_) {});
  }

  /// The pieces from where the player reads come first, and then the rest from the front.
  int? _next(_Peer p) {
    final c = contents!, from = (part.start + _reader) ~/ c.piece;
    bool wants(int i) {
      if (_whole.contains(i) || !(p.hasAll || p.has.contains(i))) return false;
      final w = _works[i];
      return w == null || w.asked.length + w.have.length < w.blocks || i < from + 2 && w.asked.values.any((t) => clock() - t > 4000);
    }

    for (var i = from; i <= min(_last, from + _ahead); i++) {
      if (wants(i)) return i;
    }
    if (_works.length > 40) return null;
    if (wants(_last)) return _last;
    for (var i = from; i <= _last; i++) {
      if (wants(i)) return i;
    }
    for (var i = _first; i < from; i++) {
      if (wants(i)) return i;
    }
    return null;
  }

  void _ask(_Peer p) {
    if (index == null || p.choked || p.dead || _file == null) return;
    while (p.asked.length < 24) {
      final i = _next(p);
      if (i == null) return;
      final w = _works.putIfAbsent(i, () => _Work(i, contents!.sizeOf(i))), now = clock();
      var asked = false;
      for (var at = 0; at < w.bytes.length && p.asked.length < 24; at += _block) {
        final before = w.asked[at];
        if (w.have.contains(at) || p.asked.contains((i, at)) || before != null && now - before < 4000) continue;
        w.asked[at] = now;
        p.asked.add((i, at));
        asked = true;
        p.send(6, (ByteData(12)..setUint32(0, i)..setUint32(4, at)..setUint32(8, min(_block, w.bytes.length - at))).buffer.asUint8List());
      }
      if (!asked) return;
    }
  }

  void _tick() {
    final now = clock();
    for (final p in _peers.where((p) => p.dead || now - p.heard > (p.shaken ? 90000 : 10000)).toList()) {
      if (!p.dead) _drop(p);
      _forget(p);
      _peers.remove(p);
    }
    for (final (to, packet) in _dht?.tick(now, _known.length < 20 ? 15000 : 120000) ?? const <Packet>[]) {
      _sendUdp(to, packet);
    }
    if ((search || _trackersAt == 0) && now >= _trackersAt && magnet.trackers.isNotEmpty) {
      _trackersAt = now + (people < 5 ? 60000 : 600000);
      unawaited(_askTrackers());
    }
    if (_peers.length + _connecting < _mostPeers && share < 1) {
      final next = _known.entries.where((k) => now - (_tried[k.key] ?? -1 << 40) > 60000).take(3).toList();
      for (final k in next) {
        _tried[k.key] = now;
        unawaited(_connect(k.value));
      }
    }
    if (contents != null) _peers.where((p) => p.shaken).forEach(_ask);
    if (now - _speedAt >= 1000) {
      speed = _speedAt == 0 ? 0 : (_fresh - _came) * 1000 ~/ (now - _speedAt);
      _came = _fresh;
      _speedAt = now;
    }
  }

  // --- The player ---

  /// Answers the player of this device. The address holds a word that no other program knows.
  Future<void> _serve(HttpRequest q) async {
    final r = q.response, size = part.size;
    try {
      if (!q.uri.path.startsWith('/$_word/')) {
        r.statusCode = 404;
        return await r.close();
      }
      final m = RegExp(r'^bytes=(\d*)-(\d*)$').firstMatch(q.headers.value('range') ?? '');
      var from = 0, to = size - 1;
      if (m != null) {
        final a = int.tryParse(m[1]!), b = int.tryParse(m[2]!);
        from = a ?? max(0, size - (b ?? 0));
        to = a == null || b == null ? size - 1 : min(b, size - 1);
        if (from >= size || from > to) {
          r.statusCode = 416;
          return await r.close();
        }
        r.statusCode = 206;
        r.headers.set('content-range', 'bytes $from-$to/$size');
      }
      r.headers
        ..set('accept-ranges', 'bytes')
        ..set('content-type', _type(part.name));
      r.contentLength = to - from + 1;
      r.bufferOutput = false;
      if (q.method == 'HEAD') return await r.close();
      var gone = false;
      unawaited(r.done.then((_) => gone = true).catchError((_) => gone = true));
      final input = await file.open();
      try {
        final piece = contents!.piece;
        for (var at = from; at <= to && !gone && !closed;) {
          final i = (part.start + at) ~/ piece;
          // A look at the end of the film is no jump.
          if (at < size - 2 * piece || size < 4 * piece) _reader = at;
          while (!_have.contains(i) && !gone && !closed) {
            _reader = at;
            await _news.stream.first.timeout(const Duration(milliseconds: 500), onTimeout: () {});
          }
          if (gone || closed) break;
          final n = min(min(to + 1, (i + 1) * piece - part.start) - at, 256 << 10);
          await input.setPosition(at);
          r.add(await input.read(n));
          await r.flush();
          at += n;
        }
      } finally {
        await input.close();
      }
      await r.close();
    } on Object {
      // The player closed it, as it does at every jump.
    }
  }

  static String _type(String name) => switch (name.split('.').last.toLowerCase()) {
        'mkv' => 'video/x-matroska', 'webm' => 'video/webm', 'mov' => 'video/quicktime', 'ts' => 'video/mp2t', 'avi' => 'video/x-msvideo', _ => 'video/mp4', //
      };
}
