// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import android.database.Cursor
import android.provider.DocumentsContract
import app.g7link.core.StorageEntry
import app.g7link.core.StorageFailure
import app.g7link.core.StorageListing
import java.io.File
import java.io.IOException
import java.nio.file.AccessDeniedException
import java.nio.file.DirectoryIteratorException
import java.nio.file.DirectoryStream
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.NoSuchFileException
import java.nio.file.NotDirectoryException
import java.nio.file.Path
import java.nio.file.attribute.BasicFileAttributes

/**
 * What the folder `dir` holds, without what `isShown` keeps from PCs. A PC that
 * syncs the folder takes a missing file for a deleted one, so a listing that
 * lacks something which couldn't be read says that it's incomplete.
 */
internal fun readFolder(
    dir: File,
    isShown: (File) -> Boolean,
    open: (Path) -> DirectoryStream<Path> = { Files.newDirectoryStream(it) },
    look: (Path) -> BasicFileAttributes = { Files.readAttributes(it, BasicFileAttributes::class.java) },
): StorageListing {
    val folder = dir.toPath()
    val entries = ArrayList<StorageEntry>()
    var incomplete = false
    try {
        open(folder).use { children ->
            for (child in children) {
                val name = child.fileName.toString()
                if (!isListedName(name)) continue
                try {
                    val target = child.toFile().canonicalFile
                    if (!isShown(target)) continue
                    storageEntry(name, look(target.toPath()))?.let { entries.add(it) }
                } catch (_: IOException) {
                    // What was deleted just now is rightly missing. A link to nothing is still there.
                    if (!Files.notExists(child, LinkOption.NOFOLLOW_LINKS)) incomplete = true
                }
            }
        }
    } catch (_: DirectoryIteratorException) {
        // Reading broke off: the rest of the folder isn't known.
        incomplete = true
    } catch (e: IOException) {
        throw when (e) {
            is NoSuchFileException, is NotDirectoryException -> StorageFailure.NotFound()
            is AccessDeniedException -> StorageFailure.Denied()
            else -> StorageFailure.Failed("couldn't read the folder")
        }
    }
    // Deleted meanwhile, it would look like a folder that was emptied.
    if (Files.notExists(folder)) throw StorageFailure.NotFound()
    return StorageListing(entries = entries, incomplete = incomplete)
}

/** The entry a listing has for a file or folder, or null for anything else (a socket, say). */
internal fun storageEntry(name: String, found: BasicFileAttributes): StorageEntry? {
    if (!found.isDirectory && !found.isRegularFile) return null
    return StorageEntry(
        name = name,
        size = if (found.isDirectory) 0uL else found.size().coerceAtLeast(0L).toULong(),
        modified = found.lastModifiedTime().toMillis(),
        isDir = found.isDirectory,
    )
}

/** A file or folder in a folder the user picked. */
internal data class SafDocMeta(
    val docId: String,
    val name: String,
    val mime: String,
    val size: Long,
    val modified: Long,
) {
    val isDir: Boolean get() = mime == DocumentsContract.Document.MIME_TYPE_DIR

    /** The entry a listing has for it: 0 for a size or time that isn't known. */
    fun toEntry(): StorageEntry = StorageEntry(
        name = name,
        size = if (isDir) 0uL else size.coerceAtLeast(0L).toULong(),
        modified = modified,
        isDir = isDir,
    )
}

/** What a picked folder holds; `incomplete` as in [StorageListing]. */
internal class SafChildren(val docs: List<SafDocMeta>, val incomplete: Boolean)

/**
 * Reads a picked folder's children from `cursor`, whose columns are the ID,
 * name, type, size and modification time. `partial`: the app that provides the
 * folder says that these aren't all.
 */
internal fun readSafChildren(cursor: Cursor, partial: Boolean): SafChildren {
    val docs = ArrayList<SafDocMeta>()
    var incomplete = partial
    while (cursor.moveToNext()) {
        val id = cursor.getString(0)
        val name = cursor.getString(1)
        if (id == null || name == null) {
            incomplete = true
            continue
        }
        if (!isListedName(name)) continue
        docs.add(
            SafDocMeta(
                docId = id,
                name = name,
                mime = cursor.getString(2) ?: "application/octet-stream",
                size = if (cursor.isNull(3)) 0L else cursor.getLong(3),
                modified = if (cursor.isNull(4)) 0L else cursor.getLong(4),
            ),
        )
    }
    // When the app that provides the folder goes away, the rows end early.
    if (!cursor.isAfterLast) incomplete = true
    return SafChildren(docs, incomplete)
}

/** Whether PCs get to see a file of this name: uploads on their way in are left out. */
private fun isListedName(name: String): Boolean =
    PhoneStorage.isValidName(name) && !name.startsWith(".g7link")
