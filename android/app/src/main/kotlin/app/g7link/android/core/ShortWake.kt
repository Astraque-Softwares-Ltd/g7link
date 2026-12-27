// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.content.Context
import android.os.PowerManager

/**
 * Keeps the phone's processor awake for [forMs] at most, so that something short
 * ends when it should with the screen off: timers stand still while it sleeps.
 * Closing it lets the phone sleep again earlier.
 */
internal fun stayAwake(context: Context, why: String, forMs: Long): AutoCloseable {
    val lock = context.getSystemService(PowerManager::class.java)
        ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "g7link:$why")
        ?.apply { setReferenceCounted(false) }
    runCatching { lock?.acquire(forMs) }
    return AutoCloseable { runCatching { if (lock?.isHeld == true) lock.release() } }
}
