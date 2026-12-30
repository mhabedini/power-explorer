/// Inside a room: the film, who is here, what there is to do, and the chat.
library;

import 'dart:async';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../media/player.dart';
import '../media/torrent.dart';
import '../room/dht.dart' show overInternet;
import '../room/door.dart' show Guest, codeText;
import '../room/net.dart';
import '../room/room.dart';
import '../room/watching.dart';
import 'faces.dart';
import 'look.dart';
import 'parts.dart';
import 'stage.dart';
import 'words.dart';

class RoomPage extends StatefulWidget {
  const RoomPage(this.watching, {super.key});
  final Watching watching;

  @override
  State<RoomPage> createState() => _RoomPageState();
}

class _RoomPageState extends State<RoomPage> {
  final _layout = Layout();
  late final _sight = AppLifecycleListener(onPause: () => w.call?.sleep());
  Watching get w => widget.watching;
  var _full = false, _side = false, _copied = false;
  int _seen = clock();

  void _setFull(bool on) {
    setState(() => _full = on);
    unawaited(SystemChrome.setEnabledSystemUIMode(on ? SystemUiMode.immersiveSticky : SystemUiMode.edgeToEdge));
    unawaited(SystemChrome.setPreferredOrientations(on ? [DeviceOrientation.landscapeLeft, DeviceOrientation.landscapeRight] : []));
  }

  @override
  void initState() {
    super.initState();
    _sight;
  }

  @override
  void dispose() {
    _sight.dispose();
    _layout.dispose();
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    unawaited(SystemChrome.setPreferredOrientations([]));
    super.dispose();
  }

  Future<void> _leave() async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(tr(context, 'Leave the room?')),
        content: Text(tr(context, w.room.isAlone ? 'With the same link you can come back.' : 'The film goes on for the others. With the same link you can come back.')),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: Text(tr(context, 'Stay'))),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: Text(tr(context, 'Leave'))),
        ],
      ),
    );
    if (yes == true && mounted) Navigator.pop(context);
  }

  // --- Choosing a film ---

  Future<void> _choose() async {
    final what = await showModalBottomSheet<String>(
      context: context,
      builder: (context) => SafeArea(
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _heading(context, 'What are we watching?'),
              for (final (key, icon, text, more) in const [
                ('file', Icons.movie_rounded, 'A film on this device', 'Friends open their own copy, or get it from you at home.'),
                ('link', Icons.link_rounded, 'A link or a magnet link', 'YouTube, the address of a film, or a torrent.'),
                ('torrent', Icons.description_rounded, 'A torrent file', 'It downloads while you watch.'),
              ])
                _Choice(icon, tr(context, text), tr(context, more), () => Navigator.pop(context, key)),
              const SizedBox(height: 16),
            ],
          ),
        ),
      ),
    );
    switch (what) {
      case 'file':
        final file = await Device.pick();
        if (file != null) await w.offerFile(file);
      case 'link':
        if (!mounted) return;
        final link = await showModalBottomSheet<String>(context: context, isScrollControlled: true, builder: (_) => const _LinkSheet());
        if (link != null) await w.offerLink(link);
      case 'torrent':
        final file = await Device.pick(torrent: true);
        final bytes = file == null ? null : await Device.read(file.source, 0, 16 << 20);
        if (bytes != null) await w.offerTorrentFile(bytes.$1);
    }
  }

  Future<void> _chooseCopy() async {
    final file = await Device.pick();
    if (file != null) await w.openCopy(file);
  }

  // --- The sheets ---

  static Widget _heading(BuildContext context, String text) => Padding(
    padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
    child: Text(tr(context, text), style: Theme.of(context).textTheme.titleLarge),
  );

  void _sheet(Widget Function(BuildContext) build) => unawaited(
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (context) => SafeArea(
        child: SingleChildScrollView(
          child: ListenableBuilder(listenable: w, builder: (context, _) => build(context)),
        ),
      ),
    ),
  );

  void _everybody() => _sheet(
    (context) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _heading(context, 'In this room'),
        for (final p in w.room.people)
          PersonRow(
            p,
            w.room.stand,
            end: switch (w.call) {
              final call? when !p.me && p.here.call != null => IconButton(
                onPressed: () => call.mute(p.id, !call.seen(p.id).muted),
                tooltip: tr(context, call.seen(p.id).muted ? 'Hear them again' : 'Mute them for me'),
                icon: Icon(call.seen(p.id).muted ? Icons.volume_off_rounded : Icons.volume_up_rounded),
              ),
              _ => null,
            },
          ),
        _Choice(Icons.person_add_alt_1_rounded, tr(context, 'Invite'), tr(context, 'Share the link'), () => Device.share(w.room.link)),
        const SizedBox(height: 16),
      ],
    ),
  );

  void _options() => _sheet(
    (context) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _heading(context, 'This room'),
        _Switch(Icons.hourglass_bottom_rounded, tr(context, 'Wait for everyone'), tr(context, "The film pauses for all while somebody's download is behind."), w.room.stand.wait, w.setWait),
          _shownSwitch(context),
          _Switch(Icons.home_rounded, tr(context, 'Send it to devices at home'), tr(context, 'Friends in the same home get the film from this device, without a copy of their own and without the internet.'), w.mayGive, w.setGive),
        _Choice(Icons.movie_rounded, tr(context, 'Choose another film'), tr(context, 'Everyone here is asked to open it too.'), () {
          Navigator.pop(context);
          unawaited(_choose());
        }),
        _Choice(Icons.logout_rounded, tr(context, 'Leave the room'), null, () {
          Navigator.pop(context);
          unawaited(_leave());
        }),
        const SizedBox(height: 16),
      ],
    ),
  );

  Widget _shownSwitch(BuildContext context) => _Switch(
    Icons.wifi_rounded,
    tr(context, 'Others at home can find this room'),
    tr(context, 'Devices in the same network see your name and can ask to join. You decide about each of them.'),
    w.room.door.isOpen,
    w.setShown,
  );

  /// Whoever found the room and wants to come in.
  Widget _guest(BuildContext context, Guest guest) => Panel(
    icon: Icons.waving_hand_rounded,
    title: tr(context, '{} wants to join', guest.name),
    children: [
      Text(tr(context, 'Their device shows the number {}. Let them in only if it is the same.', codeText(guest.code)), style: Theme.of(context).textTheme.bodyMedium),
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          FilledButton(onPressed: () => w.letIn(guest.id, true), child: Text(tr(context, 'Let them in'))),
          OutlinedButton(onPressed: () => w.letIn(guest.id, false), child: Text(tr(context, 'No'))),
        ],
      ),
    ],
  );

  // --- The page ---

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: false,
    onPopInvokedWithResult: (did, _) {
      if (did) return;
      if (_side) {
        setState(() => _side = false);
      } else {
        _full ? _setFull(false) : unawaited(_leave());
      }
    },
    child: ListenableBuilder(
      listenable: Listenable.merge([w, w.player, _layout]),
      builder: (context, _) => LayoutBuilder(builder: _build),
    ),
  );

  Widget _build(BuildContext context, BoxConstraints room) {
    final wide = room.maxWidth >= 720 && room.maxWidth > room.maxHeight, low = room.maxHeight < 480 && room.maxWidth > room.maxHeight;
    // A phone that is turned shows the film alone, with the chat one touch away.
    final alone = (_full || low) && w.shares, tube = Stage.isTube(w);
    if (!alone || _side) _seen = clock();
    final call = w.call, faces = call?.faces ?? const <Person>[], large = tube || !w.shares ? null : faces.where((p) => p.id == _layout.large).firstOrNull;
    final picture = large == null ? null : FacePicture(call!, large, whole: true);
    Widget tiles(TilesKind kind) => FaceTiles(call!, _layout, kind: kind, mayLarge: !tube && w.shares, film: Stage.pictureOf(w));
    final unread = w.room.lines.where((l) => !l.did && l.by != w.room.me && l.at > _seen).length;
    if (alone) {
      return Scaffold(
        backgroundColor: Colors.black,
        body: Row(
          children: [
            Expanded(
              child: Stack(
                fit: StackFit.expand,
                children: [
                  Stage(
                    w,
                    full: true,
                    onFull: () => _setFull(!_full),
                    onChat: () => setState(() => _side = !_side),
                    unread: unread,
                    note: _waitText(context),
                    picture: picture,
                    talk: call == null ? null : (stir) => talkButtons(context, call, _layout, dark: true, stir: stir),
                  ),
                  if (!tube && faces.isNotEmpty && !(_layout.grid && large == null))
                    // Above the place in the film, and beside the words of the others.
                    SafeArea(
                      child: Padding(
                        padding: const EdgeInsets.fromLTRB(12, 64, 12, 56),
                        child: FractionallySizedBox(alignment: AlignmentDirectional.bottomEnd, widthFactor: 0.62, child: tiles(TilesKind.over)),
                      ),
                    ),
                  if (!tube) _overFilm(context),
                ],
              ),
            ),
            // Nothing may stand over the player of YouTube.
            if (faces.isNotEmpty && large == null && (_layout.grid || tube) && !_side)
              SizedBox(
                width: room.maxWidth * (tube ? 0.24 : 0.34),
                child: SafeArea(
                  left: false,
                  child: Padding(padding: const EdgeInsets.all(8), child: tiles(TilesKind.grid)),
                ),
              ),
            if (_side)
              SizedBox(
                width: (room.maxWidth * 0.42).clamp(260, 360),
                child: Material(
                  color: Theme.of(context).colorScheme.surface,
                  child: SafeArea(left: false, child: Chat(w)),
                ),
              ),
          ],
        ),
      );
    }
    final typing = MediaQuery.viewInsetsOf(context).bottom > 0;
    // Over a keyboard on a small phone, what one writes comes before the size of the film.
    final free = room.maxHeight - MediaQuery.viewInsetsOf(context).bottom - MediaQuery.paddingOf(context).vertical - kToolbarHeight - MediaQuery.textScalerOf(context).scale(120);
    final people = Padding(
      padding: const EdgeInsets.symmetric(vertical: 8),
      child: PeopleRow(w.room.people, w.room.stand, onInvite: () => Device.share(w.room.link), onPeople: _everybody),
    );
    // Alone there is nobody to write to.
    final talk = call == null
        ? null
        : Column(
            children: [
              if (faces.isNotEmpty) ...[
                const SizedBox(height: 10),
                if (_layout.grid && large == null) Padding(padding: const EdgeInsets.symmetric(horizontal: 16), child: tiles(TilesKind.grid)) else tiles(TilesKind.row),
              ],
              Padding(
                padding: const EdgeInsets.only(top: 10),
                child: Row(mainAxisAlignment: MainAxisAlignment.center, spacing: 12, children: talkButtons(context, call, _layout, dark: false)),
              ),
            ],
          );
    final talks = !w.room.isAlone || w.room.lines.any((l) => !l.did);
    final cards = _cards(context);
    return Scaffold(
      appBar: AppBar(
        title: Text(w.shares ? w.film!.name : tr(context, 'Watch Together'), maxLines: 1, overflow: TextOverflow.ellipsis),
        titleSpacing: 0,
        leading: IconButton(onPressed: _leave, tooltip: tr(context, 'Leave the room'), icon: const BackButtonIcon()),
        actions: [
          if (w.film != null) IconButton(onPressed: _choose, tooltip: tr(context, 'Choose another film'), icon: const Icon(Icons.movie_rounded)),
          IconButton(onPressed: _options, tooltip: tr(context, 'Options of the room'), icon: const Icon(Icons.tune_rounded)),
          const SizedBox(width: 4),
        ],
      ),
      body: SafeArea(
        child: wide
            ? Row(
                children: [
                  Expanded(
                    // On a phone that lies on its side all of it scrolls together.
                    child: low && !w.shows
                        ? SingleChildScrollView(child: Column(children: [_screen(context, low: true), ?talk, ...cards, people]))
                        : Column(
                            children: [
                              Expanded(
                                child: _film(true, picture) ?? Padding(padding: const EdgeInsets.symmetric(horizontal: 16), child: _screen(context, high: true)),
                              ),
                              // What stands under the film never takes more than half of the page.
                              ConstrainedBox(
                                constraints: BoxConstraints(maxHeight: room.maxHeight * 0.45),
                                child: SingleChildScrollView(child: Column(children: [?talk, ...cards, people])),
                              ),
                            ],
                          ),
                  ),
                  if (talks) ...[const VerticalDivider(width: 1), SizedBox(width: (room.maxWidth * 0.38).clamp(280, 380), child: Chat(w))],
                ],
              )
            : Column(
                children: [
                  if (_film(!typing, picture) case final film?)
                    SizedBox(
                      width: room.maxWidth,
                      height: min(Stage.heightOf(w, room.maxWidth, buttons: !typing), max(80, free)),
                      child: film,
                    ),
                  Expanded(
                    child: LayoutBuilder(
                      builder: (context, room) {
                        final above = SingleChildScrollView(child: Column(children: [if (!w.shows) _screen(context), ?talk, ...cards, people]));
                        if (!talks) return SizedBox(width: room.maxWidth, child: above);
                        // The people and the cards never take the chat its room: with many they scroll, and while one
                        // writes they are gone.
                        return Column(
                          children: [
                            if (!typing)
                              ConstrainedBox(
                                // On a very low screen the field to write in still keeps its place.
                                constraints: BoxConstraints(maxHeight: min(room.maxHeight * (!w.shares ? (faces.isEmpty ? 0.72 : 0.78) : faces.isEmpty ? 0.5 : 0.62), max(0, room.maxHeight - MediaQuery.textScalerOf(context).scale(88)))),
                                child: above,
                              ),
                            const Divider(),
                            Expanded(key: const ValueKey('chat'), child: Chat(w)),
                          ],
                        );
                      },
                    ),
                  ),
                ],
              ),
      ),
    );
  }

  Widget? _film(bool buttons, Widget? picture) => w.shows ? Stage(w, full: false, onFull: () => _setFull(true), buttons: buttons, picture: picture) : null;

  /// The place of the film while there is none: everything about it is asked and told here.
  Widget _screen(BuildContext context, {bool high = false, bool low = false}) => Theme(
    data: onScreen,
    child: Builder(
      builder: (context) => ScreenLight(
        round: high ? cornerLarge : 0,
        child: LayoutBuilder(
          builder: (context, room) {
            final inside = Padding(
              padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 20),
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 460),
                  child: AnimatedSwitcher(
                    duration: moving(context),
                    child: Column(key: ValueKey((w.film?.id, w.opening, w.asksNear, w.declined, w.giver != null)), mainAxisSize: MainAxisSize.min, spacing: 12, children: _onScreen(context)),
                  ),
                ),
              ),
            );
            if (high) {
              return SingleChildScrollView(
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: room.maxHeight),
                  child: inside,
                ),
              );
            }
            return ConstrainedBox(
              constraints: BoxConstraints(minHeight: low ? 0 : room.maxWidth * 9 / 16),
              child: inside,
            );
          },
        ),
      ),
    ),
  );

  List<Widget> _cards(BuildContext context) => [
    for (final guest in w.room.door.guests) _guest(context, guest),
    if (w.trouble != null)
      Panel(
        icon: Icons.error_rounded,
        bad: true,
        title: tr(context, w.trouble!),
        children: [
          if (w.detail.isNotEmpty) SelectableText(w.detail, textDirection: TextDirection.ltr, style: Theme.of(context).textTheme.bodySmall),
          TextButton(onPressed: () => setState(() => w.trouble = null), child: Text(tr(context, 'Close'))),
        ],
      ),
    if (w.call?.trouble case final why?)
      Panel(icon: Icons.error_rounded, bad: true, title: tr(context, why), children: [TextButton(onPressed: w.call!.clearTrouble, child: Text(tr(context, 'Close')))]),
    if (w.room.isAlone) _invite(context),
    ?_waiting(context),
    if (w.shares && w.fit == 'other') Panel(icon: Icons.warning_rounded, title: tr(context, "Your copy has another length than your friend's. The pictures may not match."), children: const []),
  ];

  Widget _invite(BuildContext context) {
    final theme = Theme.of(context), quiet = theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant), net = w.net, room = w.room;
    final (note, bad) = room.full
        ? ('This room is full. Eight people can be in it.', true)
        : room.otherVersion
        ? ('Somebody has another version. Everyone should update to the newest one.', true)
        : net.none
        ? ('There is no network, or something blocks this app.', true)
        : overInternet && net.isStrict
        ? ('Your network makes direct connections hard. If nobody appears, change between Wi-Fi and mobile data.', false)
        : ('Everyone has to be in the same network, such as the same Wi-Fi. Keep this open.', false);
    return Panel(
      icon: Icons.group_add_rounded,
      title: tr(context, 'Send this link to your friends'),
      children: [
        DecoratedBox(
          decoration: BoxDecoration(color: theme.colorScheme.surface, borderRadius: BorderRadius.circular(cornerSmall)),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            child: SizedBox(
              width: double.infinity,
              child: Text(room.link, textDirection: TextDirection.ltr, maxLines: 1, overflow: TextOverflow.ellipsis, style: quiet),
            ),
          ),
        ),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            FilledButton.icon(onPressed: () => Device.share(room.link), icon: const Icon(Icons.share_rounded), label: Text(tr(context, 'Share the link'))),
            OutlinedButton.icon(
              onPressed: () async {
                await Clipboard.setData(ClipboardData(text: room.link));
                if (mounted) setState(() => _copied = true);
              },
              icon: Icon(_copied ? Icons.check_rounded : Icons.copy_rounded),
              label: Text(tr(context, _copied ? 'Copied' : 'Copy')),
            ),
          ],
        ),
        Row(
          spacing: 10,
          children: [
            const SizedBox(width: 16, height: 16, child: CircularProgressIndicator(strokeWidth: 2)),
            Expanded(child: Text(tr(context, 'Waiting for your friends…'))),
          ],
        ),
        Text(tr(context, note), style: bad ? quiet?.copyWith(color: theme.colorScheme.error) : quiet),
        SwitchListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(tr(context, 'Others at home can find this room'), style: theme.textTheme.bodyMedium),
          value: room.door.isOpen,
          onChanged: w.setShown,
        ),
      ],
    );
  }

  String? _waitText(BuildContext context) {
    final stand = w.room.stand;
    if (stand.hold.isEmpty || !stand.play) return null;
    final names = [
      for (final h in stand.hold)
        if (h != w.room.me) w.room.nameOf(h),
    ].where((n) => n.isNotEmpty);
    return names.isEmpty ? tr(context, 'Everyone waits for you') : tr(context, 'Waiting for {}', names.join(Directionality.of(context) == TextDirection.rtl ? '، ' : ', '));
  }

  Widget? _waiting(BuildContext context) {
    final text = _waitText(context);
    // The screen asks this device already.
    if (text == null || w.isAsked && w.room.stand.hold.every((h) => h == w.room.me)) return null;
    return Panel(
      icon: Icons.hourglass_bottom_rounded,
      title: text,
      children: [if (w.room.stand.hold.any((h) => h != w.room.me)) FilledButton.tonal(onPressed: w.goOnWithout, child: Text(tr(context, 'Go on without them')))],
    );
  }

  /// The same over a film that fills the screen, with the last words of the others.
  Widget _overFilm(BuildContext context) {
    final text = _waitText(context), now = clock();
    final last = _side ? <Line>[] : w.room.lines.reversed.where((l) => !l.did && l.by != w.room.me && now < l.at + 7000).take(3).toList().reversed.toList();
    return SafeArea(
      child: Stack(
        children: [
          if (w.room.door.guests.firstOrNull case final guest?)
            Align(
              alignment: Alignment.topCenter,
              child: Theme(data: onScreen, child: SizedBox(width: 440, child: Builder(builder: (context) => _guest(context, guest)))),
            ),
          if (text != null)
            // Under the buttons at the top.
            Container(
              alignment: Alignment.topCenter,
              padding: const EdgeInsets.only(top: 54),
              child: Material(
                color: const Color(0xF21C1C1C),
                borderRadius: BorderRadius.circular(16),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    spacing: 12,
                    children: [
                      Text(text, style: const TextStyle(color: Colors.white)),
                      if (w.room.stand.hold.any((h) => h != w.room.me)) FilledButton.tonal(onPressed: w.goOnWithout, child: Text(tr(context, 'Go on without them'))),
                    ],
                  ),
                ),
              ),
            ),
          PositionedDirectional(
            start: 16,
            bottom: 72,
            child: IgnorePointer(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: 6,
                children: [
                  for (final l in last)
                    ConstrainedBox(
                      constraints: const BoxConstraints(maxWidth: 320),
                      child: DecoratedBox(
                        decoration: BoxDecoration(color: const Color(0xB8000000), borderRadius: BorderRadius.circular(14)),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
                          child: Text(
                            '${l.name}: ${l.text}',
                            maxLines: 3,
                            overflow: TextOverflow.ellipsis,
                            textDirection: wayOf(l.text),
                            style: const TextStyle(color: Colors.white),
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _onScreen(BuildContext context) {
    final f = w.film, theme = Theme.of(context), c = theme.colorScheme;
    Widget say(String text, {TextStyle? style}) => Text(
      text,
      textAlign: TextAlign.center,
      style: style ?? theme.textTheme.bodyMedium?.copyWith(color: c.onSurfaceVariant),
    );
    Widget sign(IconData icon) => ExcludeSemantics(
      child: DecoratedBox(
        decoration: BoxDecoration(shape: BoxShape.circle, color: c.tertiary),
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Icon(icon, size: 32, color: c.onTertiary),
        ),
      ),
    );
    if (w.asksNear || w.opening) {
      final t = w.torrent;
      return [
        SizedBox(width: 44, height: 44, child: CircularProgressIndicator(strokeWidth: 4, color: c.tertiary)),
        say(
          tr(
            context,
            w.asksNear
                ? 'Asking the other device…'
                : t != null && t.contents == null
                ? 'Looking for people who have it…'
                : 'Opening the film…',
          ),
          style: theme.textTheme.titleMedium,
        ),
      ];
    }
    if (f == null) {
      return [sign(Icons.play_arrow_rounded), say(tr(context, 'What are we watching?'), style: theme.textTheme.titleLarge), FilledButton.icon(onPressed: _choose, icon: const Icon(Icons.movie_rounded), label: Text(tr(context, 'Choose a film')))];
    }
    final giver = w.giver, own = f.kind == Source.file;
    final (label, act) = switch (f.kind) {
      Source.file => ('Choose my copy', _chooseCopy),
      Source.web => ('Open the link', w.openTheirs),
      Source.torrent => ('Open the torrent', w.openTheirs),
    };
    return [
      say(f.by == w.room.me ? tr(context, 'The film of this room') : tr(context, '{} wants to watch', w.room.nameOf(f.by)), style: theme.textTheme.labelMedium?.copyWith(fontSize: 14, color: c.tertiary)),
      Text(f.name, maxLines: 3, overflow: TextOverflow.ellipsis, textAlign: TextAlign.center, textDirection: wayOf(f.name), style: theme.textTheme.titleLarge),
      if (f.len > 0) say(clockText(f.len)),
      if (w.declined == f.id)
        OutlinedButton(onPressed: () => setState(() => w.declined = null), child: Text(tr(context, 'Watch it after all')))
      else ...[
        say(
          tr(
            context,
            giver != null
                ? 'It comes to you inside your home network, without using the internet.'
                : switch (f.kind) {
                    Source.file => "It is a file on your friend's device. Choose your own copy of it.",
                    Source.web => 'Your device opens this address:',
                    Source.torrent => 'You download the torrent while you watch. Others who share it can see your internet address, and it uses your data.',
                  },
          ),
        ),
        if (giver == null && f.kind == Source.web)
          Text(
            f.link,
            textDirection: TextDirection.ltr,
            textAlign: TextAlign.center,
            maxLines: 4,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.bodySmall?.copyWith(color: c.primary),
          ),
        if (giver == null && f.kind == Source.web && !isOutside(Uri.tryParse(f.link)?.host ?? '')) say(tr(context, 'This address is inside your own network. Open it only if you know what it is.'), style: theme.textTheme.bodyMedium?.copyWith(color: c.error)),
        if (giver == null && own && w.room.isNear(f.by)) say(tr(context, 'Without a copy: your friend can turn on “Send it to devices at home”. Then you get it from there.'), style: theme.textTheme.bodySmall),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          alignment: WrapAlignment.center,
          children: [
            if (giver != null) FilledButton.icon(onPressed: w.takeNear, icon: const Icon(Icons.home_rounded), label: Text(tr(context, 'Get it from {}', w.room.nameOf(giver)))),
            giver != null ? OutlinedButton(onPressed: act, child: Text(tr(context, label))) : FilledButton(onPressed: act, child: Text(tr(context, label))),
            TextButton(onPressed: w.decline, child: Text(tr(context, 'Not now'))),
          ],
        ),
      ],
    ];
  }
}

/// A line of a sheet that does something.
class _Choice extends StatelessWidget {
  const _Choice(this.icon, this.title, this.more, this.act);
  final IconData icon;
  final String title;
  final String? more;
  final VoidCallback act;

  @override
  Widget build(BuildContext context) => ListTile(contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 4), minTileHeight: 64, leading: _Tile(icon), title: Text(title), subtitle: more == null ? null : Text(more!), onTap: act);
}

class _Switch extends StatelessWidget {
  const _Switch(this.icon, this.title, this.more, this.on, this.act);
  final IconData icon;
  final String title, more;
  final bool on;
  final ValueChanged<bool> act;

  @override
  Widget build(BuildContext context) => SwitchListTile(contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 4), secondary: _Tile(icon), title: Text(title), subtitle: Text(more), value: on, onChanged: act);
}

class _Tile extends StatelessWidget {
  const _Tile(this.icon);
  final IconData icon;

  @override
  Widget build(BuildContext context) {
    final c = Theme.of(context).colorScheme;
    return ExcludeSemantics(
      child: Container(
        width: 44,
        height: 44,
        decoration: BoxDecoration(color: c.surfaceContainerHigh, borderRadius: BorderRadius.circular(cornerSmall)),
        child: Icon(icon, color: c.primary),
      ),
    );
  }
}

class _LinkSheet extends StatefulWidget {
  const _LinkSheet();

  @override
  State<_LinkSheet> createState() => _LinkSheetState();
}

class _LinkSheetState extends State<_LinkSheet> {
  final _text = TextEditingController();
  String? _wrong;

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _open() {
    if (Magnet.read(_text.text) == null && toShare(_text.text) == null) {
      setState(() => _wrong = 'This is not a link that can be played.');
    } else {
      Navigator.pop(context, _text.text);
    }
  }

  Future<void> _paste() async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    if (text == null || !mounted) return;
    setState(() {
      _text.text = text.trim();
      _wrong = null;
    });
  }

  @override
  Widget build(BuildContext context) => SafeArea(
    child: SingleChildScrollView(
      padding: EdgeInsets.fromLTRB(24, 0, 24, 20 + MediaQuery.viewInsetsOf(context).bottom),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 16,
        children: [
          Text(tr(context, 'A link or a magnet link'), style: Theme.of(context).textTheme.titleLarge),
          TextField(
            controller: _text,
            autofocus: true,
            keyboardType: TextInputType.url,
            textDirection: TextDirection.ltr,
            onSubmitted: (_) => _open(),
            onChanged: (_) => _wrong == null ? null : setState(() => _wrong = null),
            decoration: InputDecoration(
              labelText: tr(context, 'Paste the link of a film'),
              hintText: 'https://…',
              hintTextDirection: TextDirection.ltr,
              errorText: _wrong == null ? null : tr(context, _wrong!),
              suffixIcon: Padding(
                padding: const EdgeInsetsDirectional.only(end: 6),
                child: TextButton(onPressed: _paste, child: Text(tr(context, 'Paste'))),
              ),
            ),
          ),
          FilledButton(onPressed: _open, child: Text(tr(context, 'Open'))),
        ],
      ),
    ),
  );
}
