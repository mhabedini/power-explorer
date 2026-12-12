import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';

import 'ui/door.dart';
import 'ui/look.dart';

void main() => runApp(const WatchTogether());

class WatchTogether extends StatefulWidget {
  const WatchTogether({super.key, this.locale});
  final Locale? locale;

  @override
  State<WatchTogether> createState() => _WatchTogetherState();
}

class _WatchTogetherState extends State<WatchTogether> {
  late Locale? _locale = widget.locale;

  @override
  Widget build(BuildContext context) => MaterialApp(
        title: 'Watch Together',
        debugShowCheckedModeBanner: false,
        locale: _locale,
        supportedLocales: const [Locale('en'), Locale('fa')],
        localizationsDelegates: GlobalMaterialLocalizations.delegates,
        theme: look(Brightness.light),
        darkTheme: look(Brightness.dark),
        home: Builder(
          builder: (context) {
            final farsi = Localizations.localeOf(context).languageCode == 'fa';
            return Door(farsi: farsi, onLanguage: () => setState(() => _locale = Locale(farsi ? 'en' : 'fa')));
          },
        ),
      );
}
