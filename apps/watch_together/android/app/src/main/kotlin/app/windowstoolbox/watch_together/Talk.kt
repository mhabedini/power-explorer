package app.windowstoolbox.watch_together

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.ImageReader
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Range
import android.view.Surface
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin

/**
 * The microphone, the camera, and the voices and pictures of the others. What is packed goes to Dart, which sends it, and
 * what Dart got comes here to be heard and seen. Both ways a message is: what (as in `lib/room/wire.dart`), turn, who, and
 * the bytes. An empty sound is one that got lost.
 */
class Talk(private val activity: Activity, private val engine: FlutterEngine) {
    private val main = Handler(Looper.getMainLooper())
    private val way = MethodChannel(engine.dartExecutor.binaryMessenger, "watch_together/talk")
    private val sounds = HandlerThread("sounds").apply { start() }
    private val pictures = HandlerThread("pictures").apply { start() }

    /** One's own camera. Packing waits for the packer, and the pictures of the others should not wait with it. */
    private val camera = HandlerThread("camera").apply { start() }
    private val soundsHere = Handler(sounds.looper)
    private val picturesHere = Handler(pictures.looper)
    private val cameraHere = Handler(camera.looper)
    private val voices = Voices { who, loud -> tell("loud", mapOf("who" to who, "loud" to loud)) }

    /** By who it is. The list belongs to the main thread, and what is in it to that of the pictures. */
    private val eyes = HashMap<Int, Pair<Eye, Screen>>()
    private var mic: Mic? = null
    private var cam: Cam? = null
    private var asked: Pair<MethodChannel.Result, () -> Unit>? = null

    init {
        way.setMethodCallHandler(::answer)
        engine.dartExecutor.binaryMessenger.setMessageHandler("watch_together/media") { message, reply ->
            if (message != null) take(message)
            reply.reply(null)
        }
    }

    private fun tell(what: String, more: Map<String, Any>) {
        main.post { way.invokeMethod(what, more) }
    }

    /** To Dart, which sends it to the others. */
    private fun send(what: Int, turn: Int, bytes: ByteArray) {
        val message = ByteBuffer.allocateDirect(4 + bytes.size).put(what.toByte()).put(turn.toByte()).putShort(0).put(bytes)
        main.post { engine.dartExecutor.binaryMessenger.send("watch_together/media", message) }
    }

    private fun take(message: ByteBuffer) {
        if (message.remaining() < 4) return
        message.order(ByteOrder.BIG_ENDIAN)
        val what = message.get().toInt()
        val turn = message.get().toInt() and 3
        val who = message.short.toInt()
        val bytes = ByteArray(message.remaining()).also { message.get(it) }
        if (what == SOUND) {
            soundsHere.post { voices.hear(who, if (bytes.isEmpty()) null else ByteBuffer.wrap(bytes)) }
            return
        }
        // Flutter wants a new place for pictures to be made on the main thread, which this is.
        val eye = eyeOf(who)
        picturesHere.post { if (!eye.see(bytes, turn, what == KEY)) tell("ask", mapOf("who" to who)) }
    }

    private fun eyeOf(who: Int): Eye {
        val eye = eyes.getOrPut(who) {
            val screen = screenOf(who, picturesHere)
            Eye(screen) to screen
        }.first
        val small = eyes.size > 2
        picturesHere.post { eye.isSmall = small }
        return eye
    }

    /** A place in Flutter for the pictures of somebody. The surface may go away, and nobody may write on it after that. */
    private fun screenOf(who: Int, thread: Handler): Screen {
        val entry = engine.renderer.createSurfaceProducer()
        val screen = Screen(entry) { w, h -> tell("face", mapOf("who" to who, "texture" to entry.id(), "width" to w, "height" to h)) }
        entry.setCallback(object : TextureRegistry.SurfaceProducer.Callback {
            override fun onSurfaceAvailable() {
                thread.post { screen.isThere = true }
            }

            override fun onSurfaceCleanup() {
                val done = CountDownLatch(1)
                thread.post {
                    screen.isThere = false
                    done.countDown()
                }
                done.await(1, TimeUnit.SECONDS)
            }
        })
        return screen
    }

    private fun answer(call: MethodCall, result: MethodChannel.Result) {
        val on = call.argument<Boolean>("on") == true
        val madeUp = call.argument<Boolean>("made_up") == true
        when (call.method) {
            "mic" -> {
                mic?.close()
                mic = null
                if (!on) return result.success("")
                allowed(Manifest.permission.RECORD_AUDIO, madeUp, result) {
                    mic = Mic(madeUp)
                    result.success("")
                }
            }
            "cam" -> {
                cam?.close()
                cam = null
                if (!on) return result.success("")
                allowed(Manifest.permission.CAMERA, madeUp, result) {
                    cam = Cam(madeUp)
                    result.success("")
                }
            }
            // How many bits a second, 0 when nobody looks, and whether somebody needs a key.
            "send" -> {
                cam?.bits = call.argument<Int>("bits")!!
                if (call.argument<Boolean>("key") == true) cam?.key = true
                result.success(null)
            }
            "mute" -> {
                voices.mute(call.argument<Int>("who")!!, on)
                result.success(null)
            }
            "forget" -> {
                forget(call.argument<Int>("who")!!)
                result.success(null)
            }
            "end" -> {
                end()
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    /** Asks the user for the microphone or the camera. The answer comes to [permitted]. */
    private fun allowed(what: String, madeUp: Boolean, result: MethodChannel.Result, act: () -> Unit) {
        if (madeUp || activity.checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED) return act()
        asked?.first?.success("no")
        asked = result to act
        activity.requestPermissions(arrayOf(what), PERMISSION)
    }

    fun permitted(code: Int, answers: IntArray) {
        if (code != PERMISSION) return
        val (result, act) = asked ?: return
        asked = null
        if (answers.firstOrNull() == PackageManager.PERMISSION_GRANTED) act() else result.success("no")
    }

    private fun forget(who: Int) {
        soundsHere.post { voices.forget(who) }
        eyes.remove(who)?.let { (eye, screen) ->
            picturesHere.post {
                eye.rest()
                main.post { screen.close() }
            }
        }
    }

    private fun end() {
        mic?.close()
        cam?.close()
        mic = null
        cam = null
        eyes.keys.toList().forEach(::forget)
        soundsHere.post { voices.close() }
    }

    fun close() {
        end()
        way.setMethodCallHandler(null)
        engine.dartExecutor.binaryMessenger.setMessageHandler("watch_together/media", null as BinaryMessenger.BinaryMessageHandler?)
        sounds.quitSafely()
        pictures.quitSafely()
        camera.quitSafely()
    }

    /** Listens, packs what it hears, and sends it. */
    private inner class Mic(private val madeUp: Boolean) {
        @Volatile private var runs = true
        private val thread = Thread({
            try {
                run()
            } catch (e: Exception) {
                fail()
            }
        }, "microphone").apply { start() }

        private fun fail() {
            if (runs) tell("off", mapOf("what" to "mic", "why" to "The microphone cannot be used now. Another app may have it."))
        }

        @SuppressLint("MissingPermission")
        private fun run() {
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_AUDIO)
            val record = if (madeUp) null else {
                val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
                // This source is the one from which phones take out what their own speaker plays.
                AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(least, STRETCH * 8))
            }
            val effects = if (record != null && record.state == AudioRecord.STATE_INITIALIZED) listOfNotNull(
                if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(record.audioSessionId) else null,
                if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(record.audioSessionId) else null,
            ).onEach { it.enabled = true } else emptyList()
            val encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
            try {
                val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, RATE, 1)
                format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                format.setInteger(MediaFormat.KEY_BIT_RATE, 48_000)
                encoder.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                encoder.start()
                record?.startRecording()
                if (record != null && record.recordingState != AudioRecord.RECORDSTATE_RECORDING) return fail()
                listen(record, encoder)
            } finally {
                effects.forEach { it.release() }
                record?.release()
                encoder.release()
            }
        }

        private fun listen(record: AudioRecord?, encoder: MediaCodec) {
            val sound = ShortArray(STRETCH)
            val info = MediaCodec.BufferInfo()
            var count = 0L
            val begin = System.nanoTime()
            while (runs) {
                if (record == null) {
                    // A tone that comes and goes, at the pace of a real one.
                    val due = begin + count * 1_000_000_000 / RATE
                    ((due - System.nanoTime()) / 1_000_000).takeIf { it > 0 }?.let { Thread.sleep(it) }
                    val on = count / RATE % 2 == 0L
                    for (i in sound.indices) sound[i] = if (on) (sin((count + i) * 2 * PI * 440 / RATE) * 6000).toInt().toShort() else 0
                } else {
                    var here = 0
                    while (here < STRETCH) {
                        val n = record.read(sound, here, STRETCH - here)
                        if (n <= 0) return fail()
                        here += n
                    }
                }
                tell("loud", mapOf("who" to 0, "loud" to loudness(sound)))
                val place = encoder.dequeueInputBuffer(20_000)
                if (place >= 0) {
                    encoder.getInputBuffer(place)!!.apply { clear() }.order(ByteOrder.nativeOrder()).asShortBuffer().put(sound)
                    encoder.queueInputBuffer(place, 0, STRETCH * 2, count * 1_000_000 / RATE, 0)
                }
                count += STRETCH
                while (true) {
                    val out = encoder.dequeueOutputBuffer(info, 0)
                    if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                    if (out < 0) break
                    val bytes = ByteArray(info.size)
                    encoder.getOutputBuffer(out)!!.apply { position(info.offset) }.get(bytes)
                    encoder.releaseOutputBuffer(out, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) send(SOUND, 0, bytes)
                }
            }
        }

        fun close() {
            runs = false
            thread.interrupt()
        }
    }

    /** Looks, shows it to the user, and sends it while somebody looks. */
    private inner class Cam(madeUp: Boolean) {
        /** How many bits a second may go out. With 0 nobody looks. */
        @Volatile var bits = 0
        @Volatile var key = false
        @Volatile private var runs = true
        private val mirror = screenOf(0, cameraHere)
        private var packer: Packer? = null
        private var device: CameraDevice? = null
        private var reader: ImageReader? = null
        private var last = 0L
        private var keyed = 0L
        private var sensor = 0
        private var front = true
        private var count = 0

        init {
            cameraHere.post { if (madeUp) draw() else guarded { open() } }
        }

        private fun guarded(act: () -> Unit) {
            try {
                act()
            } catch (e: CameraAccessException) {
                fail()
            } catch (e: RuntimeException) {
                fail()
            }
        }

        private fun fail() {
            if (runs) tell("off", mapOf("what" to "cam", "why" to "The camera cannot be used now. Another app may have it."))
        }

        private fun draw() {
            if (!runs) return
            cameraHere.postDelayed(::draw, 1000L / Packer.PICTURES)
            guarded { take(madeUp(count), 0, false) }
        }

        @SuppressLint("MissingPermission")
        private fun open() {
            val cameras = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
            val all = cameras.cameraIdList.map { it to cameras.getCameraCharacteristics(it) }
            val (id, its) = all.firstOrNull { it.second.get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_FRONT } ?: all.firstOrNull() ?: return fail()
            front = its.get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_FRONT
            sensor = its.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
            val sizes = its.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)?.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
            // Packers want sides that 16 goes into.
            val size = sizes.filter { it.width % 16 == 0 && it.height % 16 == 0 }.minByOrNull { abs(it.width * it.height - 640 * 480) } ?: return fail()
            val pace = its.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty().filter { it.upper >= Packer.PICTURES }.minWithOrNull(compareBy<Range<Int>> { it.upper }.thenBy { it.lower })
            val reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2).also { reader = it }
            reader.setOnImageAvailableListener({ from ->
                from.acquireLatestImage()?.use { image ->
                    val now = System.nanoTime()
                    // A camera may give more than are sent.
                    if (runs && now - last >= 1_000_000_000L / Packer.PICTURES - 8_000_000) {
                        last = now
                        guarded { take(Picture.of(image), turn(), front) }
                    }
                }
            }, cameraHere)
            cameras.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    device = camera
                    if (!runs) return camera.close()
                    guarded { begin(camera, reader.surface, pace) }
                }

                override fun onDisconnected(camera: CameraDevice) {
                    camera.close()
                    fail()
                }

                override fun onError(camera: CameraDevice, error: Int) {
                    camera.close()
                    fail()
                }
            }, cameraHere)
        }

        private fun begin(camera: CameraDevice, surface: Surface, pace: Range<Int>?) {
            @Suppress("DEPRECATION")
            camera.createCaptureSession(listOf(surface), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(session: CameraCaptureSession) = guarded {
                    if (!runs) return@guarded
                    val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                        addTarget(surface)
                        if (pace != null) set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, pace)
                    }
                    session.setRepeatingRequest(request.build(), null, cameraHere)
                }

                override fun onConfigureFailed(session: CameraCaptureSession) = fail()
            }, cameraHere)
        }

        /** How often a picture has to be turned to stand upright, as the phone is held now. */
        private fun turn(): Int {
            @Suppress("DEPRECATION")
            val held = activity.windowManager.defaultDisplay.rotation * 90
            return (if (front) sensor + held else sensor - held + 360) / 90 % 4
        }

        private fun take(picture: Picture, turn: Int, mirrored: Boolean) {
            count++
            // Half as large is enough for a tile.
            mirror.show(picture, turn, mirrored, 2)
            val bits = bits
            if (bits == 0) return
            val now = System.nanoTime()
            // Not more than twice a second.
            val needed = key && now - keyed > 500_000_000
            if (needed) {
                key = false
                keyed = now
            }
            val packer = packer ?: Packer(picture.width, picture.height, bits) { bytes, isKey -> send(if (isKey) KEY else PICTURE, latest, bytes) }.also { packer = it }
            latest = turn
            packer.pack(picture, needed, bits)
        }

        private var latest = 0

        fun close() {
            runs = false
            cameraHere.post {
                device?.close()
                reader?.close()
                packer?.close()
                main.post { mirror.close() }
            }
        }
    }

    private companion object {
        const val SOUND = 1
        const val PICTURE = 2
        const val KEY = 3
        const val PERMISSION = 72
    }
}
