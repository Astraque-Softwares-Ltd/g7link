// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.annotation.SuppressLint
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.os.Build
import android.util.Pair
import java.io.OutputStream
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

/** The apps that have a window open on a PC, by user ID. One app may have two. */
internal class OpenApps {
    private val windows = HashMap<Int, Int>()

    /** A new set with every change, so a reader can tell by the set alone. */
    @Volatile var now: Set<Int> = emptySet()
        private set

    @Synchronized
    fun opened(uid: Int) {
        windows[uid] = (windows[uid] ?: 0) + 1
        now = windows.keys.toSet()
    }

    @Synchronized
    fun closed(uid: Int) {
        val left = (windows[uid] ?: return) - 1
        if (left > 0) windows[uid] = left else windows.remove(uid)
        now = windows.keys.toSet()
    }
}

/** Takes the sound of some apps off the phone's speaker, and gives it here. */
internal interface AppCapture {
    /** Fills [into]; under zero once it has to be opened again. Blocks for as long as the sound takes. */
    fun read(into: ByteArray): Int

    /** Goes on with the sound of [uids] (never none) instead. Returns at once. */
    fun follow(uids: Set<Int>)

    fun close()
}

/**
 * Streams the sound of the apps with a window open on the PC, whichever
 * those are at the time, and silence while there are none.
 */
internal class AppSoundStream(
    private val apps: () -> Set<Int>,
    private val open: (Set<Int>) -> AppCapture?,
    private val pause: (Long) -> Unit = Thread::sleep,
) {
    /** Until [out] fails (throws) or the sound can't be had: false when it never could. */
    fun run(out: OutputStream): Boolean {
        val buffer = ByteArray(PACKET_BYTES)
        val silence = ByteArray(PACKET_BYTES)
        var capture: AppCapture? = null
        var following = emptySet<Int>()
        var worked = false
        var failures = 0
        try {
            while (true) {
                val wanted = apps()
                if (wanted.isEmpty()) {
                    capture?.close()
                    capture = null
                    // Keeps the stream going, and finds out when the PC stops listening.
                    out.write(silence)
                    out.flush()
                    pause(PACKET_MS)
                    continue
                }
                val running = capture ?: (open(wanted) ?: return worked).also {
                    capture = it
                    following = wanted
                }
                if (wanted != following) {
                    running.follow(wanted)
                    following = wanted
                }
                val read = running.read(buffer)
                if (read <= 0) {
                    running.close()
                    capture = null
                    if (++failures >= MAX_FAILURES) return worked
                    continue
                }
                failures = 0
                worked = true
                out.write(buffer, 0, read)
                out.flush()
            }
        } finally {
            capture?.close()
        }
    }

    companion object {
        /** 10 ms of 48 kHz 16-bit stereo. */
        const val PACKET_BYTES = 48_000 / 100 * 2 * 2
        private const val PACKET_MS = 10L
        private const val MAX_FAILURES = 3
    }
}

/**
 * [AppCapture] with an audio policy of Android's own, as scrcpy's playback
 * capture has one: the media and games of the matching apps go to this
 * recorder, at full level whatever the phone's volume, and everything else
 * stays where it plays: other apps, and these apps' calls, alarms and
 * notifications. Android ends the policy by itself if this process dies.
 */
@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "SoonBlockedPrivateApi", "BlockedPrivateApi", "MissingPermission")
internal class PolicyCapture private constructor(
    private val policy: Any,
    private val mix: Any,
    private val record: AudioRecord,
) : AppCapture {
    /** Changing the apps takes a tenth of a second, longer than a read may wait. */
    private val changes = Executors.newSingleThreadExecutor { Thread(it, "app-sound").apply { isDaemon = true } }

    /** The apps couldn't be changed in place: it has to be opened again. */
    @Volatile private var stale = false

    override fun read(into: ByteArray): Int = if (stale) -1 else record.read(into, 0, into.size)

    override fun follow(uids: Set<Int>) {
        try {
            changes.execute {
                if (runCatching { update(uids) }.getOrDefault(false)) return@execute
                System.err.println("the app sound is opened again for its new apps")
                stale = true
            }
        } catch (_: RejectedExecutionException) {
            // Closed meanwhile.
        }
    }

    /** In place, so an app that stays is heard without a gap (Android 15+). */
    private fun update(uids: Set<Int>): Boolean =
        policy.javaClass.getMethod("updateMixingRules", List::class.java)
            .invoke(policy, listOf(Pair(mix, rule(uids)))) == SUCCESS

    override fun close() {
        changes.shutdown()
        runCatching { record.stop() }
        runCatching { record.release() }
        unregister(policy)
    }

    companion object {
        private const val PACKAGE = "android.media.audiopolicy"

        /** `AudioManager.SUCCESS`. */
        private const val SUCCESS = 0

        /** As Android's own playback capture: what's for listening to. */
        private val USAGES = listOf(
            AudioAttributes.USAGE_MEDIA,
            AudioAttributes.USAGE_GAME,
            AudioAttributes.USAGE_UNKNOWN,
        )

        /** Android takes at most 20 conditions at once. */
        private val MAX_APPS = 20 - USAGES.size

        /** The sound of [uids], or null where Android doesn't allow it. */
        fun open(uids: Set<Int>): PolicyCapture? {
            // Before Android 13 the shell may not (scrcpy's limit too).
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return null
            var registered: Any? = null
            return runCatching {
                val mix = mix(rule(uids))
                val builder = Class.forName("$PACKAGE.AudioPolicy\$Builder")
                val made = builder.getConstructor(android.content.Context::class.java).newInstance(ShellContext.get())
                builder.getMethod("addMix", mix.javaClass).invoke(made, mix)
                val policy = builder.getMethod("build").invoke(made)!!
                val answer = AudioManager::class.java.getDeclaredMethod("registerAudioPolicyStatic", policy.javaClass)
                    .apply { isAccessible = true }
                    .invoke(null, policy)
                check(answer == SUCCESS) { "Android refused the policy ($answer)" }
                registered = policy
                val record = policy.javaClass.getMethod("createAudioRecordSink", mix.javaClass)
                    .invoke(policy, mix) as AudioRecord
                check(record.state == AudioRecord.STATE_INITIALIZED) { "no recorder" }
                record.startRecording()
                PolicyCapture(policy, mix, record)
            }.onFailure { e ->
                registered?.let(::unregister)
                System.err.println("can't capture only some apps: ${e.cause ?: e}")
            }.getOrNull()
        }

        private fun rule(uids: Set<Int>): Any {
            val rules = Class.forName("$PACKAGE.AudioMixingRule")
            val builder = Class.forName("$PACKAGE.AudioMixingRule\$Builder")
            val int = Int::class.javaPrimitiveType
            val made = builder.getConstructor().newInstance()
            builder.getMethod("setTargetMixRole", int).invoke(made, rules.getField("MIX_ROLE_PLAYERS").getInt(null))
            val add = builder.getMethod("addMixRule", int, Any::class.java)
            // Any of these apps, and any of these uses.
            val byUid = rules.getField("RULE_MATCH_UID").getInt(null)
            for (uid in uids.take(MAX_APPS)) add.invoke(made, byUid, uid)
            val byUsage = rules.getField("RULE_MATCH_ATTRIBUTE_USAGE").getInt(null)
            for (usage in USAGES) add.invoke(made, byUsage, AudioAttributes.Builder().setUsage(usage).build())
            return builder.getMethod("build").invoke(made)!!
        }

        private fun mix(rule: Any): Any {
            val mixes = Class.forName("$PACKAGE.AudioMix")
            val builder = Class.forName("$PACKAGE.AudioMix\$Builder")
            val made = builder.getConstructor(rule.javaClass).newInstance(rule)
            val format = AudioFormat.Builder()
                .setSampleRate(48_000)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                .build()
            builder.getMethod("setFormat", AudioFormat::class.java).invoke(made, format)
            builder.getMethod("setRouteFlags", Int::class.javaPrimitiveType)
                .invoke(made, mixes.getField("ROUTE_FLAG_LOOP_BACK").getInt(null))
            return builder.getMethod("build").invoke(made)!!
        }

        private fun unregister(policy: Any) {
            runCatching {
                AudioManager::class.java.getDeclaredMethod("unregisterAudioPolicyAsyncStatic", policy.javaClass)
                    .apply { isAccessible = true }
                    .invoke(null, policy)
            }.onFailure { System.err.println("the app sound's policy stays: ${it.cause ?: it}") }
        }
    }
}
