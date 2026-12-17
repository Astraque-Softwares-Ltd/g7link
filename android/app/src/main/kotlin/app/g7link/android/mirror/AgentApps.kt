// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.Build
import app.g7link.android.elevated.Elevated
import app.g7link.core.AppActed

/**
 * The apps an agent on a PC may use: the ones this phone's user is building,
 * which Android marks as debuggable, and Expo Go, which runs them. Never
 * another app, whatever the PC asks.
 */
object AgentApps {
    data class App(val pkg: String, val label: String, val uid: Int = -1)

    private const val EXPO_GO = "host.exp.exponent"

    internal fun mayUse(pkg: String, flags: Int, own: String): Boolean =
        pkg != own && (pkg == EXPO_GO || flags and ApplicationInfo.FLAG_DEBUGGABLE != 0)

    fun mayUse(context: Context, pkg: String): Boolean = list(context).any { it.pkg == pkg }

    /** The answer to an agent looking for [name]. */
    fun find(context: Context, name: String): AppActed {
        val apps = list(context)
        val found = match(name, apps) ?: return AppActed.NoApp(apps.map { it.label }.distinct().take(MAX_NAMES))
        return AppActed.Found(found.pkg, found.label)
    }

    /** The answer to an agent reading [pkg]'s own log, open or not (blocking). */
    fun log(context: Context, pkg: String): AppActed {
        val app = list(context).firstOrNull { it.pkg == pkg } ?: return AppActed.NoApp(emptyList())
        val text = Elevated.appLog(app.uid, MAX_LOG_BYTES) ?: return AppActed.Failed
        return AppActed.Log(text)
    }

    /**
     * The app called [name]: by its package, else by its name, else the one
     * app whose name or package has [name] in it. Null when it could be
     * several, so the agent picks, not G7 Link.
     */
    internal fun match(name: String, apps: List<App>): App? {
        val wanted = name.trim()
        if (wanted.isEmpty()) return null
        apps.firstOrNull { it.pkg == wanted }?.let { return it }
        val named = apps.filter { it.label.equals(wanted, ignoreCase = true) }
        if (named.isNotEmpty()) return named.singleOrNull()
        return apps.singleOrNull {
            it.label.contains(wanted, ignoreCase = true) || it.pkg.contains(wanted, ignoreCase = true)
        }
    }

    private fun list(context: Context): List<App> {
        val manager = context.packageManager
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val found = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            manager.queryIntentActivities(launcher, PackageManager.ResolveInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            manager.queryIntentActivities(launcher, 0)
        }
        return found
            .map { it.activityInfo }
            .filter { mayUse(it.packageName, it.applicationInfo?.flags ?: 0, context.packageName) }
            .distinctBy { it.packageName }
            .map {
                App(
                    it.packageName,
                    it.loadLabel(manager).toString().trim().ifEmpty { it.packageName },
                    it.applicationInfo?.uid ?: -1,
                )
            }
            .sortedBy { it.label.lowercase() }
    }

    private const val MAX_NAMES = 30

    /** `mirror::MAX_LOG_BYTES` takes the end of it: this much is kept here already. */
    private const val MAX_LOG_BYTES = 64 * 1024
}
