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
import java.util.concurrent.ConcurrentHashMap

/**
 * Whether Developer options, USB debugging and Wireless debugging are on.
 *
 * From Android 17 an app that reads these is told "0" whatever they are, and
 * no permission changes that (writing them still works). So a "0" there says
 * nothing, and what counts is the last word of someone who knows: the helper,
 * which runs as the shell and reads them as they are ([REQUEST]), or G7 Link
 * itself when it was the one to write. After a change by anyone else a
 * setting isn't known until the helper reads it again, which is never to be
 * taken for off.
 */
internal object DebuggingSettings {
    enum class Setting(val key: String) {
        Developer(Settings.Global.DEVELOPMENT_SETTINGS_ENABLED),
        Usb(Settings.Global.ADB_ENABLED),
        Wireless("adb_wifi_enabled"),
    }

    private const val TAG = "DebuggingSettings"
    private const val PREFS = "debugging_settings"

    /** Asks the helper for a [report]. */
    const val REQUEST = "Q"
    private const val REPORT = "DBG"

    /** A change this soon after G7 Link wrote the setting is that write. */
    private const val OWN_MS = 2_000L
    private val written = ConcurrentHashMap<Setting, Long>()

    /** Whether Android may hide them from apps: since Android 17. */
    val hidden: Boolean get() = Build.VERSION.SDK_INT >= 37

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** Whether [setting] is on; null when that isn't known. */
    fun isOn(context: Context, setting: Setting): Boolean? {
        val read = runCatching { Settings.Global.getInt(context.contentResolver, setting.key, 0) == 1 }.getOrDefault(false)
        val prefs = prefs(context)
        val said = if (prefs.contains(setting.key)) prefs.getBoolean(setting.key, false) else null
        return known(read, hidden, said)
    }

    /** Android only ever hides that a setting is on, so one [read] as on is. */
    internal fun known(read: Boolean, hidden: Boolean, said: Boolean?): Boolean? = when {
        read -> true
        !hidden -> false
        else -> said
    }

    /** Turns [setting] on or off; false when Android refuses. */
    fun write(context: Context, setting: Setting, on: Boolean): Boolean {
        written[setting] = System.nanoTime()
        val done = runCatching { Settings.Global.putInt(context.contentResolver, setting.key, if (on) 1 else 0) }
            .onFailure { Log.i(TAG, "can't change ${setting.key}", it) }
            .getOrDefault(false)
        if (done) note(context, setting, on)
        return done
    }

    /** Keeps what [setting] was found to be. */
    fun note(context: Context, setting: Setting, on: Boolean) = prefs(context).edit { putBoolean(setting.key, on) }

    /** Calls [onChange] whenever one of them changes, and whether that was G7 Link's doing. */
    fun watch(context: Context, onChange: (setting: Setting, ours: Boolean) -> Unit) {
        for (setting in Setting.entries) {
            val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
                override fun onChange(selfChange: Boolean) {
                    val ours = written[setting]?.let { System.nanoTime() - it < OWN_MS * 1_000_000 } == true
                    if (!ours) prefs(context).edit { remove(setting.key) }
                    onChange(setting, ours)
                }
            }
            runCatching {
                context.contentResolver.registerContentObserver(Settings.Global.getUriFor(setting.key), false, observer)
            }.onFailure { Log.i(TAG, "can't watch ${setting.key}", it) }
        }
    }

    // ---- The helper's side ----

    /** What the helper read for each [Setting], in order, as one line; null for one it couldn't read. */
    fun report(read: List<String?>): String =
        (listOf(REPORT) + read.map { if (it == null) "?" else if (it.trim() == "1") "1" else "0" }).joinToString("\t")

    /** The settings a [report] tells of, or null when [line] isn't one. */
    internal fun parse(line: String): Map<Setting, Boolean>? {
        val parts = line.split('\t')
        if (parts.size != Setting.entries.size + 1 || parts[0] != REPORT) return null
        return Setting.entries.zip(parts.drop(1)).mapNotNull { (setting, value) ->
            when (value) {
                "1" -> setting to true
                "0" -> setting to false
                else -> null
            }
        }.toMap()
    }

    /** Keeps what the helper says in [line]; false when it isn't a [report]. */
    fun keep(context: Context, line: String): Boolean {
        val report = parse(line) ?: return false
        prefs(context).edit { report.forEach { (setting, on) -> putBoolean(setting.key, on) } }
        return true
    }
}
