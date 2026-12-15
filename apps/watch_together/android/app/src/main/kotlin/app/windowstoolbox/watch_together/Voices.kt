package app.windowstoolbox.watch_together

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaFormat
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.sign
import kotlin.math.sqrt
import kotlin.math.tanh

const val RATE = 48_000

/** So many samples are in one stretch of packed sound. */
const val STRETCH = 1024

/** How loud a stretch is, from 0 to 1. */
fun loudness(sound: ShortArray, length: Int = sound.size): Float {
    var sum = 0.0
    for (i in 0 until length) sum += (sound[i] / 32768.0).let { it * it }
    return if (length == 0) 0f else sqrt(sum / length).toFloat()
}

/** One voice on its way to the speaker. The same rules as `src/together/call/sound.rs` of the Windows program. */
private class Voice {
    private val ring = ShortArray(MOST + 4096)
    private var from = 0
    private var at = 0.0
    private var runs = false
    private var gain = 0f
    var count = 0
        private set

    @Volatile var muted = false

    fun put(sound: ShortArray, length: Int) {
        for (i in 0 until length) {
            ring[(from + count) % ring.size] = sound[i]
            if (count < ring.size) count++ else from = (from + 1) % ring.size
        }
        if (count > MOST) drop(count - KEPT)
        if (count >= KEPT) runs = true
    }

    private fun drop(n: Int) {
        from = (from + n) % ring.size
        count -= n
    }

    fun next(): Float {
        if (!runs) return 0f
        if (count < 2) {
            // It ran dry, and begins again when enough is there.
            runs = false
            gain = 0f
            return 0f
        }
        // The last 5 milliseconds go out softly.
        gain += ((if (count < 240) 0f else 1f) - gain) * 0.02f
        val a = ring[from] / 32768f
        val b = ring[(from + 1) % ring.size] / 32768f
        val far = (count - KEPT).toDouble() / KEPT
        at += 1 + (far * 0.01).coerceIn(-0.01, 0.03)
        val out = (a + (b - a) * (at % 1).toFloat()) * gain
        val steps = at.toInt()
        at -= steps
        drop(steps.coerceAtMost(count))
        return if (muted) 0f else out
    }

    private companion object {
        /** What is kept back, in samples: 85 milliseconds, and at most half a second. */
        const val KEPT = 4096
        const val MOST = 24_000
    }
}

/** Unpacks the voices of the others and plays them together. */
class Voices(private val heard: (Int, Float) -> Unit) {
    private val voices = HashMap<Int, Voice>()
    private val decoders = HashMap<Int, MediaCodec>()
    private val quiet = HashSet<Int>()
    private var speaker: Thread? = null
    private var used = 0L

    fun mute(who: Int, on: Boolean) = synchronized(voices) {
        if (on) quiet.add(who) else quiet.remove(who)
        voices[who]?.muted = on
    }

    /** On the thread of the sounds. `null` is a stretch that never came: a short silence keeps the time. */
    fun hear(who: Int, packed: ByteBuffer?) {
        if (packed == null) return put(who, ShortArray(STRETCH), STRETCH)
        try {
            val decoder = decoders.getOrPut(who) { open() }
            val place = decoder.dequeueInputBuffer(5_000)
            if (place >= 0) {
                val size = packed.remaining()
                decoder.getInputBuffer(place)!!.apply { clear() }.put(packed)
                decoder.queueInputBuffer(place, 0, size, 0, 0)
            }
            val info = MediaCodec.BufferInfo()
            while (true) {
                val out = decoder.dequeueOutputBuffer(info, 0)
                if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                if (out < 0) break
                val channels = decoder.outputFormat.getInteger(MediaFormat.KEY_CHANNEL_COUNT).coerceAtLeast(1)
                val samples = decoder.getOutputBuffer(out)!!.asShortBuffer()
                val sound = ShortArray(samples.remaining() / channels) { samples.get(it * channels) }
                decoder.releaseOutputBuffer(out, false)
                heard(who, loudness(sound))
                put(who, sound, sound.size)
            }
        } catch (e: IllegalStateException) {
            // It is opened anew for the next one.
            decoders.remove(who)?.release()
        } catch (e: java.io.IOException) {
            decoders.remove(who)?.release()
        }
    }

    private fun open() = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, RATE, 1)
        // AAC-LC, 48 000 Hz, one channel.
        format.setByteBuffer("csd-0", ByteBuffer.wrap(byteArrayOf(0x11, 0x88.toByte())))
        try {
            configure(format, null, null, 0)
            start()
        } catch (e: RuntimeException) {
            release()
            throw IllegalStateException(e)
        }
    }

    private fun put(who: Int, sound: ShortArray, length: Int) = synchronized(voices) {
        voices.getOrPut(who) { Voice().also { it.muted = who in quiet } }.put(sound, length)
        used = System.nanoTime()
        if (speaker == null) speaker = Thread({ speak() }, "voices").apply { start() }
    }

    fun forget(who: Int) {
        decoders.remove(who)?.release()
        synchronized(voices) {
            voices.remove(who)
            quiet.remove(who)
        }
    }

    /** The speaker runs only while somebody talks. */
    private fun speak() {
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_AUDIO)
        val track = try {
            val least = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
            // As loud as the film, and out of the same speaker.
            AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                .setAudioFormat(AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .setBufferSizeInBytes(maxOf(least, 4 * BLOCK))
                .build().apply { play() }
        } catch (e: RuntimeException) {
            synchronized(voices) { speaker = null }
            return
        }
        val block = ShortArray(BLOCK)
        while (true) {
            synchronized(voices) {
                if (System.nanoTime() - used > 20_000_000_000 || voices.isEmpty()) {
                    speaker = null
                    track.release()
                    return
                }
                for (i in block.indices) {
                    var sum = 0f
                    for (v in voices.values) sum += v.next()
                    // Softly limited, as several may be loud at once.
                    if (abs(sum) > 0.8f) sum = sum.sign * (0.8f + 0.2f * tanh((abs(sum) - 0.8f) / 0.2f))
                    block[i] = (sum * 32767).toInt().toShort()
                }
            }
            if (track.write(block, 0, block.size) < 0) {
                // The device is gone, as when headphones are taken off. The next sound opens it again.
                synchronized(voices) { speaker = null }
                track.release()
                return
            }
        }
    }

    fun close() {
        decoders.values.forEach { it.release() }
        decoders.clear()
        synchronized(voices) { voices.clear() }
    }

    private companion object {
        const val BLOCK = 480
    }
}
