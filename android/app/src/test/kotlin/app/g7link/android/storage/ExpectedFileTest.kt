// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import app.g7link.core.StorageEntry
import app.g7link.core.StorageExpect
import app.g7link.core.StorageFailure
import app.g7link.core.StorageStamp
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.nio.file.Files

class ExpectedFileTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val nothing = StorageExpect(file = null)

    private fun fileOf(size: Int, modified: Long) =
        StorageExpect(file = StorageStamp(size = size.toULong(), modified = modified))

    /** What a PC expects after it listed the folder `file` is in. */
    private fun asListed(file: File): StorageExpect {
        val entry = readFolder(file.parentFile!!, isShown = { true }).entries.single { it.name == file.name }
        return StorageExpect(file = StorageStamp(size = entry.size, modified = entry.modified))
    }

    @Test
    fun onlyTheFileAsItWasListedIsExpected() {
        fun entry(size: Int, modified: Long, isDir: Boolean = false) =
            StorageEntry(name = "notes.txt", size = size.toULong(), modified = modified, isDir = isDir)

        val expect = fileOf(5, 1_000)
        assertTrue(isExpected(entry(5, 1_000), expect))
        assertFalse("another size", isExpected(entry(6, 1_000), expect))
        assertFalse("another time", isExpected(entry(5, 1_001), expect))
        assertFalse("no known time", isExpected(entry(5, 0), expect))
        assertFalse("a folder", isExpected(entry(5, 1_000, isDir = true), expect))
        assertFalse("nothing", isExpected(null, expect))
        assertTrue(isExpected(null, nothing))
        assertFalse(isExpected(entry(0, 0), nothing))
        // PCs get a time before 1970 as 0.
        assertTrue(isExpected(entry(5, -7), fileOf(5, 0)))
    }

    @Test
    fun aPickedFileWithoutATimeMatchesOnlyWhileItHasNone() {
        val listed = SafDocMeta("1", "notes.txt", "text/plain", size = 5L, modified = 0L).toEntry()
        val expect = StorageExpect(file = StorageStamp(size = listed.size, modified = listed.modified))
        assertTrue(isExpected(listed, expect))
        val dated = SafDocMeta("1", "notes.txt", "text/plain", size = 5L, modified = 1_000L).toEntry()
        assertFalse(isExpected(dated, expect))
        assertFalse(isExpected(listed, fileOf(5, 1_000)))
    }

    @Test
    fun anUntouchedFileLooksAsItWasListed() {
        val file = temp.newFile("notes.txt").apply { writeText("hello") }
        for (modified in listOf(1_750_000_000_000, 1_750_000_000_123)) {
            file.setLastModified(modified)
            assertTrue(isExpected(lookAt(file), asListed(file)))
        }
        assertTrue(lookAt(temp.newFolder("Photos"))!!.isDir)
        assertNull(lookAt(File(temp.root, "missing.txt")))
        assertNull(lookAt(File(temp.root, "Missing/missing.txt")))

        val link = File(temp.root, "link.txt")
        Files.createSymbolicLink(link.toPath(), File(temp.root, "missing.txt").toPath())
        assertThrows(StorageFailure.Failed::class.java) { lookAt(link) }
    }
}
