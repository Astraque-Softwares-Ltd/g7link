// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import app.g7link.core.StorageEntry
import app.g7link.core.StorageExpect
import app.g7link.core.StorageFailure
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.attribute.BasicFileAttributes

/**
 * Whether `found`, as a listing gives it now, is what a PC expects there. A
 * folder never is, and a time that isn't known is 0 in both.
 */
internal fun isExpected(found: StorageEntry?, expect: StorageExpect): Boolean {
    val file = expect.file ?: return found == null
    return found != null &&
        !found.isDir &&
        found.size == file.size &&
        found.modified.coerceAtLeast(0L) == file.modified
}

/** Fails when `found` isn't what the PC expects: it was changed meanwhile. */
internal fun requireExpected(found: StorageEntry?, expect: StorageExpect) {
    if (!isExpected(found, expect)) throw StorageFailure.Conflict()
}

/** What [readFolder] lists for `file`, or null when nothing is there. */
internal fun lookAt(file: File): StorageEntry? = try {
    storageEntry(file.name, Files.readAttributes(file.canonicalFile.toPath(), BasicFileAttributes::class.java))
        ?: throw StorageFailure.Failed("not a file or folder")
} catch (_: IOException) {
    if (!Files.notExists(file.toPath(), LinkOption.NOFOLLOW_LINKS)) {
        throw StorageFailure.Failed("couldn't read what's there")
    }
    null
}
