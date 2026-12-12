/// Films of YouTube, in YouTube's own player. It is a web page that is told what to do, and tells how it stands.
/// Nothing is drawn over it, and its advertisements are left alone.
library;

import 'dart:async';
import 'dart:convert';

import '../room/net.dart' show clock;
import 'player.dart';

bool _isTube(String host) => host == 'youtu.be' || host == 'youtube.com' || host.endsWith('.youtube.com');

/// The number of the film that a link of YouTube leads to.
String? tubeId(String link) {
  final u = Uri.tryParse(link.trim());
  if (u == null || !const {'http', 'https'}.contains(u.scheme) || !_isTube(u.host.toLowerCase())) return null;
  final parts = u.pathSegments;
  final id = u.host.toLowerCase() == 'youtu.be'
      ? parts.firstOrNull
      : parts.firstOrNull == 'watch'
          ? u.queryParameters['v']
          : const {'shorts', 'live', 'embed'}.contains(parts.firstOrNull)
              ? parts.elementAtOrNull(1)
              : null;
  return id != null && RegExp(r'^[\w-]{11}$').hasMatch(id) ? id : null;
}

/// The one form of a link that everybody gets, as the Windows program has it.
String tubeLink(String id) => 'https://www.youtube.com/watch?v=$id';

/// YouTube wants to know which app shows its player.
const tubeHome = 'https://app.windowstoolbox.watch_together';

/// The page around the player. Each order has a number, so that what was said before it is not taken for its result.
String tubePage(String id) => '''
<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="strict-origin-when-cross-origin">
<style>html,body,#p{margin:0;width:100%;height:100%;background:#000;overflow:hidden;border:0}</style></head><body><div id="p"></div><script>
var p, did = 0, wrong = 0;
function say() {
  var ready = p && p.getPlayerState, d = ready && p.getVideoData && p.getVideoData() || {};
  Toolbox.postMessage(JSON.stringify(ready && !wrong ? {did: did, state: p.getPlayerState(), time: p.getCurrentTime() || 0, length: p.getDuration() || 0, name: d.title || ''} : {wrong: wrong}));
}
function act(n, f) { did = n; try { f(); } catch (e) {} say(); }
function onYouTubeIframeAPIReady() {
  p = new YT.Player('p', {width: '100%', height: '100%', videoId: '$id',
    playerVars: {controls: 0, disablekb: 1, fs: 0, playsinline: 1, rel: 0, origin: '$tubeHome'},
    events: {onReady: function () { p.playVideo(); setInterval(say, 250); }, onStateChange: say, onError: function (e) { wrong = e.data || 5; say(); }}});
}
</script><script src="https://www.youtube.com/iframe_api" onerror="wrong = -1; say()"></script></body></html>''';

/// Where the page is shown. In tests there is none.
abstract class TubeSight {
  void load(String page, void Function(String said) hear);
  void run(String script);
  void clear();
}

// How the player says that it stands.
const _ended = 0, _plays = 1, _paused = 2;

class TubePlayer extends FilmPlayer {
  TubePlayer(this.sight);
  final TubeSight sight;
  Timer? _patience;
  int _did = 0, _state = -1, _at = 0, _moved = 0;

  /// Whether it played or was paused before it loaded something in between.
  int _before = -1;

  /// When it was last told something, and whether it has answered since.
  int _acted = 0;
  bool _heard = false;
  double _time = 0, _rate = 1;
  double? _length;
  bool _loaded = false, _wanted = false, _stalled = true, _away = false, _open = false;
  int _wrong = 0;
  String _title = '';

  @override
  bool get loaded => _loaded;

  /// What it was told. While an advertisement runs the film itself stands still, see [waits].
  @override
  bool get playing => _wanted;
  @override
  bool get waits => _loaded && !ended && (_stalled || _away);
  @override
  bool get ended => _state == _ended;
  @override
  bool get failed => _wrong != 0;
  @override
  bool get isFine => false;
  @override
  bool get mustBeSeen => true;
  @override
  String get title => _title;
  @override
  String get trouble => switch (_wrong) {
        100 => 'YouTube does not have this film, or it is private.',
        101 || 150 => 'YouTube does not let this film play here. It may be gone, private, or only for YouTube itself.',
        -1 => 'YouTube cannot be reached. Look at your internet connection.',
        _ => super.trouble,
      };
  @override
  double? get length => _length;
  @override
  double get time {
    final on = _state == _plays && !_stalled ? (clock() - _at) / 1000 * _rate : 0.0;
    return (_time + on).clamp(0, _length ?? double.infinity);
  }

  void _reset() {
    _patience?.cancel();
    _did = _wrong = _acted = _moved = 0;
    _state = _before = -1;
    _time = 0;
    _rate = 1;
    _length = null;
    _title = '';
    _loaded = _wanted = false;
    _stalled = true;
    _heard = false;
  }

  @override
  Future<void> open(String source) async {
    _reset();
    final id = tubeId(source);
    if (id == null) throw const FormatException('not of YouTube');
    _open = true;
    notifyListeners();
    _patience = Timer(const Duration(seconds: 40), () => _fail(-1));
    sight.load(tubePage(id), hear);
  }

  void _fail(int why) {
    if (!_open) return;
    _patience?.cancel();
    _wrong = why;
    notifyListeners();
  }

  /// What the page says, four times a second and when something changes.
  void hear(String said) {
    final Object? m;
    try {
      m = jsonDecode(said);
    } on FormatException {
      return;
    }
    if (!_open || failed || m is! Map) return;
    final state = m['state'], time = m['time'], length = m['length'], wrong = m['wrong'];
    if (wrong is int && wrong != 0) return _fail(wrong);
    if (state is! int || time is! num || length is! num || !time.isFinite || !length.isFinite || m['did'] != _did) return;
    _patience?.cancel();
    _heard = true;
    final now = clock(), last = _state, before = _before, stood = _stalled, moved = (time - _time).abs() > 0.01 && state == _plays;
    if (moved || state == _plays && last != _plays) _moved = now;
    // An advertisement plays, but the film does not move.
    _stalled = state == _plays ? now > _moved + 1000 : state != _paused && state != _ended;
    _state = state;
    if (state == _plays || state == _paused) _before = state;
    _time = time.toDouble();
    _at = now;
    if (length > 0) _length = length.toDouble();
    if (m['name'] case final String name when name.isNotEmpty) _title = name;
    if (!_loaded && state == _plays && moved && time > 0 && length > 0) {
      _loaded = true;
      _acted = 0;
    }
    if (_loaded && !_away && now > _acted + 1500) {
      // Somebody touched the film itself. That is for everybody, as the buttons are.
      if (state == _paused && before == _plays && !stood && _wanted) {
        onUser?.call(false);
      } else if (state == _plays && before == _paused && !_wanted) {
        onUser?.call(true);
      }
      if (now > _acted + 1500) {
        if (_wanted && state == _paused) _send('p.playVideo()');
        if (!_wanted && state == _plays && !_stalled) _send('p.pauseVideo()');
      }
    }
    notifyListeners();
  }

  void _send(String script) {
    if (!_open) return;
    _acted = clock();
    _heard = false;
    sight.run('act(${++_did}, function () { $script; })');
  }

  @override
  void play() {
    _wanted = true;
    // What it does already, after a touch on the film, it is not told again.
    if (!_away && !(_heard && _state == _plays)) _send('p.playVideo()');
  }

  @override
  void pause() {
    _wanted = false;
    // An advertisement goes on, as otherwise it never ends. The film stops when it is back.
    if (!_stalled && !(_heard && _state == _paused)) _send('p.pauseVideo()');
  }

  @override
  void seek(double seconds) {
    _time = seconds;
    _at = clock();
    _send('p.seekTo(${seconds.toStringAsFixed(2)}, true)');
  }

  /// YouTube has only some speeds.
  @override
  void setRate(double rate) {
    final near = ((rate * 4).round() / 4).clamp(0.25, 2.0);
    if (near == _rate) return;
    _time = time;
    _at = clock();
    _rate = near;
    _send('p.setPlaybackRate($near)');
  }

  /// The app is not on the screen. YouTube's player may not go on then.
  void setAway(bool away) {
    if (_away == away) return;
    _away = away;
    if (_loaded) {
      if (away) _send('p.pauseVideo()');
      if (!away && _wanted) _send('p.playVideo()');
    }
    notifyListeners();
  }

  @override
  Future<void> stop() async {
    if (!_open) return;
    _open = false;
    _reset();
    sight.clear();
    notifyListeners();
  }

  @override
  void dispose() {
    _patience?.cancel();
    _open = false;
    sight.clear();
    super.dispose();
  }
}

/// The player of this device for films, and the one of YouTube for its films.
class AnyPlayer extends FilmPlayer {
  AnyPlayer(this._own, this._tube);
  final FilmPlayer _own;
  final TubePlayer Function() _tube;
  TubePlayer? _made;
  FilmPlayer? _now;

  FilmPlayer get now => _now ?? _own;

  void _to(FilmPlayer next) {
    if (_now == next) return;
    _now?.removeListener(notifyListeners);
    _now = next..addListener(notifyListeners);
    next.onUser = (play) => onUser?.call(play);
  }

  @override
  bool get loaded => now.loaded;
  @override
  bool get playing => now.playing;
  @override
  bool get waits => now.waits;
  @override
  bool get ended => now.ended;
  @override
  bool get failed => now.failed;
  @override
  bool get isFine => now.isFine;
  @override
  bool get mustBeSeen => now.mustBeSeen;
  @override
  String get title => now.title;
  @override
  String get trouble => now.trouble;
  @override
  bool get isBlind => now.isBlind;
  @override
  String get detail => now.detail;
  @override
  double get time => now.time;
  @override
  double? get length => now.length;

  @override
  Future<void> open(String source) async {
    final next = tubeId(source) == null ? _own : _made ??= _tube();
    if (_now != null && _now != next) await _now!.stop();
    _to(next);
    await next.open(source);
  }

  @override
  void play() => now.play();
  @override
  void pause() => now.pause();
  @override
  void seek(double seconds) => now.seek(seconds);
  @override
  void setRate(double rate) => now.setRate(rate);
  @override
  Future<void> stop() => now.stop();

  @override
  void dispose() {
    _now?.removeListener(notifyListeners);
    _own.dispose();
    _made?.dispose();
    super.dispose();
  }
}
