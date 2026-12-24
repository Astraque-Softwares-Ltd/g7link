// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.view.KeyEvent
import app.g7link.android.elevated.InputServer.openApps
import kotlin.concurrent.thread

/** What the phone plays, captured as the shell, and the music volume. */
internal object ShellSound {
    private const val STREAM_MUSIC = 3
    private const val DEVICE_OUT_REMOTE_SUBMIX = 0x8000
    private const val SUBMIX_POLL_MS = 500L
    private const val SHELL_PACKAGE = "com.android.shell"

    /** `AudioDeviceAttributes.ROLE_OUTPUT`. */
    private const val ROLE_OUTPUT = 2

    /** `AudioDeviceInfo.TYPE_REMOTE_SUBMIX`. */
    private const val TYPE_REMOTE_SUBMIX = 25

    /** `AudioManager.DEVICE_VOLUME_BEHAVIOR_FULL`: always at full volume, whatever the media volume. */
    private const val DEVICE_VOLUME_BEHAVIOR_FULL = 1
    private const val VOLUME_POLL_MS = 30L
    private const val VOLUME_SETTLE_MS = 600L
    private const val MAX_VOLUME_PRESSES = 200

    /**
     * Captures internal device audio at 48 kHz 16-bit stereo PCM in the
     * `shell` process (`CAPTURE_AUDIO_OUTPUT` / `REMOTE_SUBMIX`) without a
     * MediaProjection prompt and streams 10 ms (1920-byte) frames until the
     * socket closes.
     */
    @android.annotation.SuppressLint("MissingPermission", "PrivateApi", "DiscouragedPrivateApi")
    internal fun streamDeviceAudio(out: java.io.OutputStream) {
        val rate = 48_000
        val channelMask = android.media.AudioFormat.CHANNEL_IN_STEREO
        val encoding = android.media.AudioFormat.ENCODING_PCM_16BIT
        val frameBytes = (rate / 100) * 2 * 2 // 1920 bytes = 10 ms
        val minBuf = maxOf(
            android.media.AudioRecord.getMinBufferSize(rate, channelMask, encoding),
            frameBytes * 4,
        )
        val format = android.media.AudioFormat.Builder()
            .setSampleRate(rate)
            .setChannelMask(channelMask)
            .setEncoding(encoding)
            .build()

        fun openRecorder(): android.media.AudioRecord? {
            // 1. Try AudioAttributes.Builder.setInternalCapturePreset(REMOTE_SUBMIX = 8) via reflection.
            runCatching<Unit> {
                val attrBuilder = android.media.AudioAttributes.Builder()
                val setPreset = attrBuilder.javaClass.getMethod(
                    "setInternalCapturePreset",
                    Int::class.javaPrimitiveType,
                )
                setPreset.invoke(attrBuilder, android.media.MediaRecorder.AudioSource.REMOTE_SUBMIX)
                val recBuilder = android.media.AudioRecord.Builder()
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(minBuf)
                val setAttrs = recBuilder.javaClass.getMethod(
                    "setAudioAttributes",
                    android.media.AudioAttributes::class.java,
                )
                setAttrs.invoke(recBuilder, attrBuilder.build())
                val rec = recBuilder.build()
                if (rec.state == android.media.AudioRecord.STATE_INITIALIZED) return rec
                rec.release()
            }
            // 2. Try standard AudioRecord with REMOTE_SUBMIX (8).
            runCatching {
                val rec = android.media.AudioRecord(
                    android.media.MediaRecorder.AudioSource.REMOTE_SUBMIX,
                    rate,
                    channelMask,
                    encoding,
                    minBuf,
                )
                if (rec.state == android.media.AudioRecord.STATE_INITIALIZED) return rec
                rec.release()
            }
            // Nothing else: any other source is the microphone, and the PC
            // asked for what the phone plays, not what it hears.
            return null
        }

        val recorder = openRecorder() ?: return
        try {
            recorder.startRecording()
            thread(isDaemon = true, name = "submix-level") {
                keepSubmixLevel { recorder.recordingState == android.media.AudioRecord.RECORDSTATE_RECORDING }
            }
            val buf = ByteArray(frameBytes)
            while (true) {
                val n = recorder.read(buf, 0, buf.size)
                if (n <= 0) break
                SubmixLevel.amplify(buf, n, submixGain)
                out.write(buf, 0, n)
                out.flush()
            }
        } catch (_: java.io.IOException) {
            // Client disconnected.
        } finally {
            runCatching { recorder.stop() }
            runCatching { recorder.release() }
        }
    }

    /**
     * The sound of the apps in windows, and nothing else the phone plays,
     * until the socket closes. Where Android can't tell apps apart (before
     * 13), all of it, as their sound couldn't be had otherwise.
     */
    internal fun streamAppSound(out: java.io.OutputStream) {
        val had = try {
            AppSoundStream(openApps::now, PolicyCapture::open).run(out)
        } catch (_: java.io.IOException) {
            return // Client disconnected.
        }
        if (!had) streamDeviceAudio(out)
    }

    /** How much the captured sound is turned up to make up for the submix's volume (see [SubmixLevel]). */
    @Volatile private var submixGain = 1f

    /**
     * The remote submix has a media volume of its own, separate from the
     * speaker's and low by default, so the PC would barely hear anything.
     * It used to be raised with the volume key, which showed the volume
     * panel on the phone and turned up whatever Android took the key for.
     * Nothing the user hears or sees is touched now: the submix alone is
     * asked to play at full volume, where Android lets the shell say so, and
     * otherwise the captured samples are turned up by what Android turned
     * them down ([submixGain]). Both are undone when the capture ends.
     */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun keepSubmixLevel(recording: () -> Boolean) {
        var audio: Any? = null
        var submix: Any? = null
        // What the submix's volume did before, to put back; null when it was left alone.
        var before: Int? = null
        try {
            val service = audioService()
            audio = service
            val read = { method: String ->
                service.javaClass.getMethod(method, Int::class.javaPrimitiveType).invoke(service, STREAM_MUSIC) as Int
            }
            // The sound moves to the submix once something plays, which may be later.
            while (recording() && read("getDeviceMaskForStream") and DEVICE_OUT_REMOTE_SUBMIX == 0) {
                Thread.sleep(SUBMIX_POLL_MS)
            }
            if (!recording()) return
            val device = runCatching { submixDevice() }.getOrNull()
            submix = device
            val was = device?.let { submixBehavior(service, it) }
            if (device != null && was != null && was != DEVICE_VOLUME_BEHAVIOR_FULL &&
                setSubmixBehavior(service, device, DEVICE_VOLUME_BEHAVIOR_FULL)
            ) {
                before = was
            }
            while (recording()) {
                val onSubmix = read("getDeviceMaskForStream") and DEVICE_OUT_REMOTE_SUBMIX != 0
                val full = device != null && submixBehavior(service, device) == DEVICE_VOLUME_BEHAVIOR_FULL
                submixGain = if (!onSubmix || full) 1f else SubmixLevel.gainFor(submixVolumeDb(read("getStreamVolume")))
                Thread.sleep(SUBMIX_POLL_MS)
            }
        } catch (e: Exception) {
            System.err.println("can't keep the submix at full volume: $e")
        } finally {
            submixGain = 1f
            val (service, device, behavior) = Triple(audio, submix, before)
            if (service != null && device != null && behavior != null) setSubmixBehavior(service, device, behavior)
        }
    }

    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun audioService(): Any {
        val binder = Class.forName("android.os.ServiceManager")
            .getMethod("getService", String::class.java).invoke(null, "audio") as android.os.IBinder
        return Class.forName("android.media.IAudioService\$Stub")
            .getMethod("asInterface", android.os.IBinder::class.java).invoke(null, binder)!!
    }

    /** The remote submix as an `AudioDeviceAttributes` (output, address "0"). */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun submixDevice(): Any {
        val int = Int::class.javaPrimitiveType
        return Class.forName("android.media.AudioDeviceAttributes")
            .getConstructor(int, int, String::class.java)
            .newInstance(ROLE_OUTPUT, TYPE_REMOTE_SUBMIX, "0")
    }

    /** How the submix's volume behaves (variable, full...), or null when Android won't say. */
    private fun submixBehavior(audio: Any, submix: Any): Int? = runCatching {
        audio.javaClass.getMethod("getDeviceVolumeBehavior", submix.javaClass).invoke(audio, submix) as Int
    }.getOrNull()

    /**
     * Sets how the submix's volume behaves: full (always at full volume,
     * whatever the media volume) or back to what it was. Only the submix: no
     * other device's volume changes, and no volume panel shows. False when
     * Android refuses (it takes MODIFY_AUDIO_ROUTING, which the shell has on
     * stock Android).
     */
    private fun setSubmixBehavior(audio: Any, submix: Any, behavior: Int): Boolean = runCatching {
        audio.javaClass
            .getMethod("setDeviceVolumeBehavior", submix.javaClass, Int::class.javaPrimitiveType, String::class.java)
            .invoke(audio, submix, behavior, SHELL_PACKAGE)
        submixBehavior(audio, submix) == behavior
    }.onFailure { System.err.println("the submix's volume stays as it is: ${it.cause ?: it}") }.getOrDefault(false)

    /** How far below full volume the submix plays media at volume [index], in dB (NaN when unknown). */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun submixVolumeDb(index: Int): Float = runCatching {
        val int = Int::class.javaPrimitiveType
        Class.forName("android.media.AudioSystem")
            .getMethod("getStreamVolumeDB", int, int, int)
            .invoke(null, STREAM_MUSIC, index, DEVICE_OUT_REMOTE_SUBMIX) as Float
    }.getOrDefault(Float.NaN)

    /** Reads a value of the music stream from the audio service, by the method's name. */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun musicStreamReader(): (String) -> Int {
        val audio = audioService()
        return { method ->
            audio.javaClass.getMethod(method, Int::class.javaPrimitiveType).invoke(audio, STREAM_MUSIC) as Int
        }
    }

    @Volatile private var volumeTarget = -1
    private val steppingVolume = java.util.concurrent.atomic.AtomicBoolean(false)

    /**
     * Moves the music volume to [target] with the volume keys, for phones that
     * ignore the app's own request (FuntouchOS, unless the screen is being
     * touched). A slider sends many values, so the newest one is what it heads for.
     */
    internal fun stepVolumeTo(target: Int, injector: Injector) {
        volumeTarget = target
        if (!steppingVolume.compareAndSet(false, true)) return
        thread(isDaemon = true, name = "volume-keys") {
            try {
                val read = musicStreamReader()
                var presses = 0
                var unchanged = 0
                while (presses++ < MAX_VOLUME_PRESSES) {
                    val now = read("getStreamVolume")
                    val wanted = volumeTarget
                    if (now == wanted) break
                    injector.pressKey(if (now < wanted) KeyEvent.KEYCODE_VOLUME_UP else KeyEvent.KEYCODE_VOLUME_DOWN)
                    // The key lands a moment later, so wait for it instead of
                    // reading straight away and pressing again on top of it.
                    var moved = false
                    var waited = 0L
                    while (!moved && waited < VOLUME_SETTLE_MS) {
                        Thread.sleep(VOLUME_POLL_MS)
                        waited += VOLUME_POLL_MS
                        moved = read("getStreamVolume") != now
                    }
                    // A first press can just show the volume panel. Keys that keep
                    // changing nothing: stop, don't press forever.
                    unchanged = if (moved) 0 else unchanged + 1
                    if (unchanged >= 3) break
                }
            } catch (e: Exception) {
                System.err.println("can't step the volume: $e")
            } finally {
                steppingVolume.set(false)
            }
        }
    }
}
