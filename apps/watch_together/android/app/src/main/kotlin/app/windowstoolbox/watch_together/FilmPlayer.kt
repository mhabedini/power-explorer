package app.windowstoolbox.watch_together

import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Base64
import android.view.Surface
import dev.jdtech.mpv.MPVLib
import io.flutter.view.TextureRegistry
import java.io.File
import java.security.KeyStore
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt

/**
 * Plays one film with mpv, and tells how it is doing four times a second. mpv brings its own decoders (those of FFmpeg),
 * so what can be played does not depend on the phone. The phone's decoders are asked first, as they need less battery.
 *
 * mpv lets those wait who ask it for something while it works, so all of that is on a thread of its own, and so is
 * everything here that changes. Only the surface of Flutter belongs to the main thread.
 */
class FilmPlayer(
    private val context: Context,
    private val film: Int,
    private val entry: TextureRegistry.SurfaceProducer,
    private val source: String,
    private val tell: (Map<String, Any>) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private val thread = HandlerThread("film").apply { start() }
    private val clock = Handler(thread.looper)
    private var player: MPVLib? = null
    private var shown: Surface? = null
    private var loaded = false
    private var wanted = false
    private var ended = false
    private var failed = false
    private var blind = false
    private var hasPicture = false
    private var beats = 0
    private var afresh = false

    /** It ends only as it is opened again. */
    private var leaves = false

    /** The graphics of this phone know only 8 bits for a colour. */
    private var isCoarse = false

    @Volatile private var gone = false
    private var width = 0
    private var height = 0
    private var detail = ""

    @Volatile private var complaint = ""
    @Volatile private var unreachable = false
    val texture: Long get() = entry.id()

    private val hears = object : MPVLib.EventObserver {
        override fun event(eventId: Int) = here {
            when (eventId) {
                MPVLib.MpvEvent.MPV_EVENT_FILE_LOADED -> hasPicture = tracks().any { it.kind == "video" && !it.isCover }
                MPVLib.MpvEvent.MPV_EVENT_PLAYBACK_RESTART -> loaded = true
                // A film stays open at its end, so this one could not be opened or played at all.
                MPVLib.MpvEvent.MPV_EVENT_END_FILE -> if (leaves) leaves = false else {
                    failed = true
                    loaded = false
                    detail = explain("cannot be played")
                }
            }
            if (eventId != MPVLib.MpvEvent.MPV_EVENT_PROPERTY_CHANGE) report()
        }

        override fun eventProperty(property: String, value: Boolean) = here {
            if (property != "eof-reached") return@here
            ended = value
            if (value) wanted = false
            report()
        }

        override fun eventProperty(property: String, value: Long) = here { fit() }
        override fun eventProperty(property: String, value: Double) = Unit
        override fun eventProperty(property: String, value: String) = Unit
        override fun eventProperty(property: String) = Unit
    }

    private val complains = object : MPVLib.LogObserver {
        override fun logMessage(prefix: String, level: Int, text: String) {
            if ("16 bit UNORM textures not available" in text) here {
                isCoarse = true
                coarsen()
            }
            if (level > MPVLib.MpvLogLevel.MPV_LOG_LEVEL_ERROR) return
            // The first ones tell the reason, and the later ones only what came of it.
            if (complaint.length < 100) complaint += (if (complaint.isEmpty()) "" else "; ") + "$prefix: ${text.trim()}".take(160)
            if (prefix == "stream" && "Failed to open" in text) unreachable = true
        }
    }

    init {
        entry.setCallback(object : TextureRegistry.SurfaceProducer.Callback {
            // The surface is taken away while the app is in the background, and a new one comes afterwards.
            override fun onSurfaceAvailable() {
                if (gone) return
                val on = entry.surface
                here { if (width > 0) show(on) }
            }

            // It is gone right after this. A player that hangs may not take the app with it.
            override fun onSurfaceCleanup() {
                val done = CountDownLatch(1)
                here {
                    show(null)
                    done.countDown()
                }
                if (!gone) done.await(1, TimeUnit.SECONDS)
            }
        })
        here {
            try {
                player = MPVLib.create(context)?.also { begin(it) }
            } catch (e: UnsatisfiedLinkError) {
                complaint = "no player for ${Build.SUPPORTED_ABIS.firstOrNull()}"
            }
            if (player == null) {
                failed = true
                detail = explain("no player")
            }
            beat()
        }
    }

    /** On the thread of the player. */
    private fun here(act: () -> Unit) {
        clock.post { if (!gone) act() }
    }

    private fun begin(mpv: MPVLib) {
        player = mpv
        val options = mapOf(
            "config" to "no",
            "profile" to "fast",
            // Until the size of the film is known, there is nowhere to draw.
            "vo" to "null",
            "gpu-context" to "android",
            "opengl-es" to "yes",
            "ao" to "audiotrack,opensles",
            // Pictures that stay with the decoder of the phone would be faster, but it can wait for them for ever.
            "hwdec" to if (ON_A_COMPUTER) "no" else "mediacodec-copy",
            "keepaspect" to "no",
            "pause" to "yes",
            "keep-open" to "yes",
            "keep-open-pause" to "no",
            "hr-seek" to "yes",
            "sid" to "no",
            "osd-level" to "0",
            "osd-bar" to "no",
            "input-default-bindings" to "no",
            // Its own small programs are for keys and screens that are not here.
            "load-scripts" to "no",
            "load-auto-profiles" to "no",
            "load-stats-overlay" to "no",
            "load-console" to "no",
            "load-commands" to "no",
            "load-select" to "no",
            "load-positioning" to "no",
            "load-context-menu" to "no",
            "osc" to "no",
            "ytdl" to "no",
            // A film is only a film: it brings no other files with it.
            "access-references" to "no",
            "cache" to "yes",
            "demuxer-max-bytes" to "48MiB",
            "demuxer-max-back-bytes" to "16MiB",
        )
        for ((name, value) in options) mpv.setOptionString(name, value)
        certificates()?.let {
            mpv.setOptionString("tls-verify", "yes")
            mpv.setOptionString("tls-ca-file", it)
        }
        mpv.init()
        mpv.addObserver(hears)
        mpv.addLogObserver(complains)
        mpv.observeProperty("eof-reached", MPVLib.MpvFormat.MPV_FORMAT_FLAG)
        mpv.observeProperty("dwidth", MPVLib.MpvFormat.MPV_FORMAT_INT64)
        mpv.observeProperty("dheight", MPVLib.MpvFormat.MPV_FORMAT_INT64)
        val from = place()
        if (from == null) {
            failed = true
            detail = explain("cannot be opened")
        } else {
            mpv.command(arrayOf("loadfile", from))
        }
    }

    /** Only what a film can come from, as the address may be from somebody else in the room. */
    private fun place(): String? {
        val uri = Uri.parse(source)
        return when (uri.scheme?.lowercase()) {
            "http", "https" -> source
            "file" -> uri.path
            "content" -> try {
                // mpv closes it.
                context.contentResolver.openFileDescriptor(uri, "r")?.let { "fdclose://${it.detachFd()}" }
            } catch (e: Exception) {
                complaint = e.javaClass.simpleName
                null
            }
            else -> null
        }
    }

    /** The certificates that this phone trusts, in the one file that the player wants. */
    private fun certificates(): String? = try {
        val file = File(context.cacheDir, "trusted.pem")
        if (!file.exists() || System.currentTimeMillis() - file.lastModified() > 7L * 24 * 3600 * 1000) {
            val store = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
            val all = store.aliases().toList().mapNotNull { store.getCertificate(it) }
            val fresh = File(context.cacheDir, "trusted.new")
            fresh.writeText(all.joinToString("") { "-----BEGIN CERTIFICATE-----\n${Base64.encodeToString(it.encoded, Base64.DEFAULT)}-----END CERTIFICATE-----\n" })
            fresh.renameTo(file)
        }
        file.path
    } catch (e: Exception) {
        null
    }

    private class Track(val kind: String, val codec: String, val size: String, val isCover: Boolean)

    private fun tracks(): List<Track> {
        val mpv = player ?: return emptyList()
        return (0 until (mpv.getPropertyInt("track-list/count") ?: 0)).map {
            val at = "track-list/$it"
            val (w, h) = mpv.getPropertyInt("$at/demux-w") to mpv.getPropertyInt("$at/demux-h")
            Track(mpv.getPropertyString("$at/type").orEmpty(), mpv.getPropertyString("$at/codec").orEmpty(), if (w != null && h != null) " ${w}x$h" else "", mpv.getPropertyBoolean("$at/albumart") == true)
        }
    }

    private fun explain(what: String): String {
        val inside = tracks().filter { it.kind != "sub" }.joinToString("") { "; ${it.codec}${it.size}" }
        return what + inside + if (complaint.isEmpty()) "" else "; $complaint"
    }

    /** The size of the film is known, or another one now. */
    private fun fit() {
        val mpv = player ?: return
        val size = listOf("dwidth", "dheight").map { mpv.getPropertyInt(it) ?: 0 }
        // Taken with an upright phone.
        val (w, h) = if ((mpv.getPropertyInt("video-params/rotate") ?: 0) % 180 == 90) size.reversed() else size
        if (w <= 0 || h <= 0 || (w == width && h == height)) return
        width = w
        height = h
        blind = false
        // More points than the screen has are only work.
        val screen = context.resources.displayMetrics.let { maxOf(it.widthPixels, it.heightPixels, 1280) }
        val less = minOf(1f, screen.toFloat() / maxOf(w, h))
        val (across, down) = maxOf(2, (w * less).roundToInt()) to maxOf(2, (h * less).roundToInt())
        val first = shown == null
        show(null)
        coarsen()
        mpv.setPropertyString("android-surface-size", "${across}x$down")
        main.post {
            if (gone) return@post
            entry.setSize(across, down)
            val on = entry.surface
            here {
                show(on)
                if (first) afresh()
            }
        }
        report()
    }

    /**
     * With a new place to draw the player goes back to the last whole picture. Some websites cannot give it a second
     * time, and all that follows would be broken. So the film is opened again, now that there is a place to draw.
     */
    private fun afresh() {
        val mpv = player ?: return
        if (afresh || (mpv.getPropertyBoolean("seekable") != false && mpv.getPropertyBoolean("partially-seekable") != true)) return
        afresh = true
        place()?.let {
            leaves = true
            loaded = false
            mpv.command(arrayOf("loadfile", it))
        }
    }

    /** On older phones films with 10 bits for a colour stay black, unless they come to the graphics with 8. */
    private fun coarsen() {
        val fine = Regex("(p|p0)1[0246]([lb]e)?$").containsMatchIn(player?.getPropertyString("video-params/pixelformat").orEmpty())
        if (isCoarse && fine) player?.setPropertyString("vf", "format=fmt=yuv420p")
    }

    /** Where the pictures go now. Once this returns, the surface from before is not used any more. */
    private fun show(on: Surface?) {
        val mpv = player ?: return
        if (on === shown) return
        if (shown != null) {
            mpv.setPropertyString("vo", "null")
            mpv.detachSurface()
        }
        shown = on
        if (on != null) {
            mpv.attachSurface(on)
            mpv.setPropertyString("vo", "gpu")
        }
    }

    private fun beat() {
        if (loaded && wanted && hasPicture && width == 0) beats++
        // The decoder of the phone gives nothing: the other one may.
        if (beats == 12 && !ON_A_COMPUTER) player?.setPropertyString("hwdec", "no")
        // Sound for so long, and still no picture.
        if (beats == 24 && !blind) {
            blind = true
            detail = explain("no picture")
        }
        report()
        clock.postDelayed({ if (!gone) beat() }, 250)
    }

    fun play() = here {
        // At the end of the film it begins anew.
        if (ended) player?.command(arrayOf("seek", "0", "absolute+exact"))
        wanted = true
        ended = false
        player?.setPropertyBoolean("pause", false)
        report()
    }

    fun pause() = here {
        wanted = false
        player?.setPropertyBoolean("pause", true)
        report()
    }

    fun rate(to: Float) = here {
        player?.setPropertyDouble("speed", to.toDouble())
        report()
    }

    fun seek(to: Int) = here {
        if (!loaded) return@here
        ended = false
        player?.command(arrayOf("seek", "${to / 1000.0}", "absolute+exact"))
    }

    private fun report() {
        val mpv = player.takeIf { loaded && !failed }
        fun millis(name: String) = ((mpv?.getPropertyDouble(name) ?: 0.0) * 1000).roundToInt().coerceAtLeast(0)
        val news = mapOf(
            "film" to film,
            "loaded" to (mpv != null),
            "playing" to wanted,
            "waits" to (mpv != null && (mpv.getPropertyBoolean("paused-for-cache") == true || mpv.getPropertyBoolean("seeking") == true)),
            "ended" to ended,
            "failed" to failed,
            "unreachable" to unreachable,
            "blind" to blind,
            "detail" to "$detail; Android ${Build.VERSION.RELEASE}".takeIf { detail.isNotEmpty() }.orEmpty(),
            "pos" to millis("time-pos"),
            "length" to millis("duration"),
            "width" to width,
            "height" to height,
        )
        main.post { if (!gone) tell(news) }
    }

    fun close() {
        if (gone) return
        gone = true
        clock.removeCallbacksAndMessages(null)
        clock.post {
            show(null)
            main.post {
                try {
                    entry.release()
                } catch (e: RuntimeException) {
                    // The app itself has ended meanwhile, and took it along.
                }
            }
            player?.run {
                removeObserver(hears)
                removeLogObserver(complains)
                // It may still be waiting for the network.
                destroy()
            }
            player = null
            thread.quitSafely()
        }
    }

    private companion object {
        /** BlueStacks and other phones that are a program: their decoders are few, and a computer needs none of them. */
        val ON_A_COMPUTER = Build.SUPPORTED_ABIS.any { it.startsWith("x86") }
    }
}
