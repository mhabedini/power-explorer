/// The small pieces that the pages are made of.
library;

import 'package:flutter/material.dart';

import '../room/room.dart';
import '../room/watching.dart';
import 'look.dart';
import 'words.dart';

String clockText(double seconds) {
  final s = seconds.isFinite ? seconds.clamp(0, 1 << 30).floor() : 0;
  String two(int n) => n.toString().padLeft(2, '0');
  return s >= 3600 ? '${s ~/ 3600}:${two(s ~/ 60 % 60)}:${two(s % 60)}' : '${s ~/ 60}:${two(s % 60)}';
}

/// What people write goes in the direction of its first letter, whatever the language of the app.
TextDirection wayOf(String text) {
  for (final c in text.runes) {
    if (c >= 0x590 && c <= 0x8FF || c >= 0xFB1D && c <= 0xFEFC) return TextDirection.rtl;
    if (c >= 0x41 && c <= 0x5A || c >= 0x61 && c <= 0x7A || c >= 0xC0 && c <= 0x58F || c >= 0x900 && c < 0xFB1D) return TextDirection.ltr;
  }
  return TextDirection.ltr;
}

class Face extends StatelessWidget {
  const Face(this.person, {super.key, this.radius = 18});
  final Person person;
  final double radius;

  @override
  Widget build(BuildContext context) {
    final letter = RegExp(r'[\p{L}\p{N}]', unicode: true).firstMatch(person.here.name)?[0] ?? '?';
    return ExcludeSemantics(
      child: CircleAvatar(
        radius: radius,
        backgroundColor: faces[colorOf(person.id, faces.length)],
        child: Text(
          letter.toUpperCase(),
          style: TextStyle(color: Colors.white, fontSize: radius * 0.9, fontWeight: FontWeight.w600),
          textScaler: TextScaler.noScaling,
        ),
      ),
    );
  }
}

enum Doing { ready, busy, away, bad }

/// How somebody is doing: a symbol and words, so that colour alone never tells it. The short words stand under a face.
({IconData icon, String text, String short, Doing doing}) stateOf(Person p, Stand stand) {
  ({IconData icon, String text, String short, Doing doing}) say(IconData icon, String text, String short, Doing doing) => (icon: icon, text: text, short: short, doing: doing);
  const opens = (icon: Icons.downloading_rounded, text: 'Opens the film', short: 'Opening', doing: Doing.busy);
  final film = stand.film, h = p.here;
  if (film == null) return say(Icons.check_rounded, 'Here', 'Here', Doing.ready);
  if (h.film != film.id) {
    return switch (h.why) {
      'no' => say(Icons.remove_rounded, 'Does not watch this film', 'Not watching', Doing.away),
      'load' => opens,
      _ => say(Icons.more_horiz_rounded, 'Has not opened the film yet', 'Not opened', Doing.away),
    };
  }
  if (h.late) {
    if (h.why == 'no') return say(Icons.priority_high_rounded, 'Cannot play the film', 'Cannot play', Doing.bad);
    if (h.why == 'load') return opens;
    return stand.skip.contains(p.id) ? say(Icons.downloading_rounded, 'Catches up', 'Catches up', Doing.busy) : say(Icons.downloading_rounded, 'Download is behind', 'Behind', Doing.busy);
  }
  return h.fit == 'other' ? say(Icons.priority_high_rounded, 'Has another version of the film', 'Other version', Doing.bad) : say(Icons.check_rounded, 'Ready', 'Ready', Doing.ready);
}

String _got(Person p) => p.here.got >= 0 && p.here.got < 100 ? ' · ${p.here.got}%' : '';

/// The face with a ring that tells how they are doing.
class RingedFace extends StatelessWidget {
  const RingedFace(this.person, this.stand, {super.key, this.radius = 24});
  final Person person;
  final Stand stand;
  final double radius;

  @override
  Widget build(BuildContext context) {
    final state = stateOf(person, stand), c = Theme.of(context).colorScheme, got = person.here.got;
    final color = switch (state.doing) {
      Doing.ready => c.primary,
      Doing.busy => c.tertiary,
      Doing.away => c.outlineVariant,
      Doing.bad => c.error,
    };
    final on = switch (state.doing) {
      Doing.ready => c.onPrimary,
      Doing.busy => c.onTertiary,
      Doing.away => c.onSurface,
      Doing.bad => c.onError,
    };
    return SizedBox.square(
      dimension: radius * 2 + 10,
      child: Stack(
        alignment: Alignment.center,
        children: [
          Positioned.fill(
            child: state.doing == Doing.busy
                ? CircularProgressIndicator(strokeWidth: 3, color: color, backgroundColor: c.outlineVariant, value: got > 0 && got < 100 ? got / 100 : null)
                : DecoratedBox(
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: color, width: 3),
                    ),
                  ),
          ),
          Face(person, radius: radius),
          PositionedDirectional(
            end: 0,
            bottom: 0,
            child: Container(
              width: 20,
              height: 20,
              decoration: BoxDecoration(
                color: color,
                shape: BoxShape.circle,
                border: Border.all(color: c.surface, width: 2),
              ),
              child: Icon(state.icon, size: 13, color: on),
            ),
          ),
        ],
      ),
    );
  }
}

/// Everybody in the room side by side, and a place for one more.
class PeopleRow extends StatelessWidget {
  const PeopleRow(this.people, this.stand, {super.key, required this.onInvite, required this.onPeople});
  final List<Person> people;
  final Stand stand;
  final VoidCallback onInvite, onPeople;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    Widget seat(Widget top, String name, String under, String spoken, VoidCallback act) => MergeSemantics(
      child: Semantics(
        label: spoken,
        button: true,
        child: InkWell(
          onTap: act,
          borderRadius: BorderRadius.circular(cornerMedium),
          child: ExcludeSemantics(
            child: Container(
              constraints: BoxConstraints(minWidth: 76, maxWidth: MediaQuery.textScalerOf(context).scale(92)),
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 8),
              child: Column(
                children: [
                  top,
                  const SizedBox(height: 6),
                  Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, style: theme.textTheme.labelMedium),
                  Text(under, maxLines: 1, overflow: TextOverflow.ellipsis, style: theme.textTheme.bodySmall?.copyWith(fontSize: 12)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (final p in people)
            KeyedSubtree(key: ValueKey(p.id), child: seat(RingedFace(p, stand), p.me ? tr(context, 'You') : p.here.name, tr(context, stateOf(p, stand).short) + _got(p), '${p.here.name}, ${tr(context, stateOf(p, stand).text)}${_got(p)}', onPeople)),
          if (people.length < 8)
            seat(
              Container(
                width: 58,
                height: 58,
                decoration: BoxDecoration(shape: BoxShape.circle, color: theme.colorScheme.surfaceContainerHigh),
                child: Icon(Icons.person_add_alt_1_rounded, color: theme.colorScheme.primary),
              ),
              tr(context, 'Invite'),
              '',
              tr(context, 'Share the link'),
              onInvite, //
            ),
        ],
      ),
    );
  }
}

/// Somebody with all the words, for the list of everybody.
class PersonRow extends StatelessWidget {
  const PersonRow(this.person, this.stand, {super.key, this.end});
  final Person person;
  final Stand stand;
  final Widget? end;

  @override
  Widget build(BuildContext context) => MergeSemantics(
    child: ListTile(
      trailing: end,
      contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 2),
      leading: RingedFace(person, stand, radius: 20),
      title: Text(person.me ? tr(context, '{} (you)', person.here.name) : person.here.name, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: Text(tr(context, stateOf(person, stand).text) + _got(person)),
    ),
  );
}

/// A card with a title and something to do.
class Panel extends StatelessWidget {
  const Panel({super.key, required this.children, this.icon, this.title, this.bad = false});
  final IconData? icon;
  final String? title;
  final bool bad;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context), c = theme.colorScheme;
    return Semantics(
      liveRegion: bad,
      child: Container(
        width: double.infinity,
        margin: const EdgeInsets.fromLTRB(16, 12, 16, 0),
        padding: const EdgeInsets.all(16),
        decoration: BoxDecoration(
          color: c.surfaceContainer,
          borderRadius: BorderRadius.circular(20),
          border: bad ? Border.all(color: c.error, width: 1.5) : null,
        ),
        child: Material(
          type: MaterialType.transparency,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: 12,
            children: [
              if (title != null)
                Row(
                  spacing: 12,
                  children: [
                    if (icon != null) ExcludeSemantics(child: Icon(icon, size: 24, color: bad ? c.error : c.tertiary)),
                    Expanded(child: Text(title!, style: theme.textTheme.titleMedium)),
                  ],
                ),
              ...children,
            ],
          ),
        ),
      ),
    );
  }
}

/// What somebody did, between the lines of the chat.
String deed(BuildContext context, Line l) {
  const texts = {
    'play': '{} pressed play', 'pause': '{} paused', 'jump': '{} jumped to another place', 'speed': '{} changed the speed', //
    'film': '{} chose a film', 'go': '{} went on without waiting', 'came': '{} joined the room', 'left': '{} left the room',
  };
  return tr(context, texts[l.text] ?? '{}', l.name);
}

class Chat extends StatefulWidget {
  const Chat(this.watching, {super.key});
  final Watching watching;

  @override
  State<Chat> createState() => _ChatState();
}

class _ChatState extends State<Chat> {
  final _text = TextEditingController();
  final _focus = FocusNode();

  @override
  void dispose() {
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _send() {
    if (_text.text.trim().isEmpty) return;
    widget.watching.write(_text.text);
    _text.clear();
    _focus.requestFocus();
  }

  @override
  Widget build(BuildContext context) {
    final lines = widget.watching.room.lines, me = widget.watching.room.me;
    return Column(
      children: [
        Expanded(
          child: lines.isEmpty
              ? Center(
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.all(24),
                    child: Column(
                      spacing: 8,
                      children: [
                        ExcludeSemantics(child: Icon(Icons.chat_bubble_rounded, size: 32, color: Theme.of(context).colorScheme.surfaceContainerHighest)),
                        Text(tr(context, 'What you write here is seen by everyone in the room.'), textAlign: TextAlign.center, style: Theme.of(context).textTheme.bodySmall),
                      ],
                    ),
                  ),
                )
              : ListView.builder(
                  reverse: true,
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
                  itemCount: lines.length,
                  itemBuilder: (context, back) {
                    final i = lines.length - 1 - back, l = lines[i], before = i > 0 ? lines[i - 1] : null;
                    if (l.did) return _Deed(deed(context, l));
                    final after = i + 1 < lines.length ? lines[i + 1] : null;
                    return _Bubble(l, own: l.by == me, follows: before != null && !before.did && before.by == l.by, last: after == null || after.did || after.by != l.by);
                  },
                ),
        ),
        Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(12, 6, 8, 8),
          child: Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _text,
                  focusNode: _focus,
                  maxLength: 1000,
                  minLines: 1,
                  maxLines: 4,
                  textInputAction: TextInputAction.send,
                  onSubmitted: (_) => _send(),
                  decoration: InputDecoration(
                    hintText: tr(context, 'Write a message'),
                    counterText: '',
                    isDense: true,
                    contentPadding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                    border: OutlineInputBorder(borderRadius: BorderRadius.circular(26), borderSide: BorderSide.none),
                    focusedBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(26),
                      borderSide: BorderSide(color: Theme.of(context).colorScheme.primary, width: 1.5),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              ValueListenableBuilder(
                valueListenable: _text,
                builder: (context, text, _) => IconButton.filled(onPressed: text.text.trim().isEmpty ? null : _send, tooltip: tr(context, 'Send'), constraints: const BoxConstraints(minWidth: 48, minHeight: 48), icon: const Icon(Icons.send_rounded, size: 22)),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _Deed extends StatelessWidget {
  const _Deed(this.text);
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: Text(text, textAlign: TextAlign.center, style: Theme.of(context).textTheme.bodySmall?.copyWith(fontSize: 12.5)),
  );
}

class _Bubble extends StatelessWidget {
  const _Bubble(this.line, {required this.own, required this.follows, required this.last});
  final Line line;

  /// Whether the same person wrote the line before it, and whether nobody of them wrote one after it.
  final bool own, follows, last;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context), colors = theme.colorScheme;
    const round = Radius.circular(20), sharp = Radius.circular(6);
    final bubble = DecoratedBox(
      decoration: BoxDecoration(
        color: own ? colors.primary : colors.surfaceContainerHigh,
        borderRadius: BorderRadiusDirectional.only(topStart: own || !follows ? round : sharp, topEnd: own && follows ? sharp : round, bottomStart: own || last ? round : sharp, bottomEnd: own && !last ? sharp : round),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
        child: Text(
          line.text,
          textDirection: wayOf(line.text),
          style: theme.textTheme.bodyLarge?.copyWith(fontSize: 15.5, height: 1.4, color: own ? colors.onPrimary : colors.onSurface),
        ),
      ),
    );
    return MergeSemantics(
      child: Align(
        alignment: own ? AlignmentDirectional.centerEnd : AlignmentDirectional.centerStart,
        child: Padding(
          padding: EdgeInsets.only(top: follows ? 3 : 12),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.end,
            spacing: 8,
            children: [
              if (!own) last ? Face((id: line.by, here: Here(name: line.name), me: false, trip: null), radius: 14) : const SizedBox(width: 28),
              Flexible(
                child: Column(
                  crossAxisAlignment: own ? CrossAxisAlignment.end : CrossAxisAlignment.start,
                  children: [
                    if (!own && !follows)
                      Padding(
                        padding: const EdgeInsets.fromLTRB(6, 0, 6, 3),
                        child: Text(line.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: theme.textTheme.bodySmall),
                      ),
                    ConstrainedBox(
                      constraints: BoxConstraints(maxWidth: (MediaQuery.sizeOf(context).width * 0.75).clamp(0, 320)),
                      child: bubble,
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
