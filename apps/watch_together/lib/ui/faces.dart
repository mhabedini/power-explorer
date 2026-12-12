/// The faces of the people of a room beside the film, and the buttons of the talk. The talk itself is in
/// `lib/room/call.dart`.
library;

import 'dart:math';

import 'package:flutter/material.dart';

import '../room/call.dart';
import '../room/room.dart';
import 'look.dart';
import 'parts.dart';
import 'words.dart';

/// How the user wants to see the others.
class Layout extends ChangeNotifier {
  bool _grid = false;
  String? _large;

  /// A grid beside or under the film, in place of small tiles.
  bool get grid => _grid;

  /// Who takes the place of the film. The film is a tile then.
  String? get large => _large;

  void setGrid(bool on) {
    _grid = on;
    _large = null;
    notifyListeners();
  }

  void setLarge(String? id) {
    _large = id;
    notifyListeners();
  }
}

const _speaking = Color(0xFF6CCB5F), _ground = Color(0xFF2A2340);

/// The camera of somebody, or their letter.
class FacePicture extends StatelessWidget {
  const FacePicture(this.call, this.person, {super.key, this.whole = false});
  final Call call;
  final Person person;

  /// All of the picture is to be seen, and not only what fills the place.
  final bool whole;

  @override
  Widget build(BuildContext context) {
    final seen = call.seen(person.id);
    if (!(person.here.call?.cam ?? false) || !seen.hasPicture) {
      return LayoutBuilder(
        // The name stands under it.
        builder: (context, room) => Align(alignment: const Alignment(0, -0.35), child: Face(person, radius: (room.biggest.shortestSide * 0.25).clamp(14, 56))),
      );
    }
    return FittedBox(
      fit: whole ? BoxFit.contain : BoxFit.cover,
      clipBehavior: Clip.hardEdge,
      child: SizedBox.fromSize(
        size: seen.size,
        child: Texture(textureId: seen.texture!),
      ),
    );
  }
}

/// A tile. A touch makes it large, and a long one mutes.
class FaceTile extends StatelessWidget {
  const FaceTile(this.call, this.person, {super.key, this.onLarge});
  final Call call;
  final Person person;
  final VoidCallback? onLarge;

  @override
  Widget build(BuildContext context) {
    final seen = call.seen(person.id), silent = seen.muted || !(person.here.call?.mic ?? false), name = person.me ? tr(context, 'You') : person.here.name;
    final words = [name, if (seen.muted) tr(context, 'Muted for you') else if (silent) tr(context, 'Microphone off')];
    return MergeSemantics(
      child: Semantics(
        label: words.join(', '),
        button: onLarge != null,
        hint: onLarge == null ? null : tr(context, 'Make large'),
        child: ExcludeSemantics(
          child: Material(
            color: _ground,
            clipBehavior: Clip.antiAlias,
            borderRadius: BorderRadius.circular(cornerSmall),
            child: Stack(
              fit: StackFit.expand,
              children: [
                FacePicture(call, person),
                Align(
                  alignment: AlignmentDirectional.bottomStart,
                  child: Container(
                    margin: const EdgeInsets.all(5),
                    padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                    decoration: BoxDecoration(color: const Color(0xB3000000), borderRadius: BorderRadius.circular(7)),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      spacing: 4,
                      children: [
                        if (silent) Icon(seen.muted ? Icons.volume_off_rounded : Icons.mic_off_rounded, size: 13, color: Colors.white),
                        Flexible(
                          child: Text(
                            name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            textScaler: MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.3),
                            style: const TextStyle(color: Colors.white, fontSize: 12, height: 1.4, fontWeight: FontWeight.w600),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
                AnimatedContainer(
                  duration: moving(context, 120),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(cornerSmall),
                    border: Border.all(color: seen.speaks ? _speaking : const Color(0x33FFFFFF), width: seen.speaks ? 3 : 1),
                  ),
                ),
                InkWell(onTap: onLarge, onLongPress: person.me ? null : () => call.mute(person.id, !seen.muted)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The film as a tile, while somebody has its place.
class _FilmTile extends StatelessWidget {
  const _FilmTile(this.film, this.onTap);
  final Widget film;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    label: tr(context, 'Make the film large again'),
    child: Material(
      color: Colors.black,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(cornerSmall),
        side: const BorderSide(color: Color(0x80FFFFFF)),
      ),
      child: Stack(fit: StackFit.expand, children: [film, InkWell(onTap: onTap)]),
    ),
  );
}

/// All tiles, for whichever place there is.
class FaceTiles extends StatelessWidget {
  const FaceTiles(this.call, this.layout, {super.key, this.film, this.mayLarge = true, required this.kind});
  final Call call;
  final Layout layout;

  /// The picture of the film, for when it is a tile.
  final Widget? film;

  /// Not over the player of YouTube, which has to stay in sight.
  final bool mayLarge;
  final TilesKind kind;

  @override
  Widget build(BuildContext context) {
    final large = mayLarge ? layout.large : null;
    final tiles = [
      if (large != null && film != null) _FilmTile(film!, () => layout.setLarge(null)),
      for (final p in call.faces)
        if (p.id != large) FaceTile(call, p, key: ValueKey(p.id), onLarge: mayLarge ? () => layout.setLarge(p.id) : null),
    ];
    switch (kind) {
      case TilesKind.row:
        return SizedBox(
          height: 84,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 16),
            itemCount: tiles.length,
            separatorBuilder: (_, _) => const SizedBox(width: 8),
            itemBuilder: (_, i) => AspectRatio(aspectRatio: 4 / 3, child: tiles[i]),
          ),
        );
      case TilesKind.over:
        return LayoutBuilder(
          builder: (context, room) {
            final width = (room.maxWidth * 0.17).clamp(92.0, 168.0);
            // They stand on the ground, and those that do not fit go up.
            return SingleChildScrollView(
              reverse: true,
              child: Align(
                alignment: AlignmentDirectional.bottomEnd,
                child: Wrap(
                  alignment: WrapAlignment.end,
                  spacing: 8,
                  runSpacing: 8,
                  children: [for (final t in tiles) SizedBox(width: width, height: width * 3 / 4, child: t)],
                ),
              ),
            );
          },
        );
      case TilesKind.grid:
        return LayoutBuilder(
          builder: (context, room) {
            final high = room.maxHeight.isFinite;
            const gap = 8.0;
            double widthWith(int columns) {
              final rows = (tiles.length / columns).ceil(), across = (room.maxWidth - (columns - 1) * gap) / columns;
              return high ? min(across, (room.maxHeight - (rows - 1) * gap) / rows * 4 / 3) : across;
            }

            var columns = 1;
            for (var c = 2; c <= tiles.length; c++) {
              if (high ? widthWith(c) > widthWith(columns) : c == 2) columns = c;
            }
            final width = max(48.0, widthWith(columns).floorToDouble());
            return Center(
              child: Wrap(
                alignment: WrapAlignment.center,
                spacing: gap,
                runSpacing: gap,
                children: [for (final t in tiles) SizedBox(width: width, height: width * 3 / 4, child: t)],
              ),
            );
          },
        );
    }
  }
}

enum TilesKind { row, over, grid }

/// The microphone, the camera, the faces, and how they are shown. What is off is struck through, so that not only a
/// colour tells it.
List<Widget> talkButtons(BuildContext context, Call call, Layout layout, {required bool dark, VoidCallback? stir}) {
  final c = Theme.of(context).colorScheme, some = call.faces.isNotEmpty;
  Widget button(IconData icon, String text, bool lit, VoidCallback act) => IconButton(
    onPressed: () {
      act();
      stir?.call();
    },
    isSelected: lit,
    tooltip: tr(context, text),
    // On the film the round ground is smaller than what can be touched, so that two of them do not melt together.
    constraints: BoxConstraints(minWidth: dark ? 40 : 48, minHeight: dark ? 40 : 48),
    padding: EdgeInsets.zero,
    style: dark
        ? IconButton.styleFrom(foregroundColor: lit ? const Color(0xFF1C1338) : Colors.white, backgroundColor: lit ? Colors.white : Colors.transparent)
        : IconButton.styleFrom(foregroundColor: lit ? c.onPrimary : c.onSurface, backgroundColor: lit ? c.primary : c.surfaceContainerHigh),
    icon: Icon(icon, size: 24),
  );
  return [
    button(call.mic ? Icons.mic_rounded : Icons.mic_off_rounded, call.mic ? 'Turn your microphone off' : 'Turn your microphone on', call.mic, () => call.setMic(!call.mic)),
    button(call.cam ? Icons.videocam_rounded : Icons.videocam_off_rounded, call.cam ? 'Turn your camera off' : 'Turn your camera on', call.cam, () => call.setCam(!call.cam)),
    button(call.sees ? Icons.visibility_rounded : Icons.visibility_off_rounded, call.sees ? 'Hide the faces. You still hear everyone.' : 'Show the faces', false, () => call.setSees(!call.sees)),
    if (some) button(layout.grid ? Icons.view_carousel_rounded : Icons.grid_view_rounded, layout.grid ? 'Small tiles' : 'A grid beside the film', false, () => layout.setGrid(!layout.grid)),
  ];
}
