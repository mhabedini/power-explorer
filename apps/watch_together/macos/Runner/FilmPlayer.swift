// The part of the app that Apple's systems have to do: the film, choosing files, sharing, and links that open the
// app. The same file is in ios/Runner and in macos/Runner, and a test compares them.

import AVFoundation
import UniformTypeIdentifiers

#if os(iOS)
  import Flutter
  import UIKit
#else
  import Cocoa
  import FlutterMacOS
#endif

/// Plays one film with Apple's player, and gives its pictures to Flutter.
final class FilmPlayer: NSObject, FlutterTexture {
  private let film: Int
  private let player: AVPlayer
  private let item: AVPlayerItem
  private let output = AVPlayerItemVideoOutput(pixelBufferAttributes: [
    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
    kCVPixelBufferMetalCompatibilityKey as String: true,
  ])
  private let textures: FlutterTextureRegistry
  private let tell: ([String: Any]) -> Void
  private(set) var texture: Int64 = 0
  private var timer: Timer?
  private var beats = 0
  private var wanted = false
  private var ended = false
  private var jumps = 0
  private var rate: Float = 1
  private var size = CGSize.zero
  private var watch: NSObjectProtocol?

  init(film: Int, url: URL, textures: FlutterTextureRegistry, tell: @escaping ([String: Any]) -> Void) {
    self.film = film
    self.textures = textures
    self.tell = tell
    item = AVPlayerItem(url: url)
    item.audioTimePitchAlgorithm = .timeDomain
    player = AVPlayer(playerItem: item)
    super.init()
    item.add(output)
    texture = textures.register(self)
    watch = NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
      self?.ended = true
      self?.wanted = false
      self?.report()
    }
    let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in self?.beat() }
    RunLoop.main.add(timer, forMode: .common)
    self.timer = timer
  }

  private func beat() {
    if output.hasNewPixelBuffer(forItemTime: output.itemTime(forHostTime: CACurrentMediaTime())) {
      textures.textureFrameAvailable(texture)
    }
    beats += 1
    if beats % 15 == 0 { report() }
  }

  func copyPixelBuffer() -> Unmanaged<CVPixelBuffer>? {
    let time = output.itemTime(forHostTime: CACurrentMediaTime())
    guard let picture = output.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: nil) else { return nil }
    size = CGSize(width: CVPixelBufferGetWidth(picture), height: CVPixelBufferGetHeight(picture))
    return Unmanaged.passRetained(picture)
  }

  func play() {
    wanted = true
    ended = false
    player.playImmediately(atRate: rate)
    report()
  }

  func pause() {
    wanted = false
    player.pause()
    report()
  }

  func set(rate to: Float) {
    rate = to
    if wanted { player.rate = to }
  }

  func seek(to milliseconds: Int) {
    ended = false
    jumps += 1
    let time = CMTime(value: CMTimeValue(milliseconds), timescale: 1000)
    player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
      DispatchQueue.main.async {
        self?.jumps -= 1
        self?.report()
      }
    }
  }

  private func report() {
    let loaded = item.status == .readyToPlay
    let length = item.duration.isNumeric ? Int(item.duration.seconds * 1000) : 0
    let place = item.currentTime().isNumeric ? Int(item.currentTime().seconds * 1000) : 0
    let shown = size == .zero ? item.presentationSize : size
    tell([
      "film": film,
      "loaded": loaded,
      "playing": wanted,
      "waits": loaded && !ended && (jumps > 0 || !(item.isPlaybackLikelyToKeepUp || item.isPlaybackBufferFull)),
      "ended": ended,
      "failed": item.status == .failed,
      "pos": max(0, place),
      "length": max(0, length),
      "width": Int(shown.width),
      "height": Int(shown.height),
    ])
  }

  func close() {
    timer?.invalidate()
    timer = nil
    if let watch { NotificationCenter.default.removeObserver(watch) }
    watch = nil
    player.pause()
    player.replaceCurrentItem(with: nil)
    textures.unregisterTexture(texture)
  }
}

/// Answers what the Dart part of the app asks.
final class FilmBridge: NSObject, FlutterStreamHandler {
  static let shared = FilmBridge()
  private var textures: FlutterTextureRegistry?
  private var way: FlutterMethodChannel?
  private var events: FlutterEventSink?
  private var film: FilmPlayer?
  private var picking: FlutterResult?
  /// Files that the user chose. The app may read them only through these.
  private var chosen: [String: URL] = [:]
  private var link: String?
  #if os(macOS)
    private var awake: NSObjectProtocol?
  #endif

  func attach(_ registrar: FlutterPluginRegistrar) {
    #if os(iOS)
      let messenger = registrar.messenger()
      textures = registrar.textures()
    #else
      let messenger = registrar.messenger
      textures = registrar.textures
    #endif
    let way = FlutterMethodChannel(name: "watch_together/film", binaryMessenger: messenger)
    way.setMethodCallHandler { [weak self] call, result in self?.answer(call, result) }
    self.way = way
    FlutterEventChannel(name: "watch_together/state", binaryMessenger: messenger).setStreamHandler(self)
  }

  func onListen(withArguments arguments: Any?, eventSink events: @escaping FlutterEventSink) -> FlutterError? {
    self.events = events
    return nil
  }

  func onCancel(withArguments arguments: Any?) -> FlutterError? {
    events = nil
    return nil
  }

  /// The app was opened with the link of a room.
  func open(_ url: URL) {
    guard url.scheme?.lowercased() == "watchtogether" else { return }
    link = url.absoluteString
    way?.invokeMethod("link", arguments: link)
  }

  private func answer(_ call: FlutterMethodCall, _ result: @escaping FlutterResult) {
    let given = call.arguments as? [String: Any] ?? [:]
    switch call.method {
    case "open":
      film?.close()
      guard let textures, let id = given["film"] as? Int, let source = given["source"] as? String, let url = chosen[source] ?? URL(string: source) else {
        return result(FlutterError(code: "source", message: nil, details: nil))
      }
      #if os(iOS)
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setActive(true)
      #endif
      let new = FilmPlayer(film: id, url: url, textures: textures) { [weak self] state in self?.events?(state) }
      film = new
      return result(new.texture)
    case "play": film?.play()
    case "pause": film?.pause()
    case "seek": film?.seek(to: given["pos"] as? Int ?? 0)
    case "rate": film?.set(rate: Float(given["rate"] as? Double ?? 1))
    case "stop":
      film?.close()
      film = nil
    case "pick": return pick(torrent: given["torrent"] as? Bool ?? false, result)
    case "read": return read(given, result)
    case "folder": return result(FileManager.default.temporaryDirectory.appendingPathComponent("torrents").path)
    case "share": share(given["text"] as? String ?? "")
    case "browse":
      if let link = URL(string: given["link"] as? String ?? ""), link.scheme == "https" {
        #if os(iOS)
          UIApplication.shared.open(link)
        #else
          NSWorkspace.shared.open(link)
        #endif
      }
    case "hold": hold(given["on"] as? Bool ?? false)
    case "link":
      result(link)
      link = nil
      return
    default: return result(FlutterMethodNotImplemented)
    }
    result(nil)
  }

  private func kinds(torrent: Bool) -> [UTType] {
    torrent ? [UTType(filenameExtension: "torrent") ?? .data, .data] : [.movie, .video, .mpeg4Movie, .quickTimeMovie]
  }

  private func took(_ url: URL?) {
    let result = picking
    picking = nil
    guard let url else {
      result?(nil)
      return
    }
    // It stays open for as long as the app runs, as the film is read again and again.
    if chosen[url.absoluteString] == nil { _ = url.startAccessingSecurityScopedResource() }
    chosen[url.absoluteString] = url
    result?(["source": url.absoluteString, "name": url.lastPathComponent])
  }

  private func read(_ given: [String: Any], _ result: @escaping FlutterResult) {
    guard let source = given["source"] as? String, let url = chosen[source] else { return result(nil) }
    let from = given["from"] as? Int ?? 0
    let length = min(max(given["length"] as? Int ?? 0, 0), 64 << 20)
    DispatchQueue.global(qos: .utility).async {
      var read: [String: Any]?
      if let file = try? FileHandle(forReadingFrom: url), let size = try? file.seekToEnd() {
        try? file.seek(toOffset: UInt64(max(0, from)))
        let bytes = (try? file.read(upToCount: length)) ?? Data()
        read = ["bytes": FlutterStandardTypedData(bytes: bytes), "size": Int(size)]
        try? file.close()
      }
      DispatchQueue.main.async { result(read) }
    }
  }

  #if os(iOS)
    private var top: UIViewController? {
      let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.windows.first(where: \.isKeyWindow) }.first
      var top = window?.rootViewController
      while let next = top?.presentedViewController { top = next }
      return top
    }

    private func pick(torrent: Bool, _ result: @escaping FlutterResult) {
      picking?(nil)
      picking = result
      let picker = UIDocumentPickerViewController(forOpeningContentTypes: kinds(torrent: torrent), asCopy: false)
      picker.delegate = self
      guard let top else { return took(nil) }
      top.present(picker, animated: true)
    }

    private func share(_ text: String) {
      guard let top else { return }
      let sheet = UIActivityViewController(activityItems: [text], applicationActivities: nil)
      // An iPad wants to know where it comes from.
      sheet.popoverPresentationController?.sourceView = top.view
      sheet.popoverPresentationController?.sourceRect = CGRect(x: top.view.bounds.midX, y: 80, width: 1, height: 1)
      top.present(sheet, animated: true)
    }

    private func hold(_ on: Bool) {
      UIApplication.shared.isIdleTimerDisabled = on
    }
  #else
    private func pick(torrent: Bool, _ result: @escaping FlutterResult) {
      picking?(nil)
      picking = result
      let panel = NSOpenPanel()
      panel.allowedContentTypes = kinds(torrent: torrent)
      panel.allowsMultipleSelection = false
      panel.begin { [weak self] answer in self?.took(answer == .OK ? panel.url : nil) }
    }

    private func share(_ text: String) {
      guard let view = NSApp.keyWindow?.contentView else { return }
      NSSharingServicePicker(items: [text]).show(relativeTo: CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1), of: view, preferredEdge: .minY)
    }

    private func hold(_ on: Bool) {
      if let awake { ProcessInfo.processInfo.endActivity(awake) }
      awake = on ? ProcessInfo.processInfo.beginActivity(options: [.idleDisplaySleepDisabled, .userInitiated], reason: "A film is watched together") : nil
    }
  #endif
}

#if os(iOS)
  extension FilmBridge: UIDocumentPickerDelegate {
    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
      took(urls.first)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
      took(nil)
    }
  }
#endif
