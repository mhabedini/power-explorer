# Watch Together for Android, iPhone, iPad and Mac

One Flutter app that joins the same rooms as the video player of Power Explorer. What goes between the devices is written down in
[WATCH-TOGETHER-PLAN.md](../../WATCH-TOGETHER-PLAN.md).

**Since 31 December 2026 only for one network,** such as the Wi-Fi at home; `overInternet` in `lib/room/dht.dart` turns the internet on again. This change was written
without Flutter at hand: it was **not yet built or tested**, and `dist/WatchTogether.apk` is still the version of 25 December.

**State (25 December 2026):** the rooms, encryption, search, chat, torrents and pages are tested on Windows (`flutter test`), also together with
the real Windows program. The Android app is built (`dist/WatchTogether.apk`) and was tried on a real phone with
Android 9: films of all usual kinds, the pages and the speed of passing a film on. The call with voice and pictures was tried there with a made-up camera and voice, also with a Windows computer through the internet, but **not with a real camera and microphone**. **Two real devices in one Wi-Fi were not tried yet.** The Apple apps were **never built**, as that needs
a Mac.

## What it plays

| | Android | iPhone, iPad, Mac |
|---|---|---|
| Your own files | nearly all, also MKV, WebM, AVI and H.265 | MP4 and MOV. Not MKV or WebM |
| Links | films and HLS | MP4, MOV and HLS |
| Torrents | the film is fetched while it plays, and deleted when the room is left | the same, MP4 and MOV |
| YouTube | yes, in YouTube's own player; advertisements may appear, and a few films are not allowed there | the same, not tried yet |
| Instagram | no, only in Power Explorer | no |
| Voice and video of the friends | yes | no, not written yet |

## Try it

```
flutter pub get
flutter analyze
flutter test
```

`WITH=<link of a room of Power Explorer started with --apart>` lets the test "talks with the Windows program" join it.
`tool/talk.dart` is a small app of its own that tries the call with a made-up camera and voice, see the plan. `PICTURES=<folder>` saves a picture of each page.

## Android

The Android SDK is in `C:\src\android-sdk`. In PowerShell:

```
$env:ANDROID_HOME = 'C:\src\android-sdk'
flutter build apk --release
```

The app is then in `build/app/outputs/flutter-apk/app-release.apk`. It is signed with the test key of Flutter: fine for your own phones, not for the Play Store.

## iPhone, iPad and Mac

On a Mac with Xcode 16 or newer and Flutter:

```
flutter pub get
flutter run -d macos
open ios/Runner.xcworkspace
```

In Xcode, choose your team under **Signing & Capabilities**, connect the iPhone and press Run. With a free Apple account the app works for 7 days,
then it has to be installed again.

Finding friends in the same Wi-Fi needs the entitlement `com.apple.developer.networking.multicast` on iPhones, which Apple gives on request. Without it, only the link leads them to each other.
