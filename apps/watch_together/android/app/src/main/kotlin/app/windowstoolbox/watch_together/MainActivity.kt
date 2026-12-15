package app.windowstoolbox.watch_together

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/** The part of the app that Android has to do: the film, choosing files, and links that open the app. */
class MainActivity : FlutterActivity() {
    private var film: FilmPlayer? = null
    private var talk: Talk? = null
    private var tell: EventChannel.EventSink? = null
    private var way: MethodChannel? = null
    private var picking: MethodChannel.Result? = null
    private var knocks: WifiManager.MulticastLock? = null
    private var link: String? = null
    private val files = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        link = roomLink(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        roomLink(intent)?.let { way?.invokeMethod("link", it) }
    }

    private fun roomLink(intent: Intent?) = intent?.dataString?.takeIf { intent.action == Intent.ACTION_VIEW && it.startsWith("watchtogether:") }

    override fun configureFlutterEngine(engine: FlutterEngine) {
        super.configureFlutterEngine(engine)
        EventChannel(engine.dartExecutor.binaryMessenger, "watch_together/state").setStreamHandler(object : EventChannel.StreamHandler {
            override fun onListen(arguments: Any?, events: EventChannel.EventSink?) {
                tell = events
            }

            override fun onCancel(arguments: Any?) {
                tell = null
            }
        })
        way = MethodChannel(engine.dartExecutor.binaryMessenger, "watch_together/film").apply { setMethodCallHandler { call, result -> answer(engine, call, result) } }
        talk = Talk(this, engine)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        talk?.permitted(requestCode, grantResults)
    }

    private fun answer(engine: FlutterEngine, call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "open" -> {
                film?.close()
                val entry = engine.renderer.createSurfaceProducer()
                film = FilmPlayer(applicationContext, call.argument<Int>("film")!!, entry, call.argument<String>("source")!!) { tell?.success(it) }
                return result.success(film!!.texture)
            }
            "play" -> film?.play()
            "pause" -> film?.pause()
            "seek" -> film?.seek(call.argument<Int>("pos")!!)
            "rate" -> film?.rate(call.argument<Double>("rate")!!.toFloat())
            "stop" -> {
                film?.close()
                film = null
            }
            "pick" -> return pick(result)
            "read" -> return read(call, result)
            "folder" -> return result.success(cacheDir.resolve("torrents").path)
            "share" -> startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, call.argument<String>("text")), null))
            "browse" -> try {
                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(call.argument<String>("link"))).addCategory(Intent.CATEGORY_BROWSABLE))
            } catch (e: android.content.ActivityNotFoundException) {
                // Without a browser there is nothing to open it with.
            }
            "hold" -> hold(call.argument<Boolean>("on") == true)
            "link" -> {
                result.success(link)
                link = null
                return
            }
            else -> return result.notImplemented()
        }
        result.success(null)
    }

    private fun pick(result: MethodChannel.Result) {
        picking?.success(null)
        picking = result
        // Many files of films have no kind that Android knows, so it shows all files.
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, PICK)
        } catch (e: android.content.ActivityNotFoundException) {
            picking = null
            result.success(null)
        }
    }

    @Deprecated("Android's newer way needs another kind of activity than Flutter's.")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode != PICK) return super.onActivityResult(requestCode, resultCode, data)
        val result = picking ?: return
        picking = null
        val uri = data?.data.takeIf { resultCode == Activity.RESULT_OK } ?: return result.success(null)
        val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        result.success(mapOf("source" to uri.toString(), "name" to (name ?: "")))
    }

    /** A small piece of a file that the user chose. */
    private fun read(call: MethodCall, result: MethodChannel.Result) {
        val (source, from, length) = Triple(Uri.parse(call.argument<String>("source")), call.argument<Number>("from")!!.toLong(), call.argument<Int>("length")!!)
        files.execute {
            val read = try {
                contentResolver.openFileDescriptor(source, "r")?.use { file ->
                    ParcelFileDescriptor.AutoCloseInputStream(file).channel.use { channel ->
                        val bytes = ByteBuffer.allocate(length.coerceIn(0, 64 shl 20))
                        channel.position(from)
                        while (bytes.hasRemaining() && channel.read(bytes) >= 0) Unit
                        mapOf("bytes" to bytes.array().copyOf(bytes.position()), "size" to channel.size())
                    }
                }
            } catch (e: Exception) {
                null
            }
            main.post { result.success(read) }
        }
    }

    /** In a room the screen stays on, and the phone listens to knocks in the Wi-Fi. */
    private fun hold(on: Boolean) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        if (on && knocks == null) {
            knocks = (applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager)?.createMulticastLock("watch together")?.apply { acquire() }
        } else if (!on) {
            knocks?.release()
            knocks = null
        }
    }

    override fun onDestroy() {
        film?.close()
        film = null
        talk?.close()
        talk = null
        hold(false)
        files.shutdown()
        super.onDestroy()
    }

    private companion object {
        const val PICK = 71
    }
}
