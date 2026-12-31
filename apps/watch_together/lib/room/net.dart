/// The sockets of a room. One port serves for the search in the DHT and for the talk, see docs/design/watch-together.md.
library;

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'dht.dart';
import 'room.dart';

final _group = InternetAddress('239.255.77.87');
const _near = [21877, 38877];

/// Ports of the tests, which stay on this device. The same as those of the Windows program.
const localPorts = (21880, 21890);

final _watch = Stopwatch()..start();

/// Milliseconds of a clock that only goes forward.
int clock() => _watch.elapsedMilliseconds + 1000000000;

/// Sends packets. When many go out at once, a socket now and then takes one of them not at all, and says so only by a
/// zero. Such a one waits for the next turn.
class Sender {
  var _later = <(RawDatagramSocket, At, Uint8List)>[];

  void send(RawDatagramSocket? socket, At to, Uint8List packet) {
    if (socket == null) return;
    try {
      if (socket.send(packet, to.ip, to.port) == 0 && _later.length < 200) _later.add((socket, to, packet));
    } on SocketException {
      // Like a packet that was lost.
    }
  }

  void again() {
    if (_later.isEmpty) return;
    final now = _later;
    _later = [];
    for (final (socket, to, packet) in now) {
      send(socket, to, packet);
    }
  }
}

/// The addresses of this device in the networks of homes, those that begin with 192 first.
Future<List<(InternetAddress, NetworkInterface)>> homeNetworks() async {
  try {
    final all = await NetworkInterface.list(type: InternetAddressType.IPv4);
    final found = {for (final n in all) for (final a in n.addresses.where(isHome)) a.address: (a, n)};
    int last((InternetAddress, NetworkInterface) v) => v.$1.rawAddress[0] == 192 ? 0 : 1;
    return found.values.toList()..sort((a, b) => last(a) - last(b));
  } on Object {
    // Without a list of networks the usual way remains.
    return const [];
  }
}

/// Knocks in every network, and at the device that leads out of it: the phone whose hotspot this is, or the computer on
/// which this phone is imitated.
void knockAt(RawDatagramSocket socket, List<InternetAddress> networks, Uint8List knock, void Function(At, Uint8List) send) {
  // The number of the setting that chooses the network: other systems than Linux have it from BSD.
  final choice = Platform.isAndroid || Platform.isLinux ? 32 : 9;
  for (final ip in networks.isEmpty ? [InternetAddress.anyIPv4] : networks) {
    try {
      socket.setRawOption(RawSocketOption(RawSocketOption.levelIPv4, choice, ip.rawAddress));
    } on Object {
      // Then it goes the usual way.
    }
    for (final p in _near) {
      send((ip: _group, port: p), knock);
      final b = ip.rawAddress;
      for (final last in const [1, 2]) {
        if (b[0] != 0 && b[3] != last) send((ip: InternetAddress.fromRawAddress(Uint8List.fromList([b[0], b[1], b[2], last])), port: p), knock);
      }
    }
  }
}

class RoomNet {
  RoomNet(this.room, {this.onNews, this.near = const []});
  final Room room;

  /// Where the link says that the friend is, in the same home.
  final List<At> near;

  /// Called when there is something new to see.
  final void Function()? onNews;
  RawDatagramSocket? _four, _six;
  final _knocks = <RawDatagramSocket>[];
  final _sender = Sender();
  late final _dhts = [Dht(room.secret.place, six: false), Dht(room.secret.place, six: true)];
  Timer? _timer, _around;
  var _networks = <InternetAddress>[];
  int? _tried;
  final int _since = clock();
  int? _knocked;
  int _seen = -1;
  bool _closed = false;

  /// There is no socket at all.
  bool none = false;

  /// One's address is left in the public network.
  bool get isLeft => _dhts.any((d) => d.leftWith > 0);

  /// The router uses another port for each partner.
  bool get isStrict => _dhts[0].isStrict && _dhts[1].leftWith == 0;

  Future<void> open() async {
    try {
      if (room.local) {
        for (var p = localPorts.$1; p < localPorts.$2 && _four == null; p++) {
          _four = await RawDatagramSocket.bind(InternetAddress.loopbackIPv4, p, reuseAddress: false).then<RawDatagramSocket?>((s) => s).catchError((_) => null);
        }
      } else {
        _four = await RawDatagramSocket.bind(InternetAddress.anyIPv4, 0);
        _four!.multicastHops = 1;
        // Those at home find each other over IPv4.
        if (overInternet) _six = await RawDatagramSocket.bind(InternetAddress.anyIPv6, 0).then<RawDatagramSocket?>((s) => s).catchError((_) => null);
        for (final p in _near) {
          try {
            final s = await RawDatagramSocket.bind(InternetAddress.anyIPv4, p, reuseAddress: true);
            s.joinMulticast(_group);
            _knocks.add(s);
          } on Object {
            // Without it, one's own knocks still reach the others.
          }
        }
        await _lookAround();
        _around = Timer.periodic(const Duration(seconds: 10), (_) => unawaited(_lookAround()));
        if (overInternet) unawaited(_begin());
      }
    } on SocketException {
      _four = null;
    }
    none = _four == null;
    if (_closed || none) {
      _shut();
      onNews?.call();
      return;
    }
    for (final s in [_four!, ?_six, ..._knocks]) {
      s.listen((e) => _receive(s, e), onError: (_) {});
    }
    _timer = Timer.periodic(const Duration(milliseconds: 20), (_) => _tick());
  }

  /// The networks that this device is part of. With a VPN these are several, and the way to friends in the same home is
  /// not the one that everything else goes.
  Future<void> _lookAround() async {
    try {
      final now = await homeNetworks();
      if (_closed) return;
      for (final (a, n) in now.where((v) => !_networks.contains(v.$1))) {
        for (final s in _knocks) {
          try {
            s.joinMulticast(_group, n);
          } on Object {
            // This one hears nothing, but its own knocks go out.
          }
        }
        _knocked = null;
        assert(a.address.isNotEmpty);
      }
      _networks = [for (final (a, _) in now) a];
      final port = _four?.port;
      if (port != null) room.own = [for (final a in _networks) (ip: a, port: port)];
      onNews?.call();
    } on Object {
      // Without a list of networks the usual way remains.
    }
  }

  /// Without a network at first, it is asked again.
  Future<void> _begin() async {
    for (final wait in const [0, 5, 10, 20, 40, 60, 60, 60]) {
      await Future<void>.delayed(Duration(seconds: wait));
      if (_closed) return;
      final found = await startNodes();
      for (final d in _dhts) {
        d.begin(found);
      }
      if (found.isNotEmpty) return;
    }
  }

  void _receive(RawDatagramSocket s, RawSocketEvent e) {
    if (e != RawSocketEvent.read) return;
    for (var n = 0; n < 200; n++) {
      final d = s.receive();
      if (d == null) return;
      final from = (ip: d.address, port: d.port), now = clock();
      if (d.data.isNotEmpty && d.data[0] == 0x64 && !_knocks.contains(s)) {
        final dht = _dhts[d.address.type == InternetAddressType.IPv6 ? 1 : 0];
        for (final at in dht.hear(from, d.data)) {
          if (keyOf(at) != dht.own && isPublic(at)) room.tryAt(at, now);
        }
      } else {
        room.hear(from, d.data, now);
      }
    }
  }

  void _send(At to, Uint8List packet) {
    _sender.send(to.ip.type == InternetAddressType.IPv6 ? _six : _four, to, packet);
  }

  void _tick() {
    final now = clock();
    _sender.again();
    for (final (to, packet) in room.tick(now)) {
      _send(to, packet);
    }
    final alone = !room.isLinked;
    if (alone && near.isNotEmpty && (_tried == null || now >= _tried! + 20000)) {
      _tried = now;
      for (final at in near) {
        room.tryAt(at, now);
      }
    }
    final knockEvery = now < _since + 30000 ? 1500 : alone ? 5000 : 20000;
    if (_knocked == null || now >= _knocked! + knockEvery) {
      _knocked = now;
      final knock = room.knock();
      if (room.local) {
        for (var p = localPorts.$1; p < localPorts.$2; p++) {
          _send((ip: InternetAddress.loopbackIPv4, port: p), knock);
        }
      } else {
        knockAt(_four!, _networks, knock, _send);
      }
    }
    if (!room.local) {
      final every = !alone ? 300000 : now < _since + 600000 ? 15000 : 60000;
      for (final d in _dhts.where((d) => !d.isEmpty)) {
        for (final (to, packet) in d.tick(now, every)) {
          _send(to, packet);
        }
      }
    }
    if (room.changes != _seen) {
      _seen = room.changes;
      onNews?.call();
    }
  }

  void close() {
    if (_closed) return;
    _closed = true;
    final last = room.leave();
    // Twice, as nobody asks for it again.
    for (var i = 0; i < 2; i++) {
      for (final (to, packet) in last) {
        _send(to, packet);
      }
    }
    _shut();
  }

  void _shut() {
    _timer?.cancel();
    _around?.cancel();
    for (final s in [_four, _six, ..._knocks].nonNulls) {
      s.close();
    }
  }
}
