/// A room: who is in it, how the film stands, and the chat. Packets go in and come out, and the time is given. It
/// keeps to the same rules as `src/together/room.rs` of the Windows program. The reasons are in
/// docs/design/watch-together.md.
library;

import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'cipher.dart';
import 'door.dart';
import 'dht.dart';
import 'keys.dart';
import 'pipe.dart';

const mostPeople = 8, _mostLinks = 24, _silence = 15000, _gone = 20000, _hereEvery = 4000, _trying = 300000;

/// So long a new connection may be without an answer before another way to the same person is tried too.
const _alone = 5000;
const _mostLines = 300, _past = 50, _late = 700, _lead = 150;

/// A text from others, fit to be shown: one line, without signs that turn the direction of what stands around it.
String tidy(String text, int most) {
  final out = StringBuffer();
  var n = 0;
  for (final c in text.runes) {
    if (c == 0x200E || c == 0x200F || c >= 0x202A && c <= 0x202E || c >= 0x2066 && c <= 0x2069 || c == 0xFEFF) continue;
    if (n++ == most) break;
    out.writeCharCode(c < 32 || c >= 127 && c < 160 ? 32 : c);
  }
  return out.toString().trim();
}

final _hexes = RegExp(r'^[0-9a-f]+$');
bool isId(Object? t) => t is String && t.length == 16 && _hexes.hasMatch(t);

String _text(Object? v) => v is String ? v : '';
int? _int(Object? v) => v is int && v.abs() < 1 << 50 ? v : null;
double? _double(Object? v) => v is num && v.isFinite ? v.toDouble() : null;

enum Source { file, web, torrent }

class Film {
  const Film({this.id = '', required this.kind, required this.name, this.len = 0, this.size = 0, this.print = '', this.link = '', this.by = ''});
  final String id, name, print, link, by;
  final Source kind;

  /// In seconds. 0 when it is not known.
  final double len;
  final int size;

  /// An empty name leaves the one that it has.
  Film withIt({String? id, String? by, double? len, String name = ''}) =>
      Film(id: id ?? this.id, kind: kind, name: name.isEmpty ? this.name : name, len: len ?? this.len, size: size, print: print, link: link, by: by ?? this.by);

  Map<String, Object> toJson() => {'id': id, 'kind': kind.name, 'name': name, 'len': len, 'size': size, 'print': print, 'link': link, 'by': by};

  /// `null` when something in it cannot be.
  static Film? read(Object? v) {
    if (v is! Map) return null;
    final kind = Source.values.where((s) => s.name == v['kind']).firstOrNull, len = _double(v['len']), size = _int(v['size']);
    final id = _text(v['id']), print = _text(v['print']), link = _text(v['link']);
    final fits = switch (kind) {
      Source.file => link.isEmpty,
      Source.web => link.startsWith('https://') || link.startsWith('http://'),
      Source.torrent => link.startsWith('magnet:?xt=urn:btih:'),
      null => false,
    };
    final good = fits &&
        id.length == 8 && _hexes.hasMatch(id) && isId(v['by']) &&
        len != null && len >= 0 && len <= 864000 && size != null && size >= 0 &&
        (print.isEmpty || print.length == 32 && _hexes.hasMatch(print)) &&
        link.length <= 8000 && !link.runes.any((c) => c <= 32 || c >= 127 && c < 160);
    return good ? Film(id: id, kind: kind!, name: tidy(_text(v['name']), 200), len: len, size: size, print: print, link: link, by: v['by'] as String) : null;
  }
}

/// How the room stands.
class Stand {
  Stand({this.rev = 0, this.by = '', this.film, this.play = false, this.speed = 1, this.pos = 0, this.at = 0, List<String>? hold, List<String>? skip, this.wait = true, this.what = ''})
      : hold = hold ?? [],
        skip = skip ?? [];
  int rev, pos, at;
  String by, what;
  Film? film;
  bool play, wait;
  double speed;

  /// Those the film waits for, and those it does not wait for.
  List<String> hold, skip;

  bool get runs => play && hold.isEmpty;

  /// The place in the film, in milliseconds.
  int place(int now) {
    final gone = runs ? (max(0, now - at) * speed).truncate() : 0;
    final end = ((film?.len ?? 0) * 1000).truncate();
    return (pos + gone).clamp(0, end > 0 ? end : 1 << 52);
  }

  /// The film has come to its end. Nothing says so to the others, as each device sees it for itself.
  bool isOver(int now) => (film?.len ?? 0) > 1 && place(now) >= (film!.len * 1000).truncate() - 300;

  /// Whether it plays or would, for the buttons. At its end the next press begins it anew.
  bool plays(int now) => play && !isOver(now);

  Stand copy() => Stand(rev: rev, by: by, film: film, play: play, speed: speed, pos: pos, at: at, hold: [...hold], skip: [...skip], wait: wait, what: what);

  Map<String, Object?> toEvent() => {
        'k': 'room', 'n': 0, 'rev': rev, 'by': by, 'film': film?.toJson(), 'play': play, 'speed': speed, 'pos': pos, 'at': at, 'hold': hold, 'skip': skip, 'wait': wait, 'what': what, //
      };
}

/// How somebody stands to the film of the room.
/// Whether somebody can be heard and seen, and wants to see the others.
typedef Talk = ({bool mic, bool cam, bool see});

class Here {
  const Here({this.name = '', this.film = '', this.fit = '', this.late = false, this.why = '', this.got = -1, this.pos = 0, this.give = const [], this.call});
  final String name, film, fit, why;
  final bool late;
  final int got, pos;

  /// Where others in the same home can get the film from this device. Empty when it is not given.
  final List<String> give;

  /// `null` for who has no way to talk, as with an older version.
  final Talk? call;

  Here withCall(Talk? call) => Here(name: name, film: film, fit: fit, late: late, why: why, got: got, pos: pos, give: give, call: call);

  bool sameBesidesPlace(Here o) => (name, film, fit, late, why, got, give.join(' '), call) == (o.name, o.film, o.fit, o.late, o.why, o.got, o.give.join(' '), o.call);
  Map<String, Object> toEvent(String id, int n) => {'k': 'here', 'by': id, 'n': n, 'name': name, 'film': film, 'fit': fit, 'late': late, 'why': why, 'got': got, 'pos': pos, if (give.isNotEmpty) 'give': give, if (call case (:final mic, :final cam, :final see)) 'call': {'mic': mic, 'cam': cam, 'see': see}};
}

class Line {
  Line(this.by, this.n, this.name, this.text, this.at, {this.did = false});
  final String by, name;

  /// What was written, or what somebody did: `play`, `pause`, `jump`, …
  final String text;
  final int n, at;
  final bool did;
  Map<String, Object> toEvent() => {'k': 'chat', 'by': by, 'n': n, 'name': name, 'text': text, 'at': at};
}

typedef Person = ({String id, Here here, bool me, int? trip});

class _Known {
  _Known(this.here, this.n, this.seen);
  final Here here;
  final int n, seen;
}

/// How often something may happen: so many at once, and then so many a second.
class _Budget {
  _Budget(this.most, this.each) : _left = most;
  final double most, each;
  double _left;
  int _at = 0;
  bool take(int now) {
    _left = min(most, _left + max(0, now - _at) / 1000 * each);
    _at = now;
    if (_left < 1) return false;
    _left--;
    return true;
  }
}

/// A connection to one person, or the try to make one.
class _Link {
  _Link(this.to, this.begun) : private = randomBytes(32), heard = begun, since = begun {
    public = publicOf(private!);
  }
  At to;
  Uint8List? private, other;
  late final Uint8List public;
  Seal? seal;
  String mark = '', member = '';
  bool live = false;
  final int begun;
  int heard, pings = 0;

  /// When it came alive.
  int since;
  int? said, pinged;
  final pipe = Pipe();

  /// How long the answers took, and how far the other clock was ahead.
  final clocks = <(int, int)>[];
  final held = <Object?>[];
  final budget = _Budget(600, 300);
  int past = _past;

  int get ahead => clocks.isEmpty ? 0 : clocks.reduce((a, b) => b.$1 < a.$1 ? b : a).$2;
  void send(Map<String, Object?> message) => pipe.send(utf8.encode(jsonEncode(message)));
  void sendLoose(Map<String, Object?> message) => pipe.sendLoose(utf8.encode(jsonEncode(message)));
}

final _zeros = Uint8List(32);

class Room {
  Room(this.secret, String name, {this.local = false}) : _hellos = Hellos(secret), here = Here(name: tidy(name, 40));
  final Secret secret;

  /// Tests stay on this device.
  final bool local;
  final Hellos _hellos;

  /// Whether others at home can find the room, and who of them wants to come in.
  final door = Door();

  /// Where this device is in the networks that it is part of.
  List<At> own = const [];

  /// What is sent to friends.
  String get link => secret.linkAt(own);
  final Uint8List _member = randomBytes(8);
  late final String me = hex(_member);
  var _links = <_Link>[];
  final _people = <String, _Known>{};
  final _left = <String, int>{};
  var stand = Stand();
  Here here;
  (int, Here)? _told;
  int? _lateSince;
  var _wasReady = '';

  /// What was done here last, and when: `play`, `jump`, `speed`, or the person who is waited for.
  (int, String)? _acted;
  final lines = <Line>[];
  final _writers = <String, _Budget>{};
  final _strangers = _Budget(400, 100);
  int _n = 0;
  var _out = <Packet>[];

  /// Grows with everything the user can see.
  int changes = 0;
  bool otherVersion = false, full = false;
  bool _met = false;

  // --- What the user does ---

  void _change(int now, String what, void Function(Stand s) act) {
    if (what == 'play' || what == 'pause') _acted = (now, 'play');
    if (what == 'jump' || what == 'speed') _acted = (now, what);
    if (what == 'film') _acted = null;
    final s = stand.copy(), ran = stand.runs;
    s.pos = stand.place(now);
    s.at = now;
    act(s);
    if (s.runs && !ran) s.at += _lead;
    s.rev++;
    s.by = me;
    s.what = what;
    stand = s;
    _note(now, me, what);
    _say(stand.toEvent());
  }

  /// Everybody is asked to open this film.
  bool offer(Film film, int place, bool play, int now) {
    final own = Film.read(film.withIt(id: hex(randomBytes(4)), by: me).toJson());
    if (own == null) return false;
    _wasReady = own.id;
    _change(now, 'film', (s) {
      s.film = own;
      s.pos = max(0, place);
      s.play = play;
      s.speed = 1;
      s.hold = s.wait ? _people.keys.toList() : [];
      s.skip = [];
    });
    return true;
  }

  /// The length of a film is known only after it was opened.
  void setLength(double len, int now) {
    final film = stand.film;
    if (film != null && film.by == me && len.isFinite && len > 0 && (film.len - len).abs() > 0.5) {
      _change(now, 'length', (s) => s.film = film.withIt(len: min(len, 864000)));
    }
  }

  void play(bool on, int now) {
    if (on && stand.isOver(now)) {
      _change(now, 'jump', (s) {
        s.pos = 0;
        s.play = true;
      });
    } else if (stand.play != on) {
      _change(now, on ? 'play' : 'pause', (s) => s.play = on);
    }
  }

  void jump(int place, int now) => _change(now, 'jump', (s) => s.pos = max(0, place));

  void setSpeed(double speed, int now) {
    if ((stand.speed - speed).abs() > 0.001) _change(now, 'speed', (s) => s.speed = speed.clamp(0.25, 4));
  }

  void setWait(bool on, int now) => _change(now, on ? 'wait' : 'nowait', (s) {
        s.wait = on;
        s.skip = [];
        if (!on) s.hold = [];
      });

  /// The film goes on, and these catch up when they can.
  void goOnWithout(int now) => _change(now, 'go', (s) {
        s.skip = [...s.skip, ...s.hold].take(mostPeople * 2).toList();
        s.hold = [];
      });

  void write(String text, int now) {
    final short = tidy(text, 1000);
    if (short.isEmpty) return;
    final line = Line(me, ++_n, here.name, short, now);
    _say(line.toEvent());
    _keep(line);
  }

  /// How this device stands to the film. Called often.
  void report({String film = '', String fit = '', bool late = false, String why = '', int got = -1, int pos = 0, required int now}) {
    here = Here(name: here.name, film: film, fit: fit, late: late, why: why, got: got, pos: pos, give: here.film == film ? here.give : const [], call: here.call);
    final f = stand.film;
    if (f == null) return;
    final held = stand.hold.contains(me), skipped = stand.skip.contains(me);
    if (!late) {
      _lateSince = null;
      _wasReady = film;
      if (held || skipped) {
        _change(now, 'ready', (s) {
          s.hold.remove(me);
          s.skip.remove(me);
        });
      }
      return;
    }
    final since = _lateSince ??= now;
    if (f.id == film && f.id == _wasReady && stand.play && stand.wait && !held && !skipped && now >= since + _late) {
      _change(now, 'hold', (s) => s.hold.add(me));
    }
  }

  /// Who gives the film of the room to this device, and where. Only somebody in the same home does. Who chose it goes
  /// first.
  (String, List<At>)? giver() {
    final film = stand.film;
    if (film == null) return null;
    final givers = [for (final p in _people.entries) if (p.value.here.film == film.id && p.value.here.give.isNotEmpty) p.key];
    for (final id in [...givers.where((id) => id == film.by), ...givers]) {
      if (_waysTo(id) case final ways?) return (id, ways);
    }
    return null;
  }

  bool _isAtHome(InternetAddress ip) => isHome(ip) || local && ip.isLoopback;

  /// Where somebody in the same home gives a film. `null` when they are elsewhere, as far as can be seen.
  List<At>? _waysTo(String id) {
    final named = _people[id]!.here.give.map(readAt).nonNulls.toList();
    if (named.isEmpty) return null;
    String net(At a) => a.ip.rawAddress.take(3).join('.');
    final direct = _links.where((l) => l.live && l.member == id && _isAtHome(l.to.ip)).firstOrNull;
    final near = [if (direct != null) (ip: direct.to.ip, port: named.first.port), ...named.where((a) => own.any((o) => net(o) == net(a)))];
    return near.isEmpty ? null : {for (final a in [...near, ...named]) keyOf(a): a}.values.toList();
  }

  /// Whether somebody is in the same home, who could give or get the film there.
  bool isNear(String id) => _links.any((l) => l.live && l.member == id && _isAtHome(l.to.ip));

  /// From now on this device gives the film at this port, or not any more.
  void giveAt(int? port) {
    final ips = {for (final a in own) a.ip, if (local) InternetAddress.loopbackIPv4};
    here = Here(
      name: here.name, film: here.film, fit: here.fit, late: here.late, why: here.why, got: here.got, pos: here.pos, //
      give: port == null ? const [] : [for (final ip in ips.take(6)) keyOf((ip: ip, port: port))],
      call: here.call,
    );
  }

  // --- Voices and cameras ---

  /// Hears what comes of them, and from whom.
  void Function(String id, Uint8List piece)? onMedia;

  /// Those who look at the camera of this device.
  List<String> get watchers => [for (final p in _people.entries) if ((p.value.here.call?.see ?? false) && _links.any((l) => l.live && l.member == p.key)) p.key];

  /// Sends pieces to everybody who can hear them, or see them when it is a picture.
  void sendMedia(List<Uint8List> pieces, {required bool picture}) {
    for (final link in _links.where((l) => l.live)) {
      final call = _people[link.member]?.here.call;
      if (call != null && (call.see || !picture)) pieces.forEach(link.pipe.sendMedia);
    }
  }

  /// The same to one of them.
  void sendMediaTo(String id, Uint8List piece) => _links.where((l) => l.live && l.member == id).firstOrNull?.pipe.sendMedia(piece);

  /// Says goodbye. What is given goes out at once.
  List<Packet> leave() {
    _say({'k': 'left', 'by': me, 'n': ++_n});
    final out = _out;
    _out = [];
    for (final link in _links.where((l) => l.live)) {
      const bye = {'t': 'bye', 'why': 'left'};
      link
        ..send(bye)
        ..sendLoose(bye);
      out.addAll([for (final p in link.pipe.give(1 << 50)) (link.to, link.seal!.close(p))]);
    }
    _links = [];
    return out;
  }

  // --- What the user sees ---

  List<Person> get people => [
        (id: me, here: here, me: true, trip: null),
        for (final p in _people.entries.toList()..sort((a, b) => a.key.compareTo(b.key))) (id: p.key, here: p.value.here, me: false, trip: _trip(p.key)),
      ];

  int? _trip(String id) => _links.where((l) => l.live && l.member == id).map((l) => l.pipe.trip).fold<int?>(null, (a, b) => a == null ? b : min(a, b));
  bool get isAlone => _people.isEmpty;
  bool get isLinked => _links.any((l) => l.live);
  int get connections => _links.length;

  /// As if the first person who is connected had said this. For tests.
  void debugEvent(Object? e, int now) => _event(_links.firstWhere((l) => l.live), e, now);

  String nameOf(String id) => id == me ? here.name : _people[id]?.here.name ?? lines.reversed.where((l) => l.by == id).firstOrNull?.name ?? '';

  void _keep(Line line) {
    var i = lines.length;
    while (i > 0 && lines[i - 1].at > line.at) {
      i--;
    }
    lines.insert(i, line);
    if (lines.length > _mostLines) lines.removeAt(0);
    changes++;
  }

  /// What somebody did stands between the lines of the chat.
  void _note(int now, String by, String what) {
    changes++;
    if (!const {'play', 'pause', 'jump', 'speed', 'film', 'go', 'came', 'left'}.contains(what)) return;
    final last = lines.lastOrNull;
    if (last != null && last.did && last.by == by && last.text == what && now < last.at + 4000) return;
    _keep(Line(by, 0, nameOf(by), what, now, did: true));
  }

  // --- To the others ---

  void _say(Map<String, Object?> event, {_Link? but}) {
    for (final l in _links.where((l) => l.live && l != but)) {
      l.send({'t': 'say', 'e': event});
    }
  }

  // --- The network ---

  /// Tries to reach somebody at an address.
  void tryAt(At at, int now) {
    final good = overInternet && isPublic(at) || isPrivate(at.ip) && at.port >= 1024 || local && at.ip.isLoopback;
    if (good) _reach(at, now);
  }

  /// The same for an address that is known to be good.
  void _reach(At at, int now) {
    if (at.port < 1024 || _links.any((l) => keyOf(l.to) == keyOf(at))) return;
    if (_links.length >= _mostLinks) {
      final old = _links.where((l) => !l.live).fold<_Link?>(null, (a, b) => a == null || b.begun < a.begun ? b : a);
      if (old == null) return;
      _links.remove(old);
    }
    _links.add(_Link(at, now));
  }

  /// "Is somebody there?", for the local network.
  Uint8List knock() => _hellos.write((member: _member, key: _zeros, echo: _zeros));

  void hear(At from, Uint8List packet, int now) {
    if (packet.isEmpty || !overInternet && isPublic((ip: from.ip, port: 1024))) return;
    if (isForDoor(packet)) {
      if (_strangers.take(now)) _out.addAll(answersTo(door, from, packet, now, name: here.name, people: _people.length + 1, secret: secret, local: local, onNews: () => changes++));
      return;
    }
    if (packet[0] == helloKind) {
      if (!_strangers.take(now)) return;
      final hello = _hellos.read(packet, otherVersion: () => otherVersion = true);
      if (hello != null) _hearHello(from, hello, now);
      return;
    }
    if (packet.length < 5) return;
    final link = _links.where((l) => l.seal != null && same(l.seal!.backTag, packet.sublist(1, 5))).firstOrNull;
    if (link == null || !link.budget.take(now)) return;
    final inside = link.seal!.open(packet);
    if (inside == null) return;
    // The other may have a new address, as when a phone leaves the Wi-Fi.
    link.to = from;
    link.heard = now;
    if (!link.live && !_comeAlive(link, now)) return;
    final List<Uint8List> messages;
    try {
      messages = link.pipe.take(inside);
    } on Foul {
      _links.remove(link);
      return;
    }
    if (link.pipe.came.isNotEmpty) {
      final came = link.pipe.came;
      link.pipe.came = [];
      for (final m in came) {
        onMedia?.call(link.member, m);
      }
    }
    for (final m in messages) {
      if (!_links.contains(link)) return;
      try {
        final message = jsonDecode(utf8.decode(m));
        if (message is Map<String, Object?>) _take(link, message, now);
      } on FormatException {
        // Not one of ours.
      }
    }
  }

  void _hearHello(At from, Hello hello, int now) {
    final member = hex(hello.member);
    if (member == me) return;
    final known = _links.any((l) => l.live && l.member == member && now < l.heard + _silence);
    if (same(hello.key, _zeros)) {
      // Only someone with the link can knock.
      if (!known) {
        _reach(from, now);
        _links.where((l) => l.member.isEmpty && keyOf(l.to) == keyOf(from)).firstOrNull?.member = member;
      }
      return;
    }
    var link = _links.where((l) => l.other != null && same(l.other!, hello.key)).firstOrNull ?? _links.where((l) => keyOf(l.to) == keyOf(from)).firstOrNull;
    if (link == null) {
      if (known || _links.where((l) => l.other != null).length >= _mostLinks) return;
      _links.add(link = _Link(from, now));
    }
    final other = link.other;
    if (other == null) {
      final seal = _hellos.agree(link.private!, link.public, hello.key);
      link.private = null;
      if (seal == null) {
        _links.remove(link);
        return;
      }
      link
        ..seal = seal
        ..mark = seal.mark
        ..other = hello.key
        ..member = member
        ..send({'t': 'hi', 'v': 1, 'app': Platform.operatingSystem});
    } else if (same(other, hello.key)) {
      if (!link.live) link.to = from;
    } else {
      // Perhaps an old packet, sent again by someone else. Or the other began anew, and so does this side.
      if (!link.live && now >= link.begun + 2000) _links[_links.indexOf(link)] = _Link(from, now);
      return;
    }
    if (!same(hello.echo, link.public) && (link.said == null || now >= link.said! + 300)) link.said = null;
  }

  void _close(_Link link, String why, int now) {
    link.sendLoose({'t': 'bye', 'why': why});
    _out.addAll([for (final p in link.pipe.give(now)) (link.to, link.seal!.close(p))]);
    _links.remove(link);
  }

  /// The first packet that opens proves that the other is there. False when the link is dropped.
  bool _comeAlive(_Link link, int now) {
    // Two ways to the same person: both sides keep the one with the smaller mark.
    final twin = _links.where((l) => l.live && l.member == link.member).firstOrNull;
    if (twin != null) {
      final drop = twin.mark.compareTo(link.mark) < 0 ? link : twin;
      _close(drop, 'twice', now);
      if (drop == link) return false;
    } else if (_links.where((l) => l.live).length >= mostPeople - 1) {
      _close(link, 'full', now);
      return false;
    }
    final peers = [for (final l in _links.where((l) => l.live)) keyOf(l.to)];
    for (final l in _links.where((l) => l.live)) {
      l.send({'t': 'peers', 'list': [keyOf(link.to)]});
    }
    link
      ..live = true
      ..since = now;
    if (peers.isNotEmpty) link.send({'t': 'peers', 'list': peers});
    final written = lines.where((l) => !l.did).toList();
    for (final e in [
      here.toEvent(me, ++_n),
      for (final p in _people.entries) p.value.here.toEvent(p.key, p.value.n),
      if (stand.rev > 0) stand.toEvent(),
      for (final l in written.skip(max(0, written.length - _past))) l.toEvent(),
    ]) {
      link.send({'t': 'say', 'e': e});
    }
    changes++;
    return true;
  }

  void _take(_Link link, Map<String, Object?> message, int now) {
    switch (message['t']) {
      case 'ping':
        if (_int(message['a']) case final int a) link.sendLoose({'t': 'pong', 'a': a, 'b': now});
      case 'pong':
        final a = _int(message['a']), b = _int(message['b']);
        if (a == null || b == null || now - a < 0 || now - a >= 10000) return;
        link.clocks.add((now - a, b - (a + now) ~/ 2));
        if (link.clocks.length > 8) link.clocks.removeAt(0);
        link.pipe.trip = max(1, link.clocks.map((c) => c.$1).reduce(min));
        final held = [...link.held];
        link.held.clear();
        for (final e in held) {
          if (_links.contains(link)) _event(link, e, now);
        }
      case 'say':
        if (link.clocks.isNotEmpty) {
          _event(link, message['e'], now);
        } else if (link.held.length < 100) {
          link.held.add(message['e']);
        }
      case 'peers':
        if (message['list'] case final List list) {
          for (final at in list.whereType<String>().take(30).map(readAt).nonNulls) {
            tryAt(at, now);
          }
        }
      case 'bye':
        _links.remove(link);
        if (message['why'] == 'left') {
          _goes(link.member, now);
          // The others may only have heard of this person from here.
          _say({'k': 'left', 'by': link.member, 'n': 0});
        } else if (message['why'] == 'full') {
          full = true;
        }
    }
  }

  /// Somebody leaves, and does not come back under this number.
  void _goes(String id, int now) {
    if (_people.containsKey(id)) {
      _note(now, id, 'left');
      _people.remove(id);
    }
    _left[id] = now;
    _links.removeWhere((l) => l.member == id);
  }

  /// Something that somebody did, perhaps told by another. New ones go on to everybody.
  void _event(_Link link, Object? e, int now) {
    if (e is! Map || !isId(e['by'])) return;
    final by = e['by'] as String, k = e['k'], n = _int(e['n']) ?? 0;
    if (by == me && k != 'room' || _left.containsKey(by) && k != 'chat' && k != 'room') return;
    switch (k) {
      case 'here':
        final now_ = Here(
          name: tidy(_text(e['name']), 40), film: tidy(_text(e['film']), 16), fit: tidy(_text(e['fit']), 16), late: e['late'] == true, //
          why: tidy(_text(e['why']), 16), got: (_int(e['got']) ?? -1).clamp(-1, 100), pos: _int(e['pos']) ?? 0, //
          give: [
            if (e['give'] case final List<Object?> give)
              for (final g in give.whereType<String>().take(16))
                if (readAt(g) case final at? when at.port >= 1024 && _isAtHome(at.ip)) keyOf(at),
          ].take(6).toList(),
          call: switch (e['call']) {
            final Map<String, Object?> c => (mic: c['mic'] == true, cam: c['cam'] == true, see: c['see'] == true),
            _ => null,
          },
        );
        final before = _people[by];
        if (before != null ? n <= before.n : _people.length >= mostPeople) return;
        _people[by] = _Known(now_, n, now);
        if (before == null) {
          _note(now, by, 'came');
          // The first friend is who the film was opened for.
          final first = !_met;
          _met = true;
          if (first && stand.film?.by == me && stand.wait) {
            _acted = (now, by);
            _change(now, 'hold', (s) => s.hold.add(by));
          }
        }
        if (before == null || !before.here.sameBesidesPlace(now_)) changes++;
        _say(now_.toEvent(by, n), but: link);
      case 'chat':
        final sent = _int(e['at']);
        if (n <= 0 || sent == null || lines.any((l) => !l.did && l.by == by && l.n == n)) return;
        if (!_writers.putIfAbsent(by, () => _Budget(5, 1)).take(now)) {
          // Old lines come many at once, when somebody joins.
          if (link.past == 0) return;
          link.past--;
        }
        final text = tidy(_text(e['text']), 1000);
        if (text.isEmpty || _writers.length > 64) return;
        final line = Line(by, n, tidy(_text(e['name']), 40), text, (sent - link.ahead).clamp(now - 86400000, now));
        _say(line.toEvent(), but: link);
        _keep(line);
      case 'left':
        _goes(by, now);
        _say({'k': 'left', 'by': by, 'n': n});
      case 'room':
        _hearStand(link, by, e, now);
    }
  }

  void _hearStand(_Link link, String by, Map e, int now) {
    final rev = _int(e['rev']), pos = _int(e['pos']), at = _int(e['at']), speed = _double(e['speed']);
    final hold = e['hold'], skip = e['skip'];
    if (rev == null || pos == null || at == null || speed == null || hold is! List || skip is! List) return;
    final newer = rev > stand.rev || rev == stand.rev && by.compareTo(stand.by) > 0;
    if (!newer || rev > stand.rev + 10000) return;
    final film = Film.read(e['film']), own = at - link.ahead;
    if (e['film'] != null && film == null || pos < 0 || pos > 864000000 || own > now + 5000 || own < now - 864000000) return;
    if (hold.length > 16 || skip.length > 16 || !hold.every(isId) || !skip.every(isId)) return;
    final what = tidy(_text(e['what']), 16);
    // Who joins hears how it stands, and that is no news.
    final news = stand.rev > 0 || what == 'film', before = stand;
    stand = Stand(
      rev: rev, by: by, film: film, play: e['play'] == true, speed: speed.clamp(0.25, 4), pos: pos, at: own, //
      hold: hold.cast<String>().toList(), skip: skip.cast<String>().toList(), wait: e['wait'] != false, what: what,
    );
    if (news && by != me) _note(now, by, what);
    changes++;
    _say(stand.toEvent(), but: link);
    _keepWhatWasDone(before, now);
  }

  /// What a device does by itself, such as waiting, must not undo what the user here did in the same moment.
  void _keepWhatWasDone(Stand before, int now) {
    final acted = _acted;
    if (acted == null || now >= acted.$1 + 2000 || !const {'hold', 'ready', 'length'}.contains(stand.what) || before.film?.id != stand.film?.id) return;
    final what = acted.$2, place = before.place(now);
    if (what == 'play' && stand.play != before.play) {
      _change(now, before.play ? 'play' : 'pause', (s) => s.play = before.play);
    } else if (what == 'jump' && (stand.place(now) - place).abs() > 1500) {
      _change(now, 'jump', (s) => s.pos = place);
    } else if (what == 'speed' && stand.speed != before.speed) {
      _change(now, 'speed', (s) => s.speed = before.speed);
    } else if (isId(what) && stand.by != what && before.hold.contains(what) && !stand.hold.contains(what)) {
      _change(now, 'hold', (s) => s.hold.add(what));
    }
  }

  /// Everything that time brings, and the packets that are to go out.
  List<Packet> tick(int now) {
    if (door.tick(now)) changes++;
    final lost = _links.where((l) => l.live && now >= l.heard + _silence).toList();
    if (lost.isNotEmpty) changes++;
    _links.removeWhere((l) => lost.contains(l) || !l.live && now >= l.begun + _trying);
    for (final l in lost) {
      tryAt(l.to, now);
    }
    for (final id in [for (final p in _people.entries) if (now >= p.value.seen + _gone) p.key]) {
      _note(now, id, 'left');
      _people.remove(id);
    }
    _left.removeWhere((_, at) => now >= at + 60000);

    // Nobody waits for someone who is gone.
    bool there(String id) => id == me || _people.containsKey(id);
    if (stand.hold.any((h) => !there(h)) && (_people.keys.every((p) => p.compareTo(me) > 0) || now >= stand.at + 2000)) {
      _change(now, 'ready', (s) => s.hold.retainWhere(there));
    }

    // The others hear at once what they see, and the rest now and then.
    final told = _told;
    if (told == null || now >= told.$1 + _hereEvery || !here.sameBesidesPlace(told.$2) && now >= told.$1 + 300) {
      _told = (now, here);
      _say(here.toEvent(me, ++_n));
    }

    // While one way to somebody works, the others are quiet. A phone that is imitated on a computer hears only
    // the one that it spoke to last, so speaking to both would make it deaf.
    final near = {
      for (final l in _links)
        if (l.live && now < l.heard + _alone && (l.clocks.isNotEmpty || now < l.since + _alone)) l.member,
    };
    final out = _out;
    _out = [];
    for (final link in _links) {
      if (!link.live && near.contains(link.member)) continue;
      final every = now < link.begun + 30000 ? 1000 : 10000;
      if (link.said == null || !link.live && now >= link.said! + every) {
        link.said = now;
        out.add((link.to, _hellos.write((member: _member, key: link.public, echo: link.other ?? _zeros))));
      }
      final seal = link.seal;
      if (seal == null) continue;
      if (link.pinged == null || now >= link.pinged! + (link.pings < 5 ? 200 : 2000)) {
        link.pinged = now;
        link.pings++;
        link.sendLoose({'t': 'ping', 'a': now});
      }
      out.addAll([for (final p in link.pipe.give(now)) (link.to, seal.close(p))]);
    }
    return out;
  }
}
