/// The film with its controls, which hide while nobody touches them.
library;

import 'dart:async';
import 'dart:math';

import 'package:flutter/material.dart';

import '../media/player.dart';
import '../media/tube.dart';
import '../media/tube_view.dart';
import '../room/net.dart' show clock;
import '../room/watching.dart';
import 'look.dart';
import 'parts.dart';
import 'words.dart';

class Stage extends StatefulWidget {
  const Stage(this.watching, {super.key, required this.full, required this.onFull, this.onChat, this.unread = 0, this.buttons = true, this.note, this.picture, this.talk});
  final Watching watching;
  final bool full;
  final VoidCallback onFull;

  /// Opens the chat beside a film that fills the screen.
  final VoidCallback? onChat;
  final int unread;

  /// While one writes, there is no room for a bar.
  final bool buttons;

  /// Whom the film waits for, where nothing may be drawn over it.
  final String? note;

  /// Somebody's camera in the place of the film, whose controls stay.
  final Widget? picture;

  /// The buttons of the talk, where there is no other place for them. They get what keeps the controls in sight.
  final List<Widget> Function(VoidCallback stir)? talk;

  /// How high the film is on a page of this width, with what stands under it.
  static double heightOf(Watching w, double width, {required bool buttons}) => isTube(w) ? max(200, width * 9 / 16) + (buttons ? _bar : 0) : width * 9 / 16;

  /// YouTube wants its player free of anything of others, and at least 200 points high.
  static bool isTube(Watching w) => _real(w.player) is TubePlayer;
  static const _bar = 96.0;

  /// The picture of the film alone.
  static Widget? pictureOf(Watching w) {
    final p = _real(w.player), texture = p is NativePlayer ? p.texture : null;
    return texture == null || p is! NativePlayer ? null : Center(child: AspectRatio(aspectRatio: p.size.aspectRatio, child: Texture(textureId: texture)));
  }

  static FilmPlayer _real(FilmPlayer p) => p is AnyPlayer ? p.now : p;

  @override
  State<Stage> createState() => _StageState();
}

class _StageState extends State<Stage> {
  var _shown = true;
  double? _drag;
  Timer? _hide, _beat;

  @override
  void initState() {
    super.initState();
    _beat = Timer.periodic(const Duration(milliseconds: 250), (_) => setState(() {}));
    _stir();
  }

  @override
  void dispose() {
    _hide?.cancel();
    _beat?.cancel();
    _leapEnd?.cancel();
    super.dispose();
  }

  void _stir() {
    _hide?.cancel();
    _shown = true;
    _hide = Timer(const Duration(seconds: 3), () {
      // With a screen reader they stay, and so they do while the film stands still.
      if (mounted && _drag == null && widget.watching.room.stand.runs && !MediaQuery.accessibleNavigationOf(context)) setState(() => _shown = false);
    });
  }

  /// Two touches on a side of the film go back or on, as everywhere.
  Offset _tapped = Offset.zero;
  int _leapt = 0;
  Timer? _leapEnd;

  void _leap(double width) {
    final w = widget.watching,
        to = _tapped.dx < width / 3
            ? -10
            : _tapped.dx > width * 2 / 3
            ? 10
            : 0;
    if (to == 0) return _do(w.toggle);
    w.jump((w.player.time + to).clamp(0, double.infinity));
    setState(() => _leapt = _leapt.sign == to.sign ? _leapt + to : to);
    _leapEnd?.cancel();
    _leapEnd = Timer(const Duration(milliseconds: 700), () {
      if (mounted) setState(() => _leapt = 0);
    });
  }

  void _do(VoidCallback act) {
    act();
    setState(_stir);
  }

  @override
  Widget build(BuildContext context) {
    final w = widget.watching, p = Stage._real(w.player), stand = w.room.stand;
    if (p is TubePlayer) return _tube(context, p);
    final shown = _shown || !stand.runs || stand.isOver(clock());
    return ColoredBox(
      color: Colors.black,
      child: Stack(
        fit: StackFit.expand,
        children: [
          ?widget.picture ?? Stage.pictureOf(w),
          GestureDetector(
            behavior: HitTestBehavior.opaque,
            excludeFromSemantics: true,
            onTap: () => setState(() => shown && stand.runs ? _shown = false : _stir()),
            onDoubleTapDown: (d) => _tapped = d.localPosition,
            onDoubleTap: () => _leap(context.size?.width ?? 0),
          ),
          if (_leapt != 0)
            IgnorePointer(
              child: Align(
                alignment: Alignment(_leapt < 0 ? -0.8 : 0.8, 0),
                child: DecoratedBox(
                  decoration: BoxDecoration(color: const Color(0xB3000000), borderRadius: BorderRadius.circular(cornerLarge)),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
                    child: Text(
                      '${_leapt < 0 ? '−' : '+'}${_leapt.abs()} s',
                      textDirection: TextDirection.ltr,
                      style: _figures.copyWith(fontSize: 16, fontWeight: FontWeight.w700),
                    ),
                  ),
                ),
              ),
            ),
          IgnorePointer(
            ignoring: !shown,
            child: AnimatedOpacity(
              opacity: shown ? 1 : 0,
              duration: moving(context, 200),
              child: DecoratedBox(
                decoration: const BoxDecoration(
                  gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [Color(0xA6000000), Color(0x33000000), Color(0x33000000), Color(0xD9000000)], stops: [0, 0.3, 0.6, 1]),
                ),
                child: SafeArea(
                  top: widget.full,
                  bottom: widget.full,
                  left: widget.full,
                  right: widget.full,
                  child: IconTheme(
                    data: const IconThemeData(color: Colors.white),
                    child: _controls(context),
                  ),
                ),
              ),
            ),
          ),
          if (p.waits && stand.play && w.shares)
            const IgnorePointer(
              child: Center(
                child: SizedBox(width: 72, height: 72, child: CircularProgressIndicator(color: _warm, strokeWidth: 5)),
              ),
            ),
        ],
      ),
    );
  }

  /// YouTube's player, and the buttons of the room under it. A touch on the film itself counts for everybody too.
  Widget _tube(BuildContext context, TubePlayer p) {
    final bar = SizedBox(
      height: Stage._bar,
      child: AbsorbPointer(
        absorbing: !widget.watching.shares,
        child: _slider(context, [Expanded(child: _buttons(context))]),
      ),
    );
    return ColoredBox(
      color: Colors.black,
      child: SafeArea(
        top: widget.full,
        bottom: widget.full,
        left: widget.full,
        right: widget.full,
        child: Column(
          children: [
            Expanded(child: TubeView(p)),
            if (widget.buttons) bar,
          ],
        ),
      ),
    );
  }

  /// The warm colour of the screen. On black it is the same in every theme.
  static const _warm = Color(0xFFFF8F6B);
  static const _figures = TextStyle(color: Colors.white, fontSize: 13, fontWeight: FontWeight.w600, fontFeatures: [FontFeature.tabularFigures()]);

  Widget _button(IconData icon, String text, VoidCallback act, {double size = 28}) => IconButton(
    onPressed: () => _do(act),
    tooltip: tr(context, text),
    icon: Icon(icon, size: size, color: Colors.white),
    constraints: const BoxConstraints(minWidth: 48, minHeight: 48),
  );

  Widget _speed(BuildContext context) {
    final w = widget.watching, speed = w.room.stand.speed;
    return PopupMenuButton<double>(
      tooltip: tr(context, 'Speed'),
      initialValue: speed,
      onSelected: (s) => _do(() => w.setSpeed(s)),
      itemBuilder: (_) => [
        for (final s in const [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]) PopupMenuItem(value: s, child: Text('${s}x')),
      ],
      child: ConstrainedBox(
        constraints: const BoxConstraints(minWidth: 48, minHeight: 48),
        child: Center(
          widthFactor: 1,
          child: DecoratedBox(
            decoration: BoxDecoration(color: speed == 1 ? const Color(0x33FFFFFF) : _warm, borderRadius: BorderRadius.circular(cornerSmall)),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
              child: Text('${speed}x', style: speed == 1 ? _figures : _figures.copyWith(color: const Color(0xFF3A0D00))),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buttons(BuildContext context) {
    final w = widget.watching, p = w.player, play = w.room.stand.plays(clock());
    return Directionality(
      textDirection: TextDirection.ltr,
      child: Row(
        children: [
          const SizedBox(width: 4),
          _button(play ? Icons.pause_rounded : Icons.play_arrow_rounded, play ? 'Pause' : 'Play', w.toggle, size: 32),
          _button(Icons.replay_10_rounded, 'Back 10 seconds', () => w.jump((p.time - 10).clamp(0, double.infinity))),
          _button(Icons.forward_30_rounded, 'Forward 30 seconds', () => w.jump(p.time + 30)),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8),
              child: Text(widget.note ?? '', maxLines: 2, overflow: TextOverflow.ellipsis, textAlign: TextAlign.center, style: _figures),
            ),
          ),
          ...?widget.talk?.call(() => setState(_stir)),
          _speed(context),
          if (widget.onChat != null) _chat(),
          _full(),
        ],
      ),
    );
  }

  Widget _chat() => Badge(isLabelVisible: widget.unread > 0, label: Text('${widget.unread}'), child: _button(Icons.chat_bubble_rounded, 'Chat and people', widget.onChat!, size: 24));

  Widget _full() => _button(widget.full ? Icons.fullscreen_exit_rounded : Icons.fullscreen_rounded, 'Full screen', widget.onFull);

  /// The place in the film, with something under it.
  Widget _slider(BuildContext context, List<Widget> under, {Widget? last}) {
    final w = widget.watching, length = w.player.length ?? 0, time = _drag ?? w.player.time;
    return Directionality(
      textDirection: TextDirection.ltr,
      child: Column(
        mainAxisSize: under.isEmpty ? MainAxisSize.min : MainAxisSize.max,
        children: [
          Row(
            children: [
              const SizedBox(width: 16),
              Text(clockText(time), style: _figures),
              Expanded(
                child: SliderTheme(
                  data: const SliderThemeData(
                    trackHeight: 4,
                    activeTrackColor: _warm,
                    thumbColor: _warm,
                    inactiveTrackColor: Color(0x59FFFFFF),
                    disabledInactiveTrackColor: Color(0x40FFFFFF),
                    disabledThumbColor: Color(0x80FFFFFF),
                    overlayColor: Color(0x40FF8F6B),
                    thumbShape: RoundSliderThumbShape(enabledThumbRadius: 7),
                    trackShape: RoundedRectSliderTrackShape(),
                  ),
                  child: Slider(
                    value: length > 0 ? time.clamp(0, length) : 0,
                    max: length > 0 ? length : 1,
                    semanticFormatterCallback: clockText,
                    onChanged: length > 0 ? (v) => setState(() => _drag = v) : null,
                    onChangeEnd: (v) => _do(() {
                      _drag = null;
                      w.jump(v);
                    }),
                  ),
                ),
              ),
              Text(length > 0 ? clockText(length) : '--:--', style: _figures),
              last ?? const SizedBox(width: 16),
            ],
          ),
          ...under,
        ],
      ),
    );
  }

  Widget _controls(BuildContext context) {
    final w = widget.watching, p = w.player, stand = w.room.stand;
    return Column(
      children: [
        Padding(
          padding: const EdgeInsetsDirectional.only(start: 16, end: 4),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  widget.full ? w.film?.name ?? '' : '',
                  textDirection: wayOf(w.film?.name ?? ''),
                  textAlign: Directionality.of(context) == TextDirection.rtl ? TextAlign.right : TextAlign.left,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: Colors.white, fontSize: 15, fontWeight: FontWeight.w600),
                ),
              ),
              ...?widget.talk?.call(() => setState(_stir)),
              _speed(context),
              if (widget.onChat != null) _chat(),
            ],
          ),
        ),
        // The buttons of a player keep their order in every language.
        Expanded(
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Row(
              mainAxisAlignment: MainAxisAlignment.center,
              spacing: 24,
              children: [
                _button(Icons.replay_10_rounded, 'Back 10 seconds', () => w.jump((p.time - 10).clamp(0, double.infinity)), size: 32),
                IconButton.filled(
                  onPressed: () => _do(w.toggle),
                  tooltip: tr(context, stand.plays(clock()) ? 'Pause' : 'Play'),
                  constraints: const BoxConstraints(minWidth: 64, minHeight: 64),
                  style: IconButton.styleFrom(backgroundColor: Colors.white),
                  icon: Icon(stand.plays(clock()) ? Icons.pause_rounded : Icons.play_arrow_rounded, size: 40, color: const Color(0xFF1C1338)),
                ),
                _button(Icons.forward_30_rounded, 'Forward 30 seconds', () => w.jump(p.time + 30), size: 32),
              ],
            ),
          ),
        ),
        _slider(context, const [], last: _full()),
      ],
    );
  }
}
