// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import android.os.StatFs
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream

/**
 * Whether an upload of `size` bytes can't be written over a file of `replaced`
 * bytes (0 for none) with `free` bytes left, whose own room it gets as well.
 * Without knowing `free` (null), it may fit.
 */
internal fun surelyTooLarge(size: Long, replaced: Long, free: Long?): Boolean =
    free != null && size - replaced.coerceAtLeast(0L) > free

/** Bytes free on a volume: `sure` for this app, and the `most` that could still be written. */
internal data class FreeSpace(val sure: Long, val most: Long)

/** What's free on the volume `dir` is on, or null when Android doesn't say. */
internal fun freeSpace(dir: File): FreeSpace? = runCatching {
    val volume = StatFs(dir.path)
    // The most is with what Android keeps in reserve, as its own storage service may
    // use it, and with the rest of a replaced file's last block.
    val most = volume.freeBytes + volume.blockSizeLong
    if (volume.totalBytes > 0L) FreeSpace(sure = volume.availableBytes, most = most) else null
}.getOrNull()

/**
 * Fails if what was written to `output` couldn't be stored: closing a file
 * doesn't tell. What can't be synced, like a pipe to another app, is let be.
 */
internal fun requireStored(output: OutputStream) {
    val fd = (output as? FileOutputStream)?.fd ?: return
    try {
        Os.fsync(fd)
    } catch (e: ErrnoException) {
        if (e.errno == OsConstants.ENOSPC || e.errno == OsConstants.EDQUOT || e.errno == OsConstants.EIO) throw e
    }
}
