/// The web page with YouTube's player, on the screen.
library;

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:webview_flutter/webview_flutter.dart';
import 'package:webview_flutter_android/webview_flutter_android.dart';
import 'package:webview_flutter_wkwebview/webview_flutter_wkwebview.dart';

import 'player.dart';
import 'tube.dart';

class WebSight implements TubeSight {
  /// The same page goes along when the film fills the screen.
  final key = GlobalKey();
  void Function(String)? _hear;

  late final WebViewController web = _make();

  WebViewController _make() {
    final web = WebViewController.fromPlatformCreationParams(
      WebViewPlatform.instance is WebKitWebViewPlatform ? WebKitWebViewControllerCreationParams(allowsInlineMediaPlayback: true, mediaTypesRequiringUserAction: const {}) : const PlatformWebViewControllerCreationParams(),
    );
    // The film begins when the room does, not when each one touches it.
    if (web.platform case final AndroidWebViewController android) unawaited(android.setMediaPlaybackRequiresUserGesture(false));
    for (final done in [
      web.setJavaScriptMode(JavaScriptMode.unrestricted),
      web.setBackgroundColor(Colors.black),
      web.addJavaScriptChannel('Toolbox', onMessageReceived: (m) => _hear?.call(m.message)),
      web.setNavigationDelegate(NavigationDelegate(onNavigationRequest: _goes)),
    ]) {
      unawaited(done.catchError((_) {}));
    }
    return web;
  }

  /// Links in the player open in the browser. This page stays what it is.
  NavigationDecision _goes(NavigationRequest to) {
    if (!to.isMainFrame || to.url.startsWith(tubeHome) || to.url == 'about:blank') return NavigationDecision.navigate;
    if (to.url.startsWith('https://')) unawaited(Device.browse(to.url).catchError((_) {}));
    return NavigationDecision.prevent;
  }

  @override
  void load(String page, void Function(String said) hear) {
    _hear = hear;
    unawaited(web.loadHtmlString(page, baseUrl: tubeHome).catchError((_) {}));
  }

  @override
  void run(String script) => unawaited(web.runJavaScript(script).catchError((_) {}));

  @override
  void clear() {
    if (_hear == null) return;
    _hear = null;
    unawaited(web.loadHtmlString('<body style="background:#000">').catchError((_) {}));
  }
}

class TubeView extends StatefulWidget {
  const TubeView(this.player, {super.key});
  final TubePlayer player;

  @override
  State<TubeView> createState() => _TubeViewState();
}

class _TubeViewState extends State<TubeView> {
  late final AppLifecycleListener _life;

  @override
  void initState() {
    super.initState();
    _life = AppLifecycleListener(onStateChange: (s) => widget.player.setAway(s == AppLifecycleState.hidden || s == AppLifecycleState.paused));
  }

  @override
  void dispose() {
    _life.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final sight = widget.player.sight;
    return sight is WebSight ? WebViewWidget(key: sight.key, controller: sight.web) : const SizedBox.expand();
  }
}
