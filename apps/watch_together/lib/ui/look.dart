/// How the app looks: a small cinema. The screen glows, the room around it is dark or light as the device wants it, and
/// the warm colour stands only where the film is or something is to be seen.
library;

import 'dart:math';

import 'package:flutter/material.dart';

/// White reads well on all of them. The same as in the Windows program.
const faces = [Color(0xFF0F6CBD), Color(0xFF9A0089), Color(0xFF0E700E), Color(0xFF8E562E), Color(0xFF5C2E91), Color(0xFF005E6A), Color(0xFFA4262C), Color(0xFF4F5B66)];

/// Round corners, from the small to the large.
const cornerSmall = 12.0, cornerMedium = 16.0, cornerLarge = 24.0;

const _dark = (
  back: Color(0xFF130F20), low: Color(0xFF1A152B), card: Color(0xFF211A37), high: Color(0xFF2C2447), highest: Color(0xFF382F57), //
  ink: Color(0xFFF2EEFF), quiet: Color(0xFFBDB4D6), line: Color(0xFF3D3459), main: Color(0xFFB9A5FF), onMain: Color(0xFF1C0B54), warm: Color(0xFFFF8F6B), onWarm: Color(0xFF3A0D00), //
);
const _light = (
  back: Color(0xFFFBF9FF), low: Color(0xFFF6F2FF), card: Color(0xFFF0EBFD), high: Color(0xFFE7DFFB), highest: Color(0xFFDCD2F6), //
  ink: Color(0xFF1B1430), quiet: Color(0xFF574E70), line: Color(0xFFD6CCF0), main: Color(0xFF5A32D6), onMain: Colors.white, warm: Color(0xFFC0360E), onWarm: Colors.white, //
);

ThemeData look(Brightness b) {
  final c = b == Brightness.dark ? _dark : _light;
  final colors = ColorScheme.fromSeed(seedColor: const Color(0xFF6B4FD8), brightness: b).copyWith(
    primary: c.main, onPrimary: c.onMain, tertiary: c.warm, onTertiary: c.onWarm, //
    surface: c.back, onSurface: c.ink, onSurfaceVariant: c.quiet, outlineVariant: c.line, //
    surfaceContainerLowest: c.back, surfaceContainerLow: c.low, surfaceContainer: c.card, surfaceContainerHigh: c.high, surfaceContainerHighest: c.highest, //
    secondaryContainer: c.high, onSecondaryContainer: c.ink, surfaceTint: Colors.transparent, //
  );
  final button = RoundedRectangleBorder(borderRadius: BorderRadius.circular(cornerMedium));
  const size = Size(64, 52), inside = EdgeInsets.symmetric(horizontal: 20, vertical: 12);
  const words = TextStyle(fontFamily: 'Vazirmatn', fontSize: 15, fontWeight: FontWeight.w600);
  final base = ThemeData(colorScheme: colors, fontFamily: 'Vazirmatn', scaffoldBackgroundColor: c.back);
  final text = base.textTheme;
  return base.copyWith(
    textTheme: text.copyWith(
      headlineMedium: text.headlineMedium?.copyWith(fontSize: 30, height: 1.25, fontWeight: FontWeight.w800, color: c.ink),
      titleLarge: text.titleLarge?.copyWith(fontSize: 20, height: 1.35, fontWeight: FontWeight.w700, color: c.ink),
      titleMedium: text.titleMedium?.copyWith(fontSize: 16, height: 1.4, fontWeight: FontWeight.w700, letterSpacing: 0, color: c.ink),
      bodyLarge: text.bodyLarge?.copyWith(fontSize: 16, height: 1.5, letterSpacing: 0, color: c.ink),
      bodyMedium: text.bodyMedium?.copyWith(fontSize: 14.5, height: 1.5, letterSpacing: 0, color: c.ink),
      bodySmall: text.bodySmall?.copyWith(fontSize: 13, height: 1.5, letterSpacing: 0, color: c.quiet),
      labelMedium: text.labelMedium?.copyWith(fontSize: 12.5, height: 1.35, letterSpacing: 0, fontWeight: FontWeight.w600, color: c.ink),
    ),
    appBarTheme: AppBarTheme(backgroundColor: c.back, foregroundColor: c.ink, elevation: 0, scrolledUnderElevation: 0, centerTitle: false, titleTextStyle: words.copyWith(fontSize: 18, fontWeight: FontWeight.w700, color: c.ink)),
    filledButtonTheme: FilledButtonThemeData(style: FilledButton.styleFrom(minimumSize: size, padding: inside, shape: button, textStyle: words)),
    outlinedButtonTheme: OutlinedButtonThemeData(style: OutlinedButton.styleFrom(minimumSize: size, padding: inside, shape: button, textStyle: words, side: BorderSide(color: b == Brightness.dark ? const Color(0xFF8376B0) : const Color(0xFF8F80BD), width: 1.5))),
    textButtonTheme: TextButtonThemeData(style: TextButton.styleFrom(minimumSize: const Size(48, 48), shape: button, textStyle: words)),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: c.card,
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
      // With a border of this kind the label stays inside the field, not on its edge.
      border: UnderlineInputBorder(borderRadius: BorderRadius.circular(cornerMedium), borderSide: BorderSide.none),
      focusedBorder: OutlineInputBorder(borderRadius: BorderRadius.circular(cornerMedium), borderSide: BorderSide(color: c.main, width: 2)),
      errorBorder: OutlineInputBorder(borderRadius: BorderRadius.circular(cornerMedium), borderSide: BorderSide(color: colors.error, width: 1.5)),
    ),
    bottomSheetTheme: BottomSheetThemeData(backgroundColor: c.low, showDragHandle: true, dragHandleColor: c.quiet, shape: const RoundedRectangleBorder(borderRadius: BorderRadius.vertical(top: Radius.circular(cornerLarge)))),
    dialogTheme: DialogThemeData(backgroundColor: c.low, shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(cornerLarge)), titleTextStyle: words.copyWith(fontSize: 19, fontWeight: FontWeight.w700, color: c.ink), contentTextStyle: words.copyWith(fontWeight: FontWeight.w400, height: 1.5, color: c.quiet)),
    dividerTheme: DividerThemeData(color: c.line, thickness: 1, space: 1),
  );
}

/// On the screen it is always dark, whatever the rest of the app is.
final onScreen = look(Brightness.dark);

/// How long something moves, or not at all for who does not want that.
Duration moving(BuildContext context, [int ms = 220]) => MediaQuery.disableAnimationsOf(context) ? Duration.zero : Duration(milliseconds: ms);

/// The empty screen: a warm light from below, as when the film is about to begin.
class ScreenLight extends StatelessWidget {
  const ScreenLight({super.key, required this.child, this.round = 0});
  final Widget child;
  final double round;

  @override
  Widget build(BuildContext context) => Theme(
        data: onScreen,
        child: ClipRRect(
          borderRadius: BorderRadius.circular(round),
          child: DecoratedBox(
            decoration: const BoxDecoration(gradient: LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [Color(0xFF1C1338), Color(0xFF241647)])),
            child: DecoratedBox(
              decoration: const BoxDecoration(gradient: RadialGradient(center: Alignment(0, 1.5), radius: 1.1, colors: [Color(0x8CFF7F5C), Color(0x40B1468F), Color(0x00000000)], stops: [0, 0.5, 1])),
              child: Material(type: MaterialType.transparency, child: DefaultTextStyle.merge(style: TextStyle(color: onScreen.colorScheme.onSurface), child: child)),
            ),
          ),
        ),
      );
}

/// Friends before the screen. It says what the app is for, before one word is read.
class Cinema extends StatelessWidget {
  const Cinema({super.key, this.height = 210});
  final double height;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
        child: RepaintBoundary(
          child: SizedBox(height: height, width: double.infinity, child: ClipRRect(borderRadius: BorderRadius.circular(cornerLarge), child: CustomPaint(painter: _CinemaPainter()))),
        ),
      );
}

class _CinemaPainter extends CustomPainter {
  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width, h = size.height, all = Offset.zero & size;
    canvas.drawRect(all, Paint()..shader = const LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [Color(0xFF150E2B), Color(0xFF2A1A52)]).createShader(all));
    // The light of the screen in the room.
    final wide = min(w * 0.72, h * 1.12), screen = Rect.fromCenter(center: Offset(w / 2, h * 0.37), width: wide, height: wide * 9 / 16);
    final glow = Rect.fromCircle(center: screen.center.translate(0, h * 0.12), radius: wide * 0.85);
    canvas.drawRect(all, Paint()..shader = const RadialGradient(colors: [Color(0x99FF8A63), Color(0x4DB1468F), Color(0x00000000)], stops: [0, 0.5, 1]).createShader(glow));
    // The film: a sun that goes down behind hills.
    canvas.save();
    canvas.clipRRect(RRect.fromRectAndRadius(screen, const Radius.circular(10)));
    canvas.drawRect(screen, Paint()..shader = const LinearGradient(begin: Alignment.topCenter, end: Alignment.bottomCenter, colors: [Color(0xFF6B4FD8), Color(0xFFE86A8A), Color(0xFFFFB36B)]).createShader(screen));
    final sw = screen.width, sh = screen.height;
    Offset at(double x, double y) => Offset(screen.left + x * sw, screen.top + y * sh);
    canvas.drawCircle(at(0.62, 0.58), sh * 0.2, Paint()..color = const Color(0xFFFFE9C9));
    void hill(Color color, List<double> ys) {
      final p = Path()..moveTo(screen.left, screen.bottom);
      p.lineTo(at(0, ys[0]).dx, at(0, ys[0]).dy);
      for (var i = 1; i < ys.length; i++) {
        final a = at((i - 1) / (ys.length - 1), ys[i - 1]), b = at(i / (ys.length - 1), ys[i]), m = (a.dx + b.dx) / 2;
        p.cubicTo(m, a.dy, m, b.dy, b.dx, b.dy);
      }
      p
        ..lineTo(screen.right, screen.bottom)
        ..close();
      canvas.drawPath(p, Paint()..color = color);
    }

    hill(const Color(0xFFB2487F), [0.62, 0.74, 0.6, 0.78, 0.66]);
    hill(const Color(0xFF5B2C82), [0.86, 0.72, 0.88, 0.76, 0.84]);
    canvas.restore();
    // The friends, from behind, with the light around their heads.
    final step = min(w / 5.2, h * 0.36), r = step * 0.27;
    for (var i = 0; i < 5; i++) {
      final x = w / 2 + (i - 2) * step, y = h * (i.isEven ? 0.8 : 0.77), color = faces[const [0, 1, 5, 6, 2][i]];
      final body = RRect.fromRectAndCorners(Rect.fromLTRB(x - r * 1.55, y + r * 0.95, x + r * 1.55, h + 4), topLeft: Radius.circular(r * 1.2), topRight: Radius.circular(r * 1.2));
      final rim = Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.5
        ..color = const Color(0xCCFFB08A);
      canvas.drawRRect(body, rim);
      canvas.drawRRect(body, Paint()..color = Color.lerp(color, const Color(0xFF150E2B), 0.35)!);
      canvas.drawCircle(Offset(x, y), r, rim);
      canvas.drawCircle(Offset(x, y), r, Paint()..color = Color.lerp(color, const Color(0xFF150E2B), 0.15)!);
    }
  }

  @override
  bool shouldRepaint(_CinemaPainter old) => false;
}
