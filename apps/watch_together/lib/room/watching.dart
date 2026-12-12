/// Keeps the player of this device where the room is, and tells the room how it is doing. The same rules as
/// `src/pages/player/together.rs` of the Windows program.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';

import '../media/player.dart';
import '../media/torrent.dart';
import '../media/tube.dart';
import 'call.dart';
import 'dht.dart' show At, keyOf;
import 'give.dart';
import 'keys.dart';
import 'net.dart';
import 'room.dart';

/// Nearer than this is in step, in seconds. Farther than [_far] it jumps, and otherwise it goes a little faster or
/// slower.
const _close = 0.04, _far = 1.5;

/// A player that has no speeds in between jumps sooner. It takes a moment to go on after that, which is learned.
const _farCoarse = 0.5;
const _rest = 3000;

/// A web link as others may have it: without a name and password.
String? toShare(String text) {
  final u = Uri.tryParse(text.trim());
  if (u == null || !const {'http', 'https'}.contains(u.scheme) || u.host.isEmpty) return null;
  return (u.userInfo.isEmpty ? u : u.replace(userInfo: '')).toString().replaceFirst(RegExp(r'^(https?://)@'), r'$1');
}

/// Why this app cannot play a web page by its address. Films of YouTube it can.
String? pageTrouble(String link) {
  final host = Uri.tryParse(link)?.host.toLowerCase() ?? '';
  bool of(String s) => host == s || host.endsWith('.$s');
  if (of('instagram.com')) return 'Instagram pages play only in Power Explorer. Here, use the link of a film itself.';
  return (of('youtube.com') || of('youtu.be')) && tubeId(link) == null ? 'This page of YouTube is not a film. Open the film there, and copy its link.' : null;
}

String fitByLength(double? own, double theirs) => own != null && theirs > 0 && (own - theirs).abs() > 2 ? 'other' : 'like';

class Watching extends ChangeNotifier {
  Watching(this.room, this.player, {this.folder, List<At> near = const [], this.call}) {
    call?.addListener(notifyListeners);
    net = RoomNet(room, onNews: notifyListeners, near: near);
    player.addListener(_step);
    player.onUser = (play) {
      if (shares && !_closed) _all((now) => room.play(play, now));
    };
    _timer = Timer.periodic(const Duration(milliseconds: 100), (_) => tick());
  }
  final Room room;
  final FilmPlayer player;
  final Future<Directory> Function()? folder;

  /// The voices and cameras. `null` where this app has no way to talk.
  final Call? call;
  late final RoomNet net;
  Timer? _timer;
  bool _closed = false;

  /// The film that this device has open, and how it fits.
  String? opened;
  String fit = '';
  (int, String)? _print;
  String? declined;

  /// Shown until the user closes it.
  String? trouble;

  /// What the device says of it, for whoever looks after this app.
  String detail = '';
  bool opening = false;
  Torrent? torrent;
  int? _jumped;

  /// For a player without speeds in between: how much farther it is sent as it loses that much, whether that is still
  /// to be seen, how often it was sent since the room last changed, and where it was sent while the film stands.
  double _lead = 0;
  bool _look = false;
  int _sent = 0, _rev = 0;
  double? _stood;

  /// The user knows that the film cannot be played.
  bool _said = false;
  double _rate = 0;

  /// The film goes to devices in the same home, when the user wants that.
  bool mayGive = false;
  Giver? _giver;
  bool _begins = false;

  /// What can be given: a file of this device, or a torrent under its address here.
  ({String? file, String? address, int size})? _own;

  /// The film comes from another device at home.
  Taken? _taken;
  bool asksNear = false;
  String _ways = '';
  bool get isTaken => _taken != null;

  /// Whether the film that is open could go to the others at home.
  bool get canGive => shares && _own != null;

  /// Who gives the film of the room here, inside the home.
  String? get giver => room.giver()?.$1;

  /// One's own film for everybody, once it is loaded.
  Film? _offer;

  Film? get film => room.stand.film;

  /// The film that is open is the one of the room, so that everybody shares its buttons.
  bool get shares => film != null && opened == film!.id;

  /// The film is on the screen. Some players begin only there.
  bool get shows => shares || _offer != null && player.mustBeSeen;

  /// Someone chose a film that is not open here yet.
  bool get isAsked => film != null && !shares && film!.by != room.me && !opening;

  // --- What the user does, for everybody ---

  void toggle() {
    _jumped = null;
    _all((now) => room.play(!room.stand.plays(now), now));
  }

  void jump(double seconds) {
    _jumped = null;
    _all((now) => room.jump((seconds * 1000).round(), now));
  }

  void setSpeed(double speed) => _all((now) => room.setSpeed(speed, now));
  void setWait(bool on) => _all((now) => room.setWait(on, now));
  void goOnWithout() => _all((now) => room.goOnWithout(now));
  void write(String text) => _all((now) => room.write(text, now));

  void _all(void Function(int now) act) {
    act(clock());
    _step();
    notifyListeners();
  }

  /// Others at home can find the room.
  void setShown(bool on) {
    room.door.setOpen(on);
    notifyListeners();
  }

  void letIn(String guest, bool yes) => _all((now) => room.door.answer(guest, yes, now));

  void setGive(bool on) {
    mayGive = on;
    _all((_) => _give());
  }

  /// Begins or ends to give the film.
  void _give() {
    final own = _own, id = film?.id;
    if (!mayGive || !canGive || id == null || own == null) {
      if (_giver?.film != null) {
        _giver!.rest();
        room.giveAt(null);
        notifyListeners();
      }
      return;
    }
    final giver = _giver;
    if (giver == null) {
      if (_begins) return;
      _begins = true;
      Giver.start(room.secret, local: room.local).then((g) {
        _closed ? g.close() : _giver = g;
        _begins = false;
      }, onError: (_) {});
    } else {
      if (giver.film != id) {
        final file = own.file;
        giver.give(id, address: own.address, size: own.size, read: file == null ? null : (from, length) async => (await Device.read(file, from, length))?.$1);
        notifyListeners();
      }
      // This device may get another address.
      room.giveAt(giver.port);
    }
  }

  /// The film comes from the device at home that gives it.
  Future<void> takeNear() async {
    final f = film, from = room.giver();
    if (f == null || from == null || asksNear) return;
    declined = null;
    trouble = null;
    asksNear = true;
    notifyListeners();
    try {
      final taken = await Taken.from(room.secret, f.id, f.name, from.$2);
      asksNear = false;
      if (_closed || film?.id != f.id) return taken.close();
      await _closeTorrent();
      _taken = taken;
      await _take(f, taken.address, null);
    } on NotGiven catch (e) {
      trouble = e.text;
    }
    asksNear = false;
    if (!_closed) notifyListeners();
  }

  // --- Films ---

  Future<void> _load(String source, Future<(int, String)?> Function()? print) async {
    opening = true;
    trouble = null;
    opened = null;
    fit = '';
    _print = null;
    _rate = 0;
    _jumped = null;
    _said = false;
    detail = '';
    notifyListeners();
    try {
      await player.open(source);
      _print = await print?.call();
    } on Object {
      trouble = 'This film cannot be played on this device.';
    }
    opening = false;
    notifyListeners();
  }

  /// What the film before was played from is not needed any more.
  Future<void> _closeTorrent() async {
    _own = null;
    _taken?.close();
    _taken = null;
    final old = torrent;
    torrent = null;
    await old?.close();
  }

  Future<String?> _openTorrent(Torrent t) async {
    opening = true;
    trouble = null;
    notifyListeners();
    try {
      await player.stop();
      await _closeTorrent();
      torrent = t;
      final address = (await t.open()).toString();
      _own = (file: null, address: address, size: 0);
      return address;
    } on TorrentTrouble catch (e) {
      if (e.text.isNotEmpty) trouble = e.text;
    } on Object {
      trouble = 'The torrent could not be opened.';
    }
    if (torrent == t) await _closeTorrent();
    opening = false;
    notifyListeners();
    return null;
  }

  /// A film of one's own, for everybody.
  Future<void> offerFile(Picked file) async {
    await _closeTorrent();
    await _load(file.source, () => printOf((from, length) => Device.read(file.source, from, length)));
    if (trouble != null) return;
    _own = (file: file.source, address: null, size: _print?.$1 ?? 0);
    _offer = Film(kind: Source.file, name: file.name, size: _print?.$1 ?? 0, print: _print?.$2 ?? '');
  }

  Future<bool> offerLink(String text) async {
    final magnet = Magnet.read(text);
    if (magnet != null) {
      await offerTorrent(Torrent(magnet, await _folder()));
      return true;
    }
    final link = toShare(text);
    if (link == null) return false;
    final cannot = pageTrouble(link), tube = tubeId(link);
    if (cannot != null) {
      trouble = cannot;
      notifyListeners();
      return true;
    }
    await _closeTorrent();
    await _load(link, null);
    if (trouble != null) return true;
    _offer = tube != null ? Film(kind: Source.web, name: 'YouTube', link: tubeLink(tube)) : Film(kind: Source.web, name: Uri.decodeFull(Uri.parse(link).pathSegments.lastOrNull ?? Uri.parse(link).host), link: link);
    notifyListeners();
    return true;
  }

  Future<Directory> _folder() async => folder == null ? await Device.folder() : await folder!();

  Future<void> offerTorrent(Torrent t) async {
    final source = await _openTorrent(t);
    if (source == null) return;
    await _load(source, null);
    if (trouble == null) _offer = Film(kind: Source.torrent, name: t.part.name, link: t.magnet.linkOf(t.index!, t.part.name));
  }

  Future<void> offerTorrentFile(Uint8List bytes) async {
    final t = Torrent.fromFile(bytes, await _folder());
    if (t != null) return offerTorrent(t);
    trouble = 'This is not a torrent file, or it is damaged.';
    notifyListeners();
  }

  /// The user agreed to open the link or torrent of a friend.
  Future<void> openTheirs() async {
    final f = film;
    if (f == null) return;
    declined = null;
    String? source;
    if (f.kind == Source.torrent) {
      final magnet = Magnet.read(f.link);
      if (magnet == null) return;
      source = await _openTorrent(Torrent(magnet, await _folder()));
    } else if (f.kind == Source.web) {
      if (pageTrouble(f.link) case final cannot?) {
        trouble = cannot;
        notifyListeners();
        return;
      }
      await _closeTorrent();
      source = f.link;
    }
    if (source != null) await _take(f, source, null);
  }

  /// One's own copy of a friend's film.
  Future<void> openCopy(Picked file) async {
    final f = film;
    if (f == null) return;
    declined = null;
    await _closeTorrent();
    await _take(f, file.source, () => printOf((from, length) => Device.read(file.source, from, length)));
    if (trouble == null) _own = (file: file.source, address: null, size: _print?.$1 ?? 0);
  }

  Future<void> _take(Film f, String source, Future<(int, String)?> Function()? print) async {
    await _load(source, print);
    // The others may have gone on to another film meanwhile.
    if (trouble == null && film?.id == f.id) opened = f.id;
    notifyListeners();
  }

  void decline() {
    declined = film?.id;
    notifyListeners();
  }

  // --- Many times a second ---

  void tick() {
    if (_closed) return;
    call?.tick();
    final now = clock(), offer = _offer;
    if (offer != null && player.loaded) {
      _offer = null;
      if (room.offer(offer.withIt(len: player.length ?? 0, name: player.title), (player.time * 1000).round(), true, now)) {
        opened = film!.id;
        fit = 'same';
      }
      notifyListeners();
    }
    if ((player.failed || player.isBlind) && !_said) {
      _said = true;
      trouble = player.failed ? player.trouble : 'The sound plays, but this device cannot show the picture of this film.';
      if (player.failed) _offer = null;
      notifyListeners();
    }
    if (_said && detail != player.detail) {
      detail = player.detail;
      notifyListeners();
    }
    final f = film;
    if (f == null) {
      room.report(now: now);
    } else if (!shares) {
      if (opened != null) {
        // The others go on to another film.
        opened = null;
        if (_offer == null) player.pause();
      }
      room.report(late: true, why: declined == f.id ? 'no' : opening ? 'load' : 'choose', now: now);
    } else {
      if (fit.isEmpty && player.loaded) {
        final byLength = fitByLength(player.length, f.len);
        fit = f.kind == Source.torrent || isTaken || f.print.isNotEmpty && _print?.$2 == f.print ? 'same' : byLength;
      }
      final late = player.failed || !player.loaded || player.waits;
      final why = player.failed ? 'no' : !player.loaded ? 'load' : player.waits ? 'net' : '';
      final got = torrent == null ? -1 : (torrent!.share * 100).floor();
      room.report(film: f.id, fit: fit, late: late, why: why, got: got, pos: (player.time * 1000).round(), now: now);
      final length = player.length;
      if (length != null) room.setLength(length, now);
    }
    _give();
    if (_taken != null) {
      final ways = room.giver()?.$2, text = ways?.map(keyOf).join(' ') ?? _ways;
      if (text != _ways) {
        _ways = text;
        _taken!.setWays(ways!);
      }
    }
    _step();
  }

  /// Brings the player to where the room is.
  void _step() {
    if (_closed || !shares || !player.loaded) return;
    final now = clock(), stand = room.stand, place = stand.place(now) / 1000, runs = stand.runs, end = player.length;
    final over = end != null && place >= end - 0.3 && player.ended;
    var rate = stand.speed;
    if (!player.isFine) {
      if (end != null && !player.waits && !over) _stepCoarse(now, place, runs, end);
    } else if (end != null && !player.waits && !over) {
      final ahead = player.time - place, rested = _jumped == null || now > _jumped! + _rest;
      if (ahead.abs() > (runs ? _far : 0.25) && rested) {
        _jumped = now;
        player.seek(place);
      } else if (runs && ahead.abs() > _close) {
        rate *= 1 - (ahead * 0.25).clamp(-0.05, 0.05);
      }
    }
    if (player.playing != runs && !over) runs ? player.play() : player.pause();
    // On some phones a new speed also starts a film that stands still.
    if (runs && ((rate - _rate).abs() > 0.004 || rate == stand.speed && _rate != rate)) {
      _rate = rate;
      player.setRate(rate);
    }
  }

  void _stepCoarse(int now, double place, bool runs, double end) {
    final ahead = player.time - place, since = _jumped == null ? 1 << 30 : now - _jumped!;
    if (_rev != room.stand.rev) {
      _rev = room.stand.rev;
      _sent = 0;
    }
    if (!runs) {
      // It does not land on the point exactly, so it is sent to a place only once.
      if (ahead.abs() > _farCoarse && _stood != place) {
        _stood = place;
        _jumped = now;
        player.seek(place);
      }
      return;
    }
    _stood = null;
    if (!player.playing) return;
    if (_look && since > 1500) {
      _look = false;
      _lead = (_lead - ahead).clamp(0, 2.5);
    }
    // On a slow line it is not sent again and again.
    final rest = ahead.abs() > 4 ? _rest : _rest << min(_sent, 5);
    if (ahead.abs() > _farCoarse && since > rest) {
      _jumped = now;
      _sent++;
      _look = true;
      player.seek(min(place + _lead * room.stand.speed, end));
    }
  }

  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _timer?.cancel();
    player.removeListener(_step);
    _giver?.close();
    call?.close();
    net.close();
    await _closeTorrent();
    dispose();
  }
}

/// The colour of a person is the same on every device.
int colorOf(String id, int colors) => id.codeUnits.fold(0, (s, b) => s * 31 % 9973 + b) % colors;

/// Reads a room link, or says what is wrong with it.
(Secret?, String?) readLink(String text) {
  try {
    final secret = Secret.read(text);
    return (secret, secret == null ? 'This is not a room link. It begins with watchtogether:' : null);
  } on BadLink catch (e) {
    return (null, e.text);
  }
}
