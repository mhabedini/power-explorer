/// The first page: one's name, a new room, or the room of a friend.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../media/player.dart';
import '../media/tube.dart';
import '../media/tube_view.dart';
import '../room/call.dart';
import '../room/dht.dart' show At;
import '../room/door.dart' show Asking, Finder, Near, codeText;
import '../room/keys.dart';
import '../room/room.dart';
import '../room/watching.dart';
import 'look.dart';
import 'room_page.dart';
import 'words.dart';

class Door extends StatefulWidget {
  const Door({super.key, required this.farsi, required this.onLanguage, this.find = Finder.new});
  final bool farsi;
  final VoidCallback onLanguage;

  /// Looks for the rooms at home.
  final Finder Function(VoidCallback onNews) find;

  @override
  State<Door> createState() => _DoorState();
}

class _DoorState extends State<Door> {
  final _name = TextEditingController(), _link = TextEditingController();
  String? _wrong;
  bool _busy = false, _gives = false, _shown = false;
  Finder? _finder;

  /// Looks for rooms at home only while this page is in sight.
  late final _sight = AppLifecycleListener(onShow: _find, onHide: _rest);
  File? _kept;

  @override
  void initState() {
    super.initState();
    _sight;
    _find();
    const MethodChannel('watch_together/film').setMethodCallHandler((call) async {
      if (call.method == 'link') _invited(call.arguments as String?);
    });
    unawaited(_load());
  }

  void _find() {
    if (!_busy) _finder ??= widget.find(_onFound);
  }

  void _rest() {
    _finder?.close();
    _finder = null;
  }

  void _onFound() {
    if (!mounted) return;
    final asking = _finder?.asking, secret = asking?.secret;
    if (secret != null) unawaited(_enter(secret, [asking!.near.at]));
    setState(() {});
  }

  Future<void> _load() async {
    try {
      _kept = File('${(await Device.folder()).parent.path}/watch_together.json');
      if (await _kept!.exists()) {
        final kept = jsonDecode(await _kept!.readAsString());
        if (mounted && kept is Map) {
          if (kept['name'] case final String name) _name.text = tidy(name, 40);
          _gives = kept['give'] == true;
          _shown = kept['shown'] == true;
        }
      }
      _invited(await Device.firstLink());
    } on Object {
      // Without a memory the name is written again.
    }
  }

  void _keep() => unawaited(_kept?.writeAsString(jsonEncode({'name': tidy(_name.text, 40), 'give': _gives, 'shown': _shown})).then<void>((_) {}).catchError((_) {}));

  /// A link that opened the app is only filled in. The user presses Join.
  void _invited(String? link) {
    if (link == null || !mounted) return;
    setState(() {
      _link.text = link.trim();
      _wrong = null;
    });
  }

  @override
  void dispose() {
    _sight.dispose();
    _rest();
    _name.dispose();
    _link.dispose();
    super.dispose();
  }

  Future<void> _enter(Secret secret, [List<At> near = const []]) async {
    if (_busy) return;
    setState(() => _busy = true);
    _rest();
    final name = tidy(_name.text, 40), guest = tr(context, 'Guest'), pages = Navigator.of(context);
    _keep();
    unawaited(Device.hold(true).catchError((_) {}));
    final room = Room(secret, name.isEmpty ? guest : name), player = AnyPlayer(NativePlayer(), () => TubePlayer(WebSight())), watching = Watching(room, player, near: near, call: Call.of(room))..mayGive = _gives;
    watching.room.door.setOpen(_shown);
    unawaited(watching.net.open());
    _link.clear();
    await pages.push(MaterialPageRoute<void>(builder: (_) => RoomPage(watching)));
    _gives = watching.mayGive;
    _shown = watching.room.door.isOpen;
    _keep();
    await watching.close();
    player.dispose();
    unawaited(Device.hold(false).catchError((_) {}));
    if (!mounted) return;
    setState(() => _busy = false);
    _find();
  }

  void _join() {
    final (secret, wrong) = readLink(_link.text);
    if (secret == null) return setState(() => _wrong = wrong);
    unawaited(_enter(secret, Secret.near(_link.text)));
  }

  /// Rooms that others at home show, and how it goes with the one that was asked.
  Widget _near(BuildContext context) {
    final finder = _finder, asking = finder?.asking, theme = Theme.of(context), c = theme.colorScheme;
    if (finder == null || finder.rooms.isEmpty && asking == null) return const SizedBox(width: double.infinity);
    final List<Widget> inside;
    if (asking != null) {
      final over = asking.state == Asking.no || asking.state == Asking.lost;
      inside = [
        Row(
          spacing: 12,
          children: [
            if (over) ExcludeSemantics(child: Icon(Icons.info_rounded, color: c.error)) else const SizedBox(width: 20, height: 20, child: CircularProgressIndicator(strokeWidth: 2.5)),
            Expanded(
              child: Semantics(
                liveRegion: true,
                child: Text(over ? tr(context, asking.state == Asking.no ? 'They did not let you in.' : 'Nobody answers. Try again.') : tr(context, 'Asking {}…', asking.near.name), style: theme.textTheme.bodyLarge),
              ),
            ),
          ],
        ),
        if (asking.code case final code? when !over) Text(tr(context, 'They see this number too: {}', codeText(code)), style: theme.textTheme.titleMedium),
        Align(alignment: AlignmentDirectional.centerStart, child: OutlinedButton(onPressed: finder.cancel, child: Text(tr(context, over ? 'Close' : 'Cancel')))),
      ];
    } else {
      inside = [
        for (final Near near in finder.rooms)
          Row(
            spacing: 12,
            children: [
              ExcludeSemantics(child: Icon(Icons.home_rounded, color: c.tertiary)),
              Expanded(child: Text(tr(context, 'Room of {}', near.name), maxLines: 2, overflow: TextOverflow.ellipsis, style: theme.textTheme.bodyLarge)),
              FilledButton.tonal(
                onPressed: _busy ? null : () => finder.ask(near, tidy(_name.text, 40).isEmpty ? tr(context, 'Guest') : _name.text),
                child: Text(tr(context, 'Join')),
              ),
            ],
          ),
      ];
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SizedBox(height: 28),
        Text(tr(context, 'Rooms at home'), style: theme.textTheme.titleMedium),
        const SizedBox(height: 10),
        Container(
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(color: c.surfaceContainer, borderRadius: BorderRadius.circular(20)),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: 12, children: inside),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context), quiet = theme.textTheme.bodySmall;
    final invited = _link.text.trim().isNotEmpty, low = MediaQuery.sizeOf(context).height < 480;
    final wide = low || MediaQuery.sizeOf(context).width >= 840;
    final about = [
      Cinema(
        height: low
            ? 150
            : wide
            ? 300
            : 200,
      ),
      const SizedBox(height: 24),
      Text(tr(context, 'Watch Together'), style: theme.textTheme.headlineMedium),
      const SizedBox(height: 4),
      Text(tr(context, 'The same film at the same second, each of you at home.'), style: theme.textTheme.bodyLarge?.copyWith(color: theme.colorScheme.onSurfaceVariant)),
    ];
    final name = TextField(
      controller: _name,
      maxLength: 40,
      textCapitalization: TextCapitalization.words,
      textInputAction: TextInputAction.done,
      decoration: InputDecoration(labelText: tr(context, 'Your name'), helperText: tr(context, 'How your friends see you'), counterText: '', prefixIcon: const Icon(Icons.person_rounded)),
    );
    final link = TextField(
      controller: _link,
      textDirection: TextDirection.ltr,
      autocorrect: false,
      keyboardType: TextInputType.url,
      onSubmitted: (_) => _join(),
      onChanged: (_) => setState(() => _wrong = null),
      decoration: InputDecoration(
        labelText: tr(context, 'Room link'),
        hintText: 'watchtogether://join/…',
        hintTextDirection: TextDirection.ltr,
        errorText: _wrong == null ? null : tr(context, _wrong!),
        errorMaxLines: 3,
        prefixIcon: const Icon(Icons.link_rounded),
        suffixIcon: invited
            ? IconButton(
                tooltip: tr(context, 'Clear'),
                icon: const Icon(Icons.close_rounded),
                onPressed: () => setState(() {
                  _link.clear();
                  _wrong = null;
                }),
              )
            : Padding(
                padding: const EdgeInsetsDirectional.only(end: 6),
                child: TextButton(onPressed: () async => _invited((await Clipboard.getData(Clipboard.kTextPlain))?.text), child: Text(tr(context, 'Paste'))),
              ),
      ),
    );
    final open = FilledButton.icon(onPressed: _busy ? null : () => _enter(Secret.random()), icon: const Icon(Icons.add_rounded), label: Text(tr(context, 'Open a room')));
    final act = [
      name,
      const SizedBox(height: 20),
      if (!invited) ...[
        open,
        const SizedBox(height: 8),
        Text(tr(context, 'You get a link to send to your friends.'), textAlign: TextAlign.center, style: quiet),
        AnimatedSize(duration: moving(context), alignment: Alignment.topCenter, child: _near(context)),
        const SizedBox(height: 28),
        Text(tr(context, 'Did a friend send you a link?'), style: theme.textTheme.titleMedium),
        const SizedBox(height: 10),
      ],
      link,
      if (invited) ...[const SizedBox(height: 12), FilledButton.icon(onPressed: _busy ? null : _join, icon: const Icon(Icons.login_rounded), label: Text(tr(context, 'Join')))],
      const SizedBox(height: 28),
      Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 12,
        children: [
          ExcludeSemantics(child: Icon(Icons.lock_rounded, size: 18, color: theme.colorScheme.onSurfaceVariant)),
          Expanded(child: Text(tr(context, 'Only people with the link, or those you let in, can join. What goes between you is encrypted. They can see your internet address, as in a video call.'), style: quiet)),
        ],
      ),
    ];
    final language = TextButton.icon(onPressed: widget.onLanguage, icon: const Icon(Icons.translate_rounded, size: 20), label: Text(widget.farsi ? 'English' : 'فارسی'));
    return Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
            child: ConstrainedBox(
              constraints: BoxConstraints(maxWidth: wide ? 960 : 460),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Align(alignment: AlignmentDirectional.centerEnd, child: language),
                  if (wide)
                    Row(
                      spacing: 40,
                      children: [
                        Expanded(
                          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: about),
                        ),
                        Expanded(
                          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: act),
                        ),
                      ],
                    )
                  else ...[
                    ...about,
                    const SizedBox(height: 24),
                    ...act,
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
