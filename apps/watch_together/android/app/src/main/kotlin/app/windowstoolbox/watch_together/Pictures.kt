package app.windowstoolbox.watch_together

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.view.Surface
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import kotlin.math.sin

/** A picture of a camera: the brightness of each point, and the two colours of every four. */
class Picture(val width: Int, val height: Int) {
    val y = ByteArray(width * height)
    val u = ByteArray(width * height / 4)
    val v = ByteArray(width * height / 4)

    companion object {
        /** Only the part that is meant to be seen: packers and cameras fill up the rest to a round number. */
        fun of(image: Image): Picture {
            val crop = image.cropRect
            val left = crop.left / 2 * 2
            val top = crop.top / 2 * 2
            return Picture((crop.right - left) / 2 * 2, (crop.bottom - top) / 2 * 2).also { p ->
                p.take(image.planes[0], p.y, p.width, left, top)
                p.take(image.planes[1], p.u, p.width / 2, left / 2, top / 2)
                p.take(image.planes[2], p.v, p.width / 2, left / 2, top / 2)
            }
        }
    }

    private fun take(plane: Image.Plane, to: ByteArray, across: Int, left: Int, top: Int) {
        val buffer = plane.buffer
        val step = plane.pixelStride
        val row = ByteArray(plane.rowStride)
        for (y in 0 until to.size / across) {
            buffer.position((top + y) * plane.rowStride + left * step)
            if (step == 1) {
                buffer.get(to, y * across, across)
            } else {
                buffer.get(row, 0, minOf(row.size, buffer.remaining()))
                for (x in 0 until across) to[y * across + x] = row[x * step]
            }
        }
    }
}

/** How large the pictures of a stream are, read out of its first lines. */
fun sizeIn(bytes: ByteArray): Pair<Int, Int>? {
    var i = 0
    while (i + 4 < bytes.size) {
        if (bytes[i].toInt() == 0 && bytes[i + 1].toInt() == 0 && bytes[i + 2].toInt() == 1 && bytes[i + 3].toInt() and 31 == 7) return Bits(bytes, i + 4).size()
        i++
    }
    return null
}

private class Bits(bytes: ByteArray, from: Int) {
    private val data = ArrayList<Int>().apply {
        var zeros = 0
        for (i in from until minOf(bytes.size, from + 200)) {
            val b = bytes[i].toInt() and 255
            // A 3 after two zeros only keeps them from looking like a beginning.
            if (zeros >= 2 && b == 3) {
                zeros = 0
                continue
            }
            zeros = if (b == 0) zeros + 1 else 0
            add(b)
        }
    }
    private var at = 0
    private fun bit(): Int = ((data.getOrNull(at / 8) ?: throw IndexOutOfBoundsException()) shr (7 - at++ % 8)) and 1
    private fun bits(n: Int) = (0 until n).fold(0) { a, _ -> a * 2 + bit() }
    private fun number(): Int {
        var zeros = 0
        while (bit() == 0) if (++zeros > 30) throw IndexOutOfBoundsException()
        return (1 shl zeros) - 1 + bits(zeros)
    }

    private fun signed() = number().let { if (it % 2 == 0) -it / 2 else it / 2 + 1 }

    fun size(): Pair<Int, Int>? = try {
        val profile = bits(8)
        bits(16)
        number()
        var format = 1
        if (profile in intArrayOf(100, 110, 122, 244, 44, 83, 86, 118, 128)) {
            format = number()
            if (format == 3) bit()
            number()
            number()
            bit()
            if (bit() == 1) for (list in 0 until if (format == 3) 12 else 8) if (bit() == 1) {
                var last = 8
                var next = 8
                for (j in 0 until if (list < 6) 16 else 64) {
                    if (next != 0) next = (last + signed() + 256) % 256
                    if (next != 0) last = next
                }
            }
        }
        number()
        when (number()) {
            0 -> number()
            1 -> {
                bit()
                signed()
                signed()
                repeat(number()) { signed() }
            }
        }
        number()
        bit()
        val across = number() + 1
        val down = number() + 1
        val whole = bit()
        if (whole == 0) bit()
        bit()
        var (w, h) = across * 16 to down * 16 * (2 - whole)
        if (bit() == 1) {
            val (l, r, t, b) = List(4) { number() }
            w -= (l + r) * 2
            h -= (t + b) * 2 * (2 - whole)
        }
        if (format == 1 && w in 16..1920 && h in 16..1920) w to h else null
    } catch (e: IndexOutOfBoundsException) {
        null
    }
}

/** Shows what comes from one camera of the others. Everything but the making of it is on the thread of the pictures. */
class Eye(private val screen: Screen) {
    private var decoder: MediaCodec? = null
    private var size = 0 to 0

    /** With many of them half as large is enough. */
    var isSmall = false

    /** False when the pictures cannot be shown before the next key. */
    fun see(bytes: ByteArray, turn: Int, key: Boolean): Boolean {
        if (key) {
            val now = sizeIn(bytes) ?: return false
            if (now != size || decoder == null) {
                rest()
                decoder = open(now) ?: return true
                size = now
            }
        }
        val decoder = decoder ?: return false
        return try {
            val place = decoder.dequeueInputBuffer(20_000)
            if (place < 0) return false
            decoder.getInputBuffer(place)!!.apply { clear() }.put(bytes)
            decoder.queueInputBuffer(place, 0, bytes.size, System.nanoTime() / 1000, 0)
            show(decoder, turn)
            true
        } catch (e: RuntimeException) {
            rest()
            false
        }
    }

    /** Only the newest picture is shown. */
    private fun show(decoder: MediaCodec, turn: Int) {
        val info = MediaCodec.BufferInfo()
        var last = -1
        var wait = 25_000L
        while (true) {
            val out = decoder.dequeueOutputBuffer(info, wait)
            if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
            if (out < 0) break
            if (last >= 0) decoder.releaseOutputBuffer(last, false)
            last = out
            wait = 0
        }
        if (last < 0) return
        val picture = decoder.getOutputImage(last)?.use { Picture.of(it) }
        decoder.releaseOutputBuffer(last, false)
        if (picture != null) screen.show(picture, turn, false, if (isSmall) 2 else 1)
    }

    private fun open(size: Pair<Int, Int>): MediaCodec? {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, size.first, size.second)
        format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 200_000)
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
        // The one of Android itself goes first: such small pictures are easy for it, and a phone has only a few of the
        // others, which the film needs.
        val names = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { !it.isEncoder && it.supportedTypes.any { t -> t.equals(MediaFormat.MIMETYPE_VIDEO_AVC, true) } }.map { it.name }
        for (name in names.sortedBy { if (it.startsWith("OMX.google.") || it.startsWith("c2.android.")) 0 else 1 }.take(3)) {
            var codec: MediaCodec? = null
            try {
                codec = MediaCodec.createByCodecName(name)
                codec.configure(format, null, null, 0)
                codec.start()
                return codec
            } catch (e: Exception) {
                codec?.release()
            }
        }
        return null
    }

    /** With the next key it begins again. */
    fun rest() {
        decoder?.release()
        decoder = null
    }
}

/** Packs the pictures of one's own camera. */
class Packer(private val width: Int, private val height: Int, private var bits: Int, private val out: (ByteArray, Boolean) -> Unit) {
    private val encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    private var head = ByteArray(0)

    init {
        try {
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height)
            format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
            format.setInteger(MediaFormat.KEY_BIT_RATE, bits)
            format.setInteger(MediaFormat.KEY_FRAME_RATE, PICTURES)
            format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 4)
            encoder.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            encoder.start()
        } catch (e: RuntimeException) {
            encoder.release()
            throw IllegalStateException(e)
        }
    }

    fun pack(picture: Picture, key: Boolean, wanted: Int) {
        if (wanted != bits) {
            bits = wanted
            encoder.setParameters(android.os.Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, wanted) })
        }
        if (key) encoder.setParameters(android.os.Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
        val place = encoder.dequeueInputBuffer(10_000)
        if (place >= 0) {
            val image = encoder.getInputImage(place) ?: throw IllegalStateException("no picture to write in")
            listOf(picture.y to width, picture.u to width / 2, picture.v to width / 2).forEachIndexed { i, (from, across) ->
                val plane = image.planes[i]
                val rows = from.size / across
                if (plane.pixelStride == 1) {
                    for (row in 0 until rows) {
                        plane.buffer.position(row * plane.rowStride)
                        plane.buffer.put(from, row * across, across)
                    }
                } else {
                    for (row in 0 until rows) for (x in 0 until across) plane.buffer.put(row * plane.rowStride + x * plane.pixelStride, from[row * across + x])
                }
            }
            encoder.queueInputBuffer(place, 0, width * height * 3 / 2, System.nanoTime() / 1000, 0)
        }
        val info = MediaCodec.BufferInfo()
        var wait = 30_000L
        while (true) {
            val done = encoder.dequeueOutputBuffer(info, wait)
            if (done == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
            if (done < 0) break
            val bytes = ByteArray(info.size)
            encoder.getOutputBuffer(done)!!.apply { position(info.offset) }.get(bytes)
            encoder.releaseOutputBuffer(done, false)
            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                head = bytes
                continue
            }
            val isKey = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
            // Whoever comes in later knows nothing of the beginning, so each key brings it along.
            out(if (isKey && sizeIn(bytes) == null) head + bytes else bytes, isKey)
            wait = 0
        }
    }

    fun close() = encoder.release()

    companion object {
        const val PICTURES = 15
    }
}

/** Draws pictures for Flutter, upright, and one's own as in a mirror. All of it is on the thread of the pictures. */
class Screen(private val entry: TextureRegistry.SurfaceProducer, private val seen: (Int, Int) -> Unit) {
    private var bitmap: Bitmap? = null
    private var points = IntArray(0)
    private var size = 0 to 0
    private val paint = Paint(Paint.FILTER_BITMAP_FLAG)

    /** The surface goes away while the app is in the background. */
    var isThere = true

    /** With a [step] of 2 it is drawn half as large. */
    fun show(p: Picture, turn: Int, mirrored: Boolean, step: Int) {
        if (!isThere) return
        val w = p.width / step
        val h = p.height / step
        if (points.size != w * h) points = IntArray(w * h)
        val half = p.width / 2
        for (y in 0 until h) {
            val line = y * step * p.width
            val colors = y * step / 2 * half
            for (x in 0 until w) {
                val at = x * step
                val i = minOf(colors + at / 2, p.u.size - 1)
                val l = 298 * ((p.y[line + at].toInt() and 255) - 16)
                val u = (p.u[i].toInt() and 255) - 128
                val v = (p.v[i].toInt() and 255) - 128
                val r = (l + 409 * v + 128 shr 8).coerceIn(0, 255)
                val g = (l - 100 * u - 208 * v + 128 shr 8).coerceIn(0, 255)
                val b = (l + 516 * u + 128 shr 8).coerceIn(0, 255)
                points[y * w + x] = -0x1000000 or (r shl 16) or (g shl 8) or b
            }
        }
        val bitmap = bitmap?.takeIf { it.width == w && it.height == h } ?: Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also { bitmap = it }
        bitmap.setPixels(points, 0, w, 0, 0, w, h)
        val now = if (turn % 2 == 1) h to w else w to h
        if (now != size) {
            entry.setSize(now.first, now.second)
            size = now
            seen(now.first, now.second)
        }
        val matrix = Matrix().apply {
            postTranslate(-w / 2f, -h / 2f)
            postRotate(90f * turn)
            if (mirrored) postScale(-1f, 1f)
            postTranslate(now.first / 2f, now.second / 2f)
        }
        try {
            val surface: Surface = entry.surface
            if (!surface.isValid) return
            val canvas: Canvas = surface.lockHardwareCanvas()
            try {
                canvas.drawColor(Color.BLACK)
                canvas.drawBitmap(bitmap, matrix, paint)
            } finally {
                surface.unlockCanvasAndPost(canvas)
            }
        } catch (e: RuntimeException) {
            // The surface went away just now.
        }
    }

    fun close() = entry.release()
}

/** A picture as from a camera, for tests: a ball that swings before a ground of two colours. */
fun madeUp(n: Int): Picture = Picture(640, 480).also { p ->
    val cx = 320 + (sin(n / 9.0) * 120).toInt()
    for (y in 0 until p.height) for (x in 0 until p.width) {
        val inside = (x - cx) * (x - cx) + (y - 220) * (y - 220) < 110 * 110
        p.y[y * p.width + x] = (if (inside) 200 else 60 + y / 8).toByte()
        if (x % 2 == 0 && y % 2 == 0) {
            val i = y / 2 * (p.width / 2) + x / 2
            p.u[i] = (if (inside) 90 else if (x < 320) 150 else 120).toByte()
            p.v[i] = (if (inside) 165 else if (x < 320) 110 else 150).toByte()
        }
    }
}
