import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:watch_together/main.dart';
import 'package:watch_together/media/tube.dart';
import 'package:watch_together/media/tube_view.dart';
import 'package:watch_together/room/call.dart';
import 'package:watch_together/room/door.dart' as door;
import 'package:watch_together/room/keys.dart' hide same;
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';
import 'package:watch_together/room/watching.dart';
import 'package:watch_together/ui/door.dart';
import 'package:watch_together/ui/faces.dart';
import 'package:watch_together/ui/look.dart';
import 'package:watch_together/ui/parts.dart';
import 'package:watch_together/ui/room_page.dart';
import 'package:watch_together/ui/words.dart';

import 'call_test.dart' show FakeMachine;
import 'media_test.dart' show FakePlayer;
import 'tube_test.dart' show FakeSight;

/// With `PICTURES` set to a folder, each page is saved there as a picture.
final _folder = Platform.environment['PICTURES'];

Future<void> _picture(WidgetTester t, String name) async {
  if (_folder == null) return;
  final layer = t.renderObject<RenderRepaintBoundary>(find.byKey(const ValueKey('all')));
  await t.runAsync(() async {
    final image = await layer.toImage(pixelRatio: 1.5), bytes = await image.toByteData(format: ui.ImageByteFormat.png);
    await File('$_folder/$name.png').writeAsBytes(bytes!.buffer.asUint8List());
  });
}

/// A friend in the same room, without a network: every packet goes over at once.
void _join(Room a, Room b, {bool home = false, int from = 2}) {
  final (at, bt) = home ? (_here(5001), _here(5002)) : (readAtFor(1), readAtFor(from));
  a.tryAt(bt, clock());
  for (var i = 0; i < 120; i++) {
    final now = clock() + i * 40;
    for (final (_, p) in a.tick(now)) {
      b.hear(at, p, now);
    }
    for (final (_, p) in b.tick(now)) {
      a.hear(bt, p, now);
    }
  }
}

({InternetAddress ip, int port}) _here(int port) => (ip: InternetAddress.loopbackIPv4, port: port);
({InternetAddress ip, int port}) readAtFor(int i) => (ip: InternetAddress('10.9.9.$i'), port: 5000);

Widget _app(Widget home, {bool farsi = false, bool dark = false}) => RepaintBoundary(
      key: const ValueKey('all'),
      child: MaterialApp(
        debugShowCheckedModeBanner: false,
        locale: Locale(farsi ? 'fa' : 'en'),
        supportedLocales: const [Locale('en'), Locale('fa')],
        localizationsDelegates: GlobalMaterialLocalizations.delegates,
        theme: look(dark ? Brightness.dark : Brightness.light),
        home: home,
      ),
    );

void main() {
  setUpAll(() async {
    // With the letters of the app itself, as those of the tests are wide boxes. The symbols are only for the pictures.
    final flutter = _folder == null ? null : Platform.environment['FLUTTER_ROOT'];
    for (final (name, path) in [('Vazirmatn', 'fonts/Vazirmatn.ttf'), if (flutter != null) ('MaterialIcons', '$flutter/bin/cache/artifacts/material_fonts/MaterialIcons-Regular.otf')]) {
      await (FontLoader(name)..addFont(File(path).readAsBytes().then((b) => ByteData.sublistView(b)))).load();
    }
  });
  setUp(() => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(const MethodChannel('watch_together/film'), (_) async => null));

  void size(WidgetTester t, double w, double h) {
    t.view.devicePixelRatio = 1;
    t.view.physicalSize = Size(w, h);
    addTearDown(t.view.reset);
  }

  testWidgets('the first page says what is wrong with a link', (t) async {
    size(t, 375, 720);
    await t.pumpWidget(const RepaintBoundary(key: ValueKey('all'), child: WatchTogether(locale: Locale('en'))));
    await t.pump();
    await _picture(t, 'door');
    await t.enterText(find.byType(TextField).last, 'https://example.com');
    await t.pump();
    await t.ensureVisible(find.text('Join'));
    await t.tap(find.text('Join'));
    await t.pump();
    expect(find.textContaining('This is not a room link'), findsOneWidget);
    await t.tap(find.text('فارسی'));
    await t.pump();
    expect(find.text('تماشای باهم'), findsOneWidget);
    expect(Directionality.of(t.element(find.byType(TextField).first)), TextDirection.rtl);
  });

  for (final (name, w, h, fa, dark, scale) in [('phone', 375.0, 720.0, false, false, 1.0), ('phone-fa-dark', 375.0, 720.0, true, true, 1.0), ('turned', 780.0, 375.0, false, true, 1.0), ('tablet', 1100.0, 760.0, false, true, 1.0), ('large-text', 375.0, 720.0, false, false, 2.0)]) {
    testWidgets('a room fits on $name', (t) async {
      size(t, w, h);
      t.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(t.platformDispatcher.clearTextScaleFactorTestValue);
      final secret = Secret.random(), sara = Room(secret, 'Sara'), player = FakePlayer();
      final watching = Watching(Room(secret, 'Mina'), player);
      await t.pumpWidget(_app(RoomPage(watching), farsi: fa, dark: dark));
      await _picture(t, '$name-1-alone');
      _join(watching.room, sara);
      const link = 'https://example.com/films/The%20Garden.mp4';
      sara.offer(const Film(kind: Source.web, name: 'The Garden.mp4', len: 2765, link: link), 0, true, clock());
      sara.write('Ready when you are!', clock());
      sara.write('سلام، من آماده‌ام', clock());
      _join(watching.room, sara);
      watching.net.onNews!();
      await t.pump(const Duration(milliseconds: 100));
      expect(find.text(link), findsOneWidget, reason: 'the address is in sight');
      expect(player.source, isNull, reason: 'nothing opens by itself');
      await _picture(t, '$name-2-asked');
      player.length = 2765;
      final open = find.text(fa ? farsi['Open the link']! : 'Open the link');
      await t.ensureVisible(open);
      await t.pump();
      await t.tap(open);
      await t.pump(const Duration(milliseconds: 200));
      expect(player.source, link);
      watching.write('No hurry, I am still making tea');
      await t.pump(const Duration(milliseconds: 200));
      await _picture(t, '$name-3-film');
      expect(watching.shares, isTrue);
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox());
      await t.runAsync(watching.close);
    });
  }

  for (final (name, w, h, fa, scale) in [('small', 320.0, 568.0, false, 1.0), ('phone', 375.0, 720.0, true, 1.0), ('large-text', 375.0, 720.0, false, 2.0), ('turned', 780.0, 375.0, false, 1.0), ('tablet', 1100.0, 760.0, false, 1.0)]) {
    testWidgets('nothing covers the player of YouTube on $name', (t) async {
      size(t, w, h);
      t.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(t.platformDispatcher.clearTextScaleFactorTestValue);
      final secret = Secret.random(), sara = Room(secret, 'Sara'), sight = FakeSight();
      final watching = Watching(Room(secret, 'Mina'), AnyPlayer(FakePlayer(), () => TubePlayer(sight)));
      await t.pumpWidget(_app(RoomPage(watching), farsi: fa));
      _join(watching.room, sara);
      await watching.offerLink('https://youtu.be/dQw4w9WgXcQ');
      await t.pump(const Duration(milliseconds: 100));
      expect(find.byType(TubeView), findsOneWidget, reason: 'it loads only in sight');
      sight.state = 1;
      for (var i = 0; i < 3; i++) {
        sight.go();
        await t.pump(const Duration(milliseconds: 110));
      }
      expect(watching.shares, isTrue);
      expect(find.text(fa ? 'در انتظار Sara' : 'Waiting for Sara'), findsWidgets);
      final film = t.getRect(find.byType(TubeView));
      expect((film.width >= 200, film.height >= 200), (true, true), reason: '$film');
      for (final part in find.byType(IconButton).evaluate().followedBy(find.byType(Slider).evaluate())) {
        expect(t.getRect(find.byWidget(part.widget)).deflate(1).overlaps(film), isFalse);
      }
      await _picture(t, 'tube-$name');
      if (h > w) {
        t.view.viewInsets = const FakeViewPadding(bottom: 250);
        await t.pump();
        expect(find.byType(Slider), findsNothing);
      }
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox());
      await t.runAsync(watching.close);
      watching.player.dispose();
    });
  }

  for (final (name, fa, dark) in [('en', false, false), ('fa', true, true)]) {
    testWidgets('the sheets and a film from home, $name', (t) async {
      size(t, 375, 720);
      final secret = Secret.random(), sara = Room(secret, 'Sara', local: true), watching = Watching(Room(secret, 'Mina', local: true), FakePlayer());
      String say(String text, [String? value]) => (fa ? farsi[text]! : text).replaceFirst('{}', value ?? '{}');
      Future<void> settle() async {
        for (var i = 0; i < 5; i++) {
          await t.pump(const Duration(milliseconds: 120));
        }
      }

      await t.pumpWidget(_app(RoomPage(watching), farsi: fa, dark: dark));
      await t.tap(find.text(say('Choose a film')));
      await settle();
      await _picture(t, 'sheet-$name-choose');
      await t.tap(find.text(say('A link or a magnet link')));
      await settle();
      await t.enterText(find.byType(TextField), 'no link');
      await t.tap(find.text(say('Open')));
      await settle();
      expect(find.text(say('This is not a link that can be played.')), findsOneWidget);
      await _picture(t, 'sheet-$name-link');
      Navigator.of(t.element(find.byType(TextField))).pop();
      await settle();
      _join(watching.room, sara, home: true);
      sara.offer(const Film(kind: Source.file, name: 'Our summer.mkv', len: 2765), 0, true, clock());
      sara.report(film: sara.stand.film!.id, fit: 'same', now: clock());
      _join(watching.room, sara, home: true);
      watching.net.onNews!();
      await settle();
      expect(find.text(say('Choose my copy')), findsOneWidget);
      expect(find.textContaining(say('Send it to devices at home')), findsOneWidget, reason: 'the way without a copy is told');
      await _picture(t, 'home-$name-hint');
      sara.giveAt(40000);
      _join(watching.room, sara, home: true);
      watching.net.onNews!();
      await settle();
      expect(find.text(say('Get it from {}', 'Sara')), findsOneWidget);
      await _picture(t, 'home-$name-given');
      await t.tap(find.byTooltip(say('Options of the room')));
      await settle();
      await t.tap(find.text(say('Send it to devices at home')));
      await settle();
      expect(watching.mayGive, isTrue);
      await _picture(t, 'sheet-$name-options');
      Navigator.of(t.element(find.byType(SwitchListTile).first)).pop();
      await settle();
      await t.tap(find.text('Sara').first);
      await settle();
      expect(find.byType(PersonRow), findsNWidgets(2));
      await _picture(t, 'sheet-$name-people');
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox());
      await t.runAsync(watching.close);
    });
  }

  testWidgets('the first page on a wide screen', (t) async {
    for (final (name, w, h) in [('turned', 780.0, 375.0), ('tablet', 1100.0, 760.0), ('small', 320.0, 568.0)]) {
      size(t, w, h);
      await t.pumpWidget(const RepaintBoundary(key: ValueKey('all'), child: WatchTogether(locale: Locale('en'))));
      await t.pump();
      await _picture(t, 'door-$name');
      expect(t.takeException(), isNull);
    }
  });

  for (final (name, fa, dark) in [('en', false, false), ('fa', true, true)]) {
    testWidgets('rooms at home are found and guests are let in, $name', (t) async {
      size(t, 375, 860);
      String say(String text, [String? value]) => (fa ? farsi[text]! : text).replaceFirst('{}', value ?? '{}');
      late door.Finder finder;
      await t.pumpWidget(_app(Door(farsi: fa, onLanguage: () {}, find: (news) => finder = door.Finder(news, local: true)), farsi: fa, dark: dark));
      expect(find.text(say('Rooms at home')), findsNothing);
      finder.rooms.add((tag: Uint8List(8), name: 'Sara', people: 1, at: _here(5001), seen: clock()));
      finder.onNews();
      await t.pumpAndSettle();
      await t.ensureVisible(find.text(say('Join')));
      await t.pumpAndSettle();
      await _picture(t, 'near-$name-found');
      await t.tap(find.text(say('Join')));
      finder.asking!
        ..state = door.Asking.waits
        ..code = 417;
      finder.onNews();
      await t.pump(const Duration(milliseconds: 300));
      await t.pump(const Duration(milliseconds: 300));
      expect(find.text(say('They see this number too: {}', '0417')), findsOneWidget);
      await _picture(t, 'near-$name-asking');
      finder.asking!.state = door.Asking.no;
      finder.onNews();
      await t.pump(const Duration(milliseconds: 300));
      expect(find.text(say('They did not let you in.')), findsOneWidget);
      await t.tap(find.text(say('Close')));
      await t.pumpAndSettle();

      final room = Room(Secret.random(), 'Mina', local: true), watching = Watching(room, FakePlayer());
      await t.pumpWidget(_app(RoomPage(watching), farsi: fa, dark: dark));
      await t.ensureVisible(find.byType(Switch));
      await t.tap(find.byType(Switch));
      await t.pump();
      expect(room.door.isOpen, isTrue);
      final which = Uint8List(160)..setAll(0, 'WTQ1'.codeUnits), tag = room.door.hear(_here(6001), which, clock(), name: 'Mina', people: 1, secret: room.secret, local: true).single.sublist(4, 12);
      room.hear(_here(6001), Uint8List.fromList([...'WTA1'.codeUnits, ...tag, ...List.filled(31, 7), 9, ...'Reza'.codeUnits]), clock());
      watching.net.onNews!();
      await t.pump(const Duration(milliseconds: 300));
      expect(find.text(say('{} wants to join', 'Reza')), findsOneWidget);
      await _picture(t, 'near-$name-guest');
      await t.tap(find.text(say('Let them in')));
      await t.pump();
      expect(find.text(say('{} wants to join', 'Reza')), findsNothing);
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox());
      await t.runAsync(watching.close);
    });
  }

  testWidgets('while one writes, the chat has the room', (t) async {
    size(t, 360, 720);
    final secret = Secret.random(), sara = Room(secret, 'Sara'), watching = Watching(Room(secret, 'Mina'), FakePlayer());
    await t.pumpWidget(_app(RoomPage(watching)));
    _join(watching.room, sara);
    sara.write('Are you there?', clock());
    _join(watching.room, sara);
    watching.net.onNews!();
    await t.pump();
    expect(find.byType(RingedFace), findsNWidgets(2));
    await t.enterText(find.byType(TextField), 'Yes, I');
    t.view.viewInsets = const FakeViewPadding(bottom: 300);
    await t.pump();
    expect(find.byType(RingedFace), findsNothing);
    expect(find.text('Yes, I'), findsOneWidget, reason: 'what was written stays');
    expect(find.text('Are you there?').hitTestable(), findsOneWidget);
    t.view.viewInsets = FakeViewPadding.zero;
    await t.pump();
    expect(find.byType(RingedFace), findsNWidgets(2));
    expect(find.text('Yes, I'), findsOneWidget);
    await t.pumpWidget(const SizedBox());
    await t.runAsync(watching.close);
  });

  for (final (name, w, h, fa, dark, scale) in [('phone', 375.0, 720.0, false, true, 1.0), ('phone-fa', 375.0, 720.0, true, false, 1.0), ('small', 320.0, 568.0, false, true, 1.0), ('turned', 780.0, 375.0, false, true, 1.0), ('turned-small-fa', 568.0, 320.0, true, true, 1.0), ('tablet', 1100.0, 760.0, false, false, 1.0), ('large-text', 375.0, 720.0, false, true, 2.0)]) {
    testWidgets('faces have their place on $name', (t) async {
      size(t, w, h);
      t.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(t.platformDispatcher.clearTextScaleFactorTestValue);
      final secret = Secret.random(), sara = Room(secret, 'Sara'), reza = Room(secret, 'Reza'), room = Room(secret, 'Mina'), machine = FakeMachine(), call = Call(room, machine);
      final watching = Watching(room, FakePlayer()..length = 2765, call: call);
      sara.here = sara.here.withCall((mic: true, cam: true, see: true));
      reza.here = reza.here.withCall((mic: false, cam: true, see: true));
      _join(room, sara);
      _join(room, reza, from: 3);
      await t.pumpWidget(_app(RoomPage(watching), farsi: fa, dark: dark));
      await watching.offerLink('https://example.com/films/garden.mp4');
      await t.pump(const Duration(milliseconds: 200));
      expect(watching.shares, isTrue);
      call.setSees(true);
      await t.pump();
      expect(find.byType(FaceTile), findsNWidgets(2));
      expect(find.byTooltip(fa ? farsi['Turn your camera on']! : 'Turn your camera on'), findsOneWidget);
      await _picture(t, 'faces-$name-1-tiles');
      call.mute(sara.me, true);
      expect(machine.told.last.$1, 'mute');
      await t.tap(find.byTooltip(fa ? farsi['A grid beside the film']! : 'A grid beside the film'), warnIfMissed: false);
      await t.pump(const Duration(milliseconds: 300));
      await _picture(t, 'faces-$name-2-grid');
      final tile = find.byType(FaceTile).first;
      await t.ensureVisible(tile);
      await t.pump();
      await t.tap(tile);
      await t.pump(const Duration(milliseconds: 300));
      expect(find.byType(FaceTile), findsOneWidget, reason: 'one is large');
      await _picture(t, 'faces-$name-3-large');
      call.setSees(false);
      await t.pump(const Duration(milliseconds: 300));
      expect(find.byType(FaceTile), findsNothing);
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox());
      await t.runAsync(watching.close);
    });
  }

  test('every text has its Farsi', () {
    final missing = <String>{};
    for (final f in [...Directory('lib/ui').listSync(), File('lib/room/watching.dart'), File('lib/room/call.dart'), File('android/app/src/main/kotlin/app/windowstoolbox/watch_together/Talk.kt'), File('lib/room/keys.dart'), File('lib/room/give.dart'), File('lib/media/torrent.dart'), File('lib/media/tube.dart')].whereType<File>().where((f) => !f.path.endsWith('words.dart'))) {
      final source = f.readAsStringSync();
      for (final m in RegExp(r"'((?:[^'\\\n]|\\.)*)'|" r'"([^"\n]*)"').allMatches(source.replaceAll(RegExp('//.*'), ''))) {
        final text = m[1] ?? m[2]!;
        if (RegExp(r'^[A-Z{][A-Za-z{}].* ').hasMatch(text) && !text.contains(r'$') && !farsi.containsKey(text) && text != 'BitTorrent protocol') missing.add(text);
      }
      for (final m in RegExp(r"(?:tr\(context, |say\([\w.]+, )'([^']+)'").allMatches(source)) {
        if (!farsi.containsKey(m[1])) missing.add(m[1]!);
      }
    }
    expect(missing, isEmpty);
  });

  test('both of Apple have the same player', () => expect(File('ios/Runner/FilmPlayer.swift').readAsStringSync(), File('macos/Runner/FilmPlayer.swift').readAsStringSync()));
}
