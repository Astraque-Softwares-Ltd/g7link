// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import app.g7link.android.files.ReceivedFiles
import app.g7link.core.StorageEntry
import app.g7link.core.StorageExpect
import app.g7link.core.StorageFailure
import app.g7link.core.StorageWriteDone
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files
import java.util.UUID

/** How an upload gets to its place in shared storage. */
internal enum class Placing {
    /**
     * Copied to a hidden file in the same folder, then renamed: whatever ends
     * the app meanwhile, a file under its own name is a whole one.
     */
    BESIDE,

    /** Copied over the file that's there. */
    OVER,

    /** Not at all: it can't fit. */
    NO_ROOM,
}

/**
 * How to place an upload of `size` bytes over a file of `replaced` bytes (null
 * when it's new). A file in the gallery is written over, as Android would take a
 * renamed one for another: it would lose its favourite mark and its albums.
 */
internal fun howToPlace(size: Long, replaced: Long?, inGallery: Boolean, space: FreeSpace?): Placing = when {
    surelyTooLarge(size, replaced = replaced ?: 0L, free = space?.most) -> Placing.NO_ROOM
    replaced == null -> Placing.BESIDE
    inGallery || space == null || size > space.sure - ROOM_TO_SPARE -> Placing.OVER
    else -> Placing.BESIDE
}

/** Whether Android shows `file` as a picture, video or sound, going by its name as Android does. */
internal fun isInGallery(file: File): Boolean =
    PhoneStorage.isMediaFile(file) ||
        ReceivedFiles.mimeOf(file.name).substringBefore('/') in setOf("image", "video", "audio")

/**
 * Puts the upload `staged` at `dest`, dated `modified`, when `expect` is given
 * only over what it says. `staged` is only read.
 */
internal fun placeUpload(
    staged: File,
    dest: File,
    modified: Long?,
    expect: StorageExpect?,
    inGallery: Boolean,
    space: FreeSpace?,
    copy: (from: File, to: File) -> Unit = ::copyStored,
) {
    fun copyTo(file: File) {
        try {
            copy(staged, file)
        } catch (e: Exception) {
            throw StorageFailure.Failed(e.message ?: "write failed")
        }
        if (modified != null && modified >= 0L) file.setLastModified(modified)
    }

    val found = lookAt(dest)
    if (expect != null) requireExpected(found, expect)
    if (found?.isDir == true) throw StorageFailure.Invalid("destination is a directory")
    when (howToPlace(staged.length(), found?.size?.toLong(), inGallery, space)) {
        Placing.NO_ROOM -> throw StorageFailure.NoSpace()
        Placing.OVER -> copyTo(dest)
        Placing.BESIDE -> {
            val beside = File(dest.parentFile, besideName(System.currentTimeMillis()))
            val placed = try {
                copyTo(beside)
                if (expect != null) requireExpected(lookAt(dest), expect)
                if (found == null) {
                    renameToFree(beside, dest)
                } else {
                    beside.renameTo(dest) || throw StorageFailure.Failed("write failed")
                }
            } finally {
                beside.delete()
            }
            if (placed) return
            if (expect != null) throw StorageFailure.Conflict()
            // What took the name meanwhile is replaced, as if it had been there before.
            placeUpload(staged, dest, modified, expect = null, inGallery, space, copy)
        }
    }
}

private fun copyStored(from: File, to: File) {
    FileInputStream(from).use { input ->
        FileOutputStream(to).use { output ->
            input.copyTo(output)
            output.fd.sync()
        }
    }
}

/** Renames `file` to `dest`, or returns false when something has that name already. */
internal fun renameToFree(file: File, dest: File): Boolean = try {
    Files.move(file.toPath(), dest.toPath())
    true
} catch (_: FileAlreadyExistsException) {
    false
} catch (_: IOException) {
    throw StorageFailure.Failed("write failed")
}

/** The answer to a write: the file as a listing has it now, with 0 for what isn't known. */
internal fun writtenAs(found: StorageEntry?): StorageWriteDone = StorageWriteDone(
    size = found?.size ?: 0uL,
    modified = found?.modified?.coerceAtLeast(0L) ?: 0L,
)

/** Clears folders of the hidden files that uploads left when the app was killed. */
internal class LeftOverUploads {
    private var cleared: String? = null
    private var clearedAt = 0L

    /** Deletes those in `dir` that are more than a day old. */
    @Synchronized
    fun clear(dir: File, now: Long = System.currentTimeMillis()) {
        // Many uploads often go to one folder, and it may hold thousands of files.
        if (dir.path == cleared && now - clearedAt in 0L until HOUR_MS) return
        cleared = dir.path
        clearedAt = now
        dir.list { _, name -> isLeftOver(name, now) }?.forEach { File(dir, it).delete() }
    }
}

/**
 * A name for the hidden file of an upload that starts `now`. It says when, as
 * the file's own date is the upload's. Listings leave it out.
 */
internal fun besideName(now: Long): String = "$BESIDE_PREFIX$now-${UUID.randomUUID()}"

internal fun isLeftOver(name: String, now: Long): Boolean {
    if (!name.startsWith(BESIDE_PREFIX)) return false
    val started = name.removePrefix(BESIDE_PREFIX).substringBefore('-', missingDelimiterValue = "").toLongOrNull()
    return started != null && now - started > DAY_MS
}

private const val BESIDE_PREFIX = ".g7link-part-"
private const val HOUR_MS = 60 * 60 * 1000L
private const val DAY_MS = 24 * HOUR_MS

/** What a copy beside the old file leaves free, as an incoming transfer does. */
private const val ROOM_TO_SPARE = 64L * 1024 * 1024
