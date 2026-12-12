/// The talk of a room: everybody can turn on their microphone and camera. Both are off at first, and nobody is asked to
/// pick up. The same rules as `src/together/call/` of the Windows program. The system does the packing.
library;

import 'dart:async';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'net.dart' show clock;
import 'room.dart';
import 'wire.dart';

/// Louder than this somebody speaks.
const _speaks = 0.012;

/// A camera that sends nothing for so long is shown no more.
const _still = 5000;

/// What is known of somebody's voice and camera.
class Seen {
  int? texture;

  /// Of the picture, which stands upright.
  Size size = const Size(16, 9);
  bool muted = false;
  int _spoke = -1 << 40, _came = -1 << 40;
  bool _told = false;

  bool get speaks => !muted && clock() < _spoke + 400;
  bool get hasPicture => texture != null && clock() < _came + _still;
}

/// The part that the system does.
abstract class Machine {
  void Function(String what, Map<Object?, Object?> more)? onNews;

  /// What the microphone or the camera gave, packed.
  void Function(int what, int turn, Uint8List bytes)? onPacked;

  /// Turns `mic` or `cam` on or off. False when the user does not allow it.
  Future<bool> turn(String what, bool on, {bool madeUp = false});

  /// Something to hear or to see. Without bytes a sound got lost.
  void take(int what, int turn, int who, Uint8List bytes);
  void tell(String what, Map<String, Object> more);
}

class AndroidMachine extends Machine {
  AndroidMachine() {
    _way.setMethodCallHandler((call) async => onNews?.call(call.method, call.arguments as Map<Object?, Object?>));
    _media.setMessageHandler((message) async {
      if (message != null && message.lengthInBytes > 4) onPacked?.call(message.getUint8(0), message.getUint8(1), Uint8List.sublistView(message, 4));
      return ByteData(0);
    });
  }
  static const _way = MethodChannel('watch_together/talk'), _media = BasicMessageChannel<ByteData>('watch_together/media', BinaryCodec());

  @override
  Future<bool> turn(String what, bool on, {bool madeUp = false}) async => await _way.invokeMethod<String>(what, {'on': on, 'made_up': madeUp}) == '';

  @override
  void take(int what, int turn, int who, Uint8List bytes) {
    final message = Uint8List(4 + bytes.length)..setAll(4, bytes);
    ByteData.sublistView(message)
      ..setUint8(0, what)
      ..setUint8(1, turn)
      ..setUint16(2, who);
    unawaited(_media.send(ByteData.sublistView(message)));
  }

  @override
  void tell(String what, Map<String, Object> more) => unawaited(_way.invokeMethod<void>(what, more));
}

class _Ear {
  _Ear(this.number);
  final int number;
  final sounds = Joiner(), pictures = Joiner();
  int asked = -1 << 40;
}

class Call extends ChangeNotifier {
  Call(this.room, this._machine) {
    _machine
      ..onNews = _news
      ..onPacked = _packed;
    room.onMedia = _take;
    _tell();
  }

  /// `null` where this app has no way to talk yet.
  static Call? of(Room room) => Platform.isAndroid ? Call(room, AndroidMachine()) : null;

  final Room room;
  final Machine _machine;
  final _ears = <String, _Ear>{};
  final _seen = <String, Seen>{};
  int _numbered = 0, _sounds = 0, _pictures = 0, _bits = -1;
  final int _begin = clock();
  var _watched = <String>[];
  bool mic = false, cam = false, sees = true, _closed = false;

  /// Why the microphone or the camera does not work.
  String? trouble;

  Seen seen(String id) => _seen.putIfAbsent(id, Seen.new);

  /// The others hear how it stands.
  void _tell() => room.here = room.here.withCall((mic: mic, cam: cam, see: sees));

  Future<void> setMic(bool on, {bool madeUp = false}) async {
    trouble = null;
    final may = await _machine.turn('mic', on, madeUp: madeUp);
    if (_closed) return;
    mic = on && may;
    if (on && !may) trouble = 'The microphone is not allowed. You can allow it in the settings of the phone, under this app.';
    _tell();
    notifyListeners();
  }

  Future<void> setCam(bool on, {bool madeUp = false}) async {
    trouble = null;
    _bits = -1;
    _watched = [];
    final may = await _machine.turn('cam', on, madeUp: madeUp);
    if (_closed) return;
    cam = on && may;
    if (!cam) seen(room.me).texture = null;
    if (on && !may) trouble = 'The camera is not allowed. You can allow it in the settings of the phone, under this app.';
    _tell();
    notifyListeners();
  }

  void setSees(bool on) {
    sees = on;
    _tell();
    notifyListeners();
  }

  void mute(String id, bool on) {
    seen(id).muted = on;
    _machine.tell('mute', {'who': _earOf(id).number, 'on': on});
    notifyListeners();
  }

  void clearTrouble() {
    trouble = null;
    notifyListeners();
  }

  /// When the app is not in sight, nobody is heard or seen without knowing.
  void sleep() {
    if (mic) unawaited(setMic(false));
    if (cam) unawaited(setCam(false));
  }

  /// Who has a tile: everybody with a camera or an open microphone, and oneself last.
  List<Person> get faces {
    if (!sees) return const [];
    final all = [for (final p in room.people) if (p.here.call case final c? when c.mic || c.cam) p];
    return [...all.where((p) => !p.me), ...all.where((p) => p.me)];
  }

  // --- To the others ---

  void _packed(int what, int turn, Uint8List bytes) {
    final isSound = what == sound;
    if (_closed || !(isSound ? mic : cam)) return;
    final bit = Bit(what: what, codec: isSound ? aac : h264, turn: turn, number: isSound ? _sounds++ : _pictures++, time: clock() - _begin, bytes: bytes);
    room.sendMedia(split(bit), picture: !isSound);
  }

  /// All cameras together have to fit through a home connection.
  static int bitsFor(int watchers) => switch (watchers) {
        0 => 0,
        <= 2 => 420000,
        <= 4 => 260000,
        _ => 160000,
      };

  /// Many times a second.
  void tick() {
    if (_closed) return;
    if (cam) {
      final now = room.watchers, bits = bitsFor(now.length), isNew = now.any((w) => !_watched.contains(w));
      if (bits != _bits || isNew) _machine.tell('send', {'bits': bits, 'key': isNew});
      _bits = bits;
      _watched = now;
    }
    final here = {for (final p in room.people) p.id};
    for (final id in _ears.keys.where((id) => !here.contains(id)).toList()) {
      _machine.tell('forget', {'who': _ears.remove(id)!.number});
      _seen.remove(id);
    }
  }

  // --- From the others ---

  _Ear _earOf(String id) => _ears.putIfAbsent(id, () => _Ear(++_numbered));

  void _take(String id, Uint8List piece) {
    if (_closed || piece.isEmpty) return;
    final what = piece[0];
    if (what == askForKey) {
      if (cam) _machine.tell('send', {'bits': max(0, _bits), 'key': true});
      return;
    }
    if (!_ears.containsKey(id) && !room.people.any((p) => p.id == id)) return;
    final ear = _earOf(id);
    if (what == sound) {
      for (final out in ear.sounds.take(piece)) {
        switch (out) {
          case Whole(:final bit) when bit.codec == aac:
            _machine.take(sound, 0, ear.number, bit.bytes);
          case Lost(:final count):
            for (var i = 0; i < min(count, 8); i++) {
              _machine.take(sound, 0, ear.number, Uint8List(0));
            }
          default:
        }
      }
    } else if (sees) {
      for (final out in ear.pictures.take(piece)) {
        switch (out) {
          case Whole(:final bit) when bit.codec == h264:
            seen(id)._came = clock();
            _machine.take(bit.what, bit.turn, ear.number, bit.bytes);
          case Ask():
            _ask(id, ear);
          default:
        }
      }
    }
  }

  void _ask(String id, _Ear ear) {
    final now = clock();
    if (now < ear.asked + 700) return;
    ear.asked = now;
    room.sendMediaTo(id, Uint8List.fromList([askForKey]));
  }

  String? _idOf(Object? number) => number == 0 ? room.me : _ears.entries.where((e) => e.value.number == number).firstOrNull?.key;

  void _news(String what, Map<Object?, Object?> more) {
    if (_closed) return;
    if (what == 'off') {
      more['what'] == 'mic' ? unawaited(setMic(false).then((_) => _fail(more))) : unawaited(setCam(false).then((_) => _fail(more)));
      return;
    }
    final id = _idOf(more['who']);
    if (id == null) return;
    final s = seen(id);
    switch (what) {
      case 'loud':
        if ((more['loud']! as num) > _speaks) s._spoke = clock();
        if (s.speaks != s._told) {
          s._told = s.speaks;
          notifyListeners();
        }
      case 'face':
        s
          ..texture = more['texture']! as int
          ..size = Size((more['width']! as int).toDouble(), (more['height']! as int).toDouble())
          .._came = id == room.me ? 1 << 50 : clock();
        notifyListeners();
      case 'ask':
        _ask(id, _earOf(id));
    }
  }

  void _fail(Map<Object?, Object?> more) {
    trouble = more['why'] as String?;
    if (!_closed) notifyListeners();
  }

  void close() {
    if (_closed) return;
    _closed = true;
    room.onMedia = null;
    room.here = room.here.withCall(null);
    _machine
      ..onNews = null
      ..onPacked = null
      ..tell('end', const {});
    dispose();
  }
}
