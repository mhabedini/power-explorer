// For trying the talk on a phone, without its microphone and camera: `flutter build apk -t tool/talk.dart`. It opens the
// room of the link that started it, turns on made-up ones, and writes down each second how it goes.
import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:watch_together/media/player.dart';
import 'package:watch_together/room/call.dart';
import 'package:watch_together/room/keys.dart';
import 'package:watch_together/room/net.dart';
import 'package:watch_together/room/room.dart';
import 'package:watch_together/room/watching.dart';
import 'package:watch_together/room/wire.dart';
import 'package:watch_together/ui/look.dart';
import 'package:watch_together/ui/room_page.dart';

/// Counts what goes through.
class Counted extends AndroidMachine {
  int sounds = 0, pictures = 0, keys = 0, bytes = 0, lost = 0, sent = 0, sentBytes = 0;
  static final _to = File('/sdcard/Android/data/app.windowstoolbox.watch_together/files/talk.bin');
  int _written = 0;
  @override
  set onPacked(void Function(int, int, Uint8List)? f) => super.onPacked = f == null ? null : (what, turn, b) {
        sent++;
        sentBytes += b.length;
        // Every one with its kind and length, when there is a folder for it.
        if (_to.parent.existsSync() && _written < 4 << 20) {
          _to.writeAsBytesSync([what, b.length >> 16, b.length >> 8 & 255, b.length & 255, ...b], mode: FileMode.append);
          _written += b.length;
        }
        f(what, turn, b);
      };
  @override
  void take(int what, int turn, int who, Uint8List b) {
    what == sound ? (b.isEmpty ? lost++ : sounds++) : pictures++;
    if (what == keyPicture) keys++;
    bytes += b.length;
    super.take(what, turn, who, b);
  }
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  final link = await Device.firstLink() ?? '', secret = Secret.read(link) ?? Secret.random();
  final room = Room(secret, 'Phone'), player = NativePlayer(), machine = Counted(), call = Call(room, machine), w = Watching(room, player, near: Secret.near(link), call: call);
  unawaited(w.net.open());
  unawaited(Device.hold(true));
  await call.setMic(true, madeUp: true);
  await call.setCam(true, madeUp: true);
  // Without a computer that answers, a second one here sends everything back.
  if (link.isEmpty) {
    final other = Room(secret, 'Echo');
    other.here = other.here.withCall((mic: true, cam: true, see: true));
    other.onMedia = other.sendMediaTo;
    await RoomNet(other).open();
  }
  Timer.periodic(const Duration(seconds: 1), (_) {
    final others = [for (final p in room.people) if (!p.me) '${p.trip}ms ${call.seen(p.id).speaks ? 'speaks' : 'quiet'} ${call.seen(p.id).size.width.round()}x${call.seen(p.id).size.height.round()}'];
    // ignore: avoid_print
    print('TALK sent ${machine.sent} ${machine.sentBytes ~/ 125}kbit got ${machine.sounds} sounds ${machine.pictures} pictures ${machine.keys} keys ${machine.lost} lost ${machine.bytes ~/ 125}kbit $others mine ${call.seen(room.me).texture} ${call.trouble}');
    machine
      ..sent = 0
      ..sentBytes = 0
      ..sounds = 0
      ..pictures = 0
      ..keys = 0
      ..lost = 0
      ..bytes = 0;
  });
  runApp(MaterialApp(debugShowCheckedModeBanner: false, theme: look(Brightness.dark), localizationsDelegates: GlobalMaterialLocalizations.delegates, home: RoomPage(w)));
}
