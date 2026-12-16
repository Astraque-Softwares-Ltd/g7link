// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.content.Context
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** How long a computer allowed to debug this phone stays allowed, in ms; 0 for good. */
private const val SETTING = "adb_allowed_connection_time"

/** What Elevated's shell runs to change that, before the ms. */
internal const val ADB_EXPIRY_COMMAND = "settings put global $SETTING "

/** Whether [command] changes that and nothing else. */
internal fun isAdbExpiryCommand(command: String): Boolean {
    val ms = command.removePrefix(ADB_EXPIRY_COMMAND)
    return command.startsWith(ADB_EXPIRY_COMMAND) && ms.length in 1..18 && ms.all { it in '0'..'9' }
}

/**
 * Keep this phone connected: Android forgets the computers (and the apps)
 * allowed to debug this phone 7 days after they last connected by cable, and
 * Elevated with them. While the user wants that (they do unless they say
 * otherwise), G7 Link turns the limit off once Elevated runs through adb, and
 * puts it back when they no longer do.
 *
 * Developer options has the same setting. Whoever changes it there has
 * decided: G7 Link follows, and never sets it again by itself.
 */
object AdbExpiry {
    private const val TAG = "AdbExpiry"
    /** Android's own limit: 7 days. */
    const val ANDROID_DEFAULT_MS = 604_800_000L

    private const val PREFS = "adb_expiry"
    private const val KEEP = "keep"
    private const val OFF = "off"
    private const val BEFORE = "before"
    /** The user has read that G7 Link turns the limit off. */
    private const val TOLD = "told"

    /** How long the shell has to change the setting. */
    private const val WRITE_MS = 2_000L
    private const val LOOK_MS = 100L
    /** For the helper to be gone once adb is off. */
    private const val HELPER_STOP_MS = 2_000L

    /** What G7 Link remembers about the limit. */
    internal data class Memory(
        /** The user wants allowed computers to stay allowed. */
        val keep: Boolean = true,
        /** The limit was off when last seen, for that reason. */
        val off: Boolean = false,
        /** The limit before G7 Link turned it off; null when it was off already, or never was. */
        val before: Long? = null,
    )

    internal enum class Change { None, TurnOff, PutBack }

    /**
     * What to do about a limit of [now] ms, and what to remember from here on.
     * [developerOptions]: turning those off resets the limit too, which says
     * nothing about what the user wants.
     */
    internal fun next(now: Long, memory: Memory, developerOptions: Boolean = true): Pair<Change, Memory> = when {
        memory.keep && now == 0L -> Change.None to memory.copy(off = true)
        memory.keep && memory.off && developerOptions ->
            // Turned on again in Developer options.
            Change.None to Memory(keep = false)
        memory.keep && memory.off -> Change.None to Memory()
        memory.keep -> Change.TurnOff to memory.copy(before = now)
        now == 0L && memory.off -> Change.PutBack to memory
        // Turned off in Developer options.
        now == 0L -> Change.None to Memory(keep = true, off = true)
        else -> Change.None to Memory(keep = false)
    }

    private lateinit var context: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Mutex()

    /** Whether this Android forgets computers at all: since 11. */
    val exists: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R

    private val _keep = MutableStateFlow(true)
    /** Whether the user wants allowed computers to stay allowed. */
    val keep: StateFlow<Boolean> = _keep.asStateFlow()

    fun init(context: Context) {
        this.context = context.applicationContext
        _keep.value = load().keep
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                scope.launch { follow() }
            }
        }
        runCatching {
            context.contentResolver.registerContentObserver(Settings.Global.getUriFor(SETTING), false, observer)
        }.onFailure { Log.i(TAG, "can't watch how long adb stays allowed", it) }
    }

    /** The setup steps said what G7 Link does, so no notification has to. */
    fun told() = prefs().edit { putBoolean(TOLD, true) }

    /** Elevated runs through adb now: turns the limit off, or puts it back if that's still to do. */
    fun onStarted() {
        scope.launch {
            lock.withLock {
                val now = limit() ?: return@withLock
                val (change, memory) = next(now, load())
                save(memory)
                carryOut(change, memory)
                tellOnce()
            }
        }
    }

    /** Says what G7 Link changed to a user who hasn't read it yet; next time, if notifications are off now. */
    private fun tellOnce() {
        val memory = load()
        if (!memory.off || memory.before == null || prefs().getBoolean(TOLD, false)) return
        if (AdbExpiryNotification.show(context)) told()
    }

    /** The user's choice, made on the switch. */
    fun set(keep: Boolean) {
        _keep.value = keep
        told()
        scope.launch {
            lock.withLock {
                val now = limit()
                // Off already: it stays so, or goes back on, whoever turned it off.
                val chosen = load().copy(keep = keep, off = now == 0L)
                save(chosen)
                // Turning it off is for Elevated; without it there's nobody to keep.
                if (now == null || (keep && !Elevated.runsThroughAdb)) return@withLock
                val (change, memory) = next(now, chosen)
                save(memory)
                carryOut(change, memory)
            }
        }
    }

    /**
     * Elevated is being turned off, and with it the reason for G7 Link's
     * change: puts it back. One that somebody else made stays.
     */
    suspend fun onForget() = lock.withLock {
        val memory = load()
        if (memory.off && memory.before != null && limit() == 0L && write(memory.before)) {
            save(Memory(keep = memory.keep))
        }
    }

    /** The setting changed: by G7 Link, or by the user in Developer options. */
    private suspend fun follow() = lock.withLock {
        // Android 17 doesn't say. Adb goes off with them, and the helper a moment later.
        if (DebuggingSettings.hidden && limit() != 0L) delay(HELPER_STOP_MS)
        val developerOptions =
            DebuggingSettings.isOn(context, DebuggingSettings.Setting.Developer) ?: Elevated.runsThroughAdb
        val (change, memory) = next(limit() ?: return@withLock, load(), developerOptions)
        // What's still to do waits for Elevated.
        if (change == Change.None) save(memory)
    }

    private suspend fun carryOut(change: Change, memory: Memory) {
        when (change) {
            Change.None -> Unit
            Change.TurnOff -> {
                if (!write(0)) return
                save(memory.copy(off = true))
                Log.i(TAG, "computers allowed to debug this phone stay allowed")
            }
            Change.PutBack -> {
                if (!write(memory.before ?: ANDROID_DEFAULT_MS)) return
                save(Memory(keep = false))
                Log.i(TAG, "computers allowed to debug this phone are forgotten again after a while")
            }
        }
    }

    /**
     * Changes the limit through Elevated's shell, or else by itself, and reads
     * it back. A phone that refuses keeps its limit, and everything else works.
     */
    private suspend fun write(ms: Long): Boolean {
        if (Elevated.runCommand("$ADB_EXPIRY_COMMAND$ms")) {
            repeat((WRITE_MS / LOOK_MS).toInt()) {
                if (limit() == ms) return true
                delay(LOOK_MS)
            }
        }
        runCatching { Settings.Global.putLong(context.contentResolver, SETTING, ms) }
        return (limit() == ms).also { done -> if (!done) Log.i(TAG, "this phone keeps its limit for adb") }
    }

    /** The limit now, in ms; null when this phone has none, or doesn't say. */
    private fun limit(): Long? = if (!exists) null else runCatching {
        Settings.Global.getLong(context.contentResolver, SETTING, ANDROID_DEFAULT_MS)
    }.onFailure { Log.i(TAG, "can't read how long adb stays allowed", it) }.getOrNull()

    private fun prefs() = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun load(): Memory = prefs().run {
        Memory(getBoolean(KEEP, true), getBoolean(OFF, false), getLong(BEFORE, 0).takeIf { it > 0 })
    }

    private fun save(memory: Memory) {
        prefs().edit {
            putBoolean(KEEP, memory.keep)
            putBoolean(OFF, memory.off)
            if (memory.before == null) remove(BEFORE) else putLong(BEFORE, memory.before)
        }
        _keep.value = memory.keep
    }
}
