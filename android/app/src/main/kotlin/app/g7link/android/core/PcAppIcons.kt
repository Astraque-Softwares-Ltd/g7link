// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.graphics.Bitmap
import android.graphics.BitmapFactory

/**
 * Icons of the apps focused on the PCs, for the typing box. A PC names each
 * by a key (16 hex characters of its PNG's hash), so a key always means the
 * same icon. The bytes are the PC's: bounded and checked before decoding.
 */
internal object PcAppIcons {
    /** In the app's cache folder: a folder per PC, a PNG per key. */
    const val DIR = "pc-icons"
    const val IN_MEMORY = 32
    const val FILES_PER_PC = 64
    const val MAX_BYTES = 16 * 1024
    const val MAX_PX = 256

    /** A key as the PC sends it: 16 lowercase hex characters, safe as a file name. */
    fun isKey(key: String): Boolean = key.length == 16 && key.all { it in '0'..'9' || it in 'a'..'f' }

    /** A PC id that's safe as a folder name. */
    fun isPcFolder(pcId: String): Boolean = pcId.length in 1..128 && pcId.all { it in 'a'..'z' || it in '0'..'9' }

    /** Whether a picture of [size] bytes, [width] by [height] pixels, is one to decode. */
    fun fits(size: Int, width: Int, height: Int): Boolean =
        size in 1..MAX_BYTES && width in 1..MAX_PX && height in 1..MAX_PX

    /** Decodes a PNG once its size and dimensions check out: a small file can claim a huge image. */
    fun decode(bytes: ByteArray): Bitmap? {
        if (bytes.size !in 1..MAX_BYTES) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outMimeType != "image/png" || !fits(bytes.size, bounds.outWidth, bounds.outHeight)) return null
        return runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size) }.getOrNull()
    }

    /** The icon kept in [file], marked as just used; one that won't decode goes. */
    fun read(file: java.io.File): Bitmap? {
        if (!file.isFile) return null
        val icon = runCatching { if (file.length() <= MAX_BYTES) decode(file.readBytes()) else null }.getOrNull()
        if (icon == null) {
            runCatching { file.delete() }
            return null
        }
        runCatching { file.setLastModified(System.currentTimeMillis()) }
        return icon
    }

    /** Keeps [bytes] in [file], then only the [FILES_PER_PC] icons of that PC used last. */
    fun save(file: java.io.File, bytes: ByteArray) {
        val dir = file.parentFile ?: return
        runCatching {
            dir.mkdirs()
            val temp = java.io.File.createTempFile("icon", ".tmp", dir)
            try {
                temp.writeBytes(bytes)
                temp.renameTo(file)
            } finally {
                temp.delete()
            }
            dir.listFiles()
                ?.filter { it.isFile && it.name.endsWith(".png") }
                ?.sortedByDescending { it.lastModified() }
                ?.drop(FILES_PER_PC)
                ?.forEach { it.delete() }
        }
    }
}
