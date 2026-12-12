/// The film on the screen. The real one is written for each system, in android/, ios/ and macos/.
library;

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../room/keys.dart';
import '../room/net.dart' show clock;

/// What the part that keeps in step needs of a player.
abstract class FilmPlayer extends ChangeNotifier {
  bool get loaded;
  bool get playing;

  /// It should play, but waits for what comes over the network.
  bool get waits;
  bool get ended;
  bool get failed;

  /// In seconds.
  double get time;
  double? get length;
  Future<void> open(String source);
  void play();
  void pause();
  void seek(double seconds);
  void setRate(double rate);
  Future<void> stop();

  /// It can go a little faster or slower to get back in step. Otherwise it jumps.
  bool get isFine => true;

  /// It loads only while it is on the screen.
  bool get mustBeSeen => false;

  /// What the film calls itself, when the player knows it.
  String get title => '';

  /// What to say when it [failed].
  String get trouble => 'This film cannot be played on this device.';

  /// The film runs, but no picture of it comes.
  bool get isBlind => false;

  /// What is in the film and what the device makes of it, in the words of its system.
  String get detail => '';

  /// Somebody played or paused the film in the player itself.
  void Function(bool play)? onUser;
}

typedef Picked = ({String source, String name});

const _way = MethodChannel('watch_together/film');

/// What this device does besides playing.
abstract final class Device {
  /// Lets the user choose a film or a torrent file. It stays where it is and is not copied.
  static Future<Picked?> pick({bool torrent = false}) async {
    final got = await _way.invokeMapMethod<String, Object?>('pick', {'torrent': torrent});
    return got == null ? null : (source: got['source']! as String, name: got['name'] as String? ?? '');
  }

  /// A piece of a file that was chosen, and the size of all of it.
  static Future<(Uint8List, int)?> read(String source, int from, int length) async {
    final got = await _way.invokeMapMethod<String, Object?>('read', {'source': source, 'from': from, 'length': length});
    return got == null ? null : (got['bytes']! as Uint8List, got['size']! as int);
  }

  /// A folder for what comes over the network. The system may empty it.
  static Future<Directory> folder() async => Directory((await _way.invokeMethod<String>('folder'))!);
  static Future<void> share(String text) => _way.invokeMethod('share', {'text': text});

  /// Opens a web page in the browser.
  static Future<void> browse(String link) => _way.invokeMethod('browse', {'link': link});

  /// The screen stays on, and on Android knocks of the local network are heard.
  static Future<void> hold(bool on) => _way.invokeMethod('hold', {'on': on});

  /// The room link that opened the app, if one did.
  static Future<String?> firstLink() => _way.invokeMethod<String>('link');
}

/// The fingerprint of a film, the same as `src/together/print.rs` makes: size, start, middle and end.
Future<(int, String)?> printOf(Future<(Uint8List, int)?> Function(int from, int length) read) async {
  const piece = 64 << 10;
  final first = await read(0, 3 * piece);
  if (first == null) return null;
  final (start, size) = first;
  final all = BytesBuilder()..add((ByteData(8)..setUint64(0, size)).buffer.asUint8List());
  if (size < 3 * piece) {
    all.add(start);
  } else {
    all.add(start.sublist(0, piece));
    for (final at in [size ~/ 2, size - piece]) {
      final part = await read(at, piece);
      if (part == null || part.$1.length != piece) return null;
      all.add(part.$1);
    }
  }
  return (size, hex(sha256.convert(all.toBytes()).bytes.sublist(0, 16)));
}

class NativePlayer extends FilmPlayer {
  NativePlayer() {
    _said = const EventChannel('watch_together/state').receiveBroadcastStream().listen(_hear, onError: (_) {});
  }
  StreamSubscription<Object?>? _said;
  int? texture;
  Size size = const Size(16, 9);
  int _film = 0, _at = 0;
  double _time = 0, _rate = 1;
  double? _length;
  bool _loaded = false, _playing = false, _waits = false, _ended = false, _failed = false, _blind = false;
  bool _unreachable = false;
  String _detail = '';

  @override
  String get trouble => _unreachable ? 'This film cannot be reached. Look at the link and at your internet connection.' : super.trouble;
  @override
  bool get isBlind => _blind;
  @override
  String get detail => _detail;

  @override
  bool get loaded => _loaded;
  @override
  bool get playing => _playing;
  @override
  bool get waits => _waits;
  @override
  bool get ended => _ended;
  @override
  bool get failed => _failed;
  @override
  double? get length => _length;
  @override
  double get time {
    final on = _playing && !_waits && !_ended ? (clock() - _at) / 1000 * _rate : 0.0;
    return (_time + on).clamp(0, _length ?? double.infinity);
  }

  void _hear(Object? event) {
    if (event is! Map || event['film'] != _film) return;
    double seconds(String name) => ((event[name] as int?) ?? 0) / 1000;
    _time = seconds('pos');
    _at = clock();
    _loaded = event['loaded'] == true;
    _playing = event['playing'] == true;
    _waits = event['waits'] == true;
    _ended = event['ended'] == true;
    _failed = event['failed'] == true;
    _blind = event['blind'] == true;
    _unreachable = event['unreachable'] == true;
    _detail = event['detail'] as String? ?? '';
    final length = seconds('length');
    _length = length > 0 ? length : null;
    final (w, h) = ((event['width'] as int?) ?? 0, (event['height'] as int?) ?? 0);
    if (w > 0 && h > 0) size = Size(w.toDouble(), h.toDouble());
    notifyListeners();
  }

  void _do(String what, [Map<String, Object?> more = const {}]) => unawaited(_way.invokeMethod<void>(what, more).catchError((_) {}));

  @override
  Future<void> open(String source) async {
    _film++;
    _loaded = _playing = _waits = _ended = _failed = _blind = false;
    _detail = '';
    _time = 0;
    _length = null;
    _rate = 1;
    notifyListeners();
    texture = await _way.invokeMethod<int>('open', {'film': _film, 'source': source});
    notifyListeners();
  }

  @override
  void play() {
    _time = time;
    _at = clock();
    _playing = true;
    _do('play');
  }

  @override
  void pause() {
    _time = time;
    _playing = false;
    _do('pause');
  }

  @override
  void seek(double seconds) {
    _time = seconds;
    _at = clock();
    _ended = false;
    _do('seek', {'pos': (seconds * 1000).round()});
  }

  @override
  void setRate(double rate) {
    _time = time;
    _at = clock();
    _rate = rate;
    _do('rate', {'rate': rate});
  }

  @override
  Future<void> stop() async {
    _film++;
    _loaded = _playing = false;
    texture = null;
    _do('stop');
    notifyListeners();
  }

  @override
  void dispose() {
    unawaited(_said?.cancel());
    _do('stop');
    super.dispose();
  }
}
