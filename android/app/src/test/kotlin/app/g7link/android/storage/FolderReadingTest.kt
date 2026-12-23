// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import android.database.Cursor
import app.g7link.core.StorageFailure
import app.g7link.core.StorageListing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.lang.reflect.Proxy
import java.nio.file.AccessDeniedException
import java.nio.file.DirectoryIteratorException
import java.nio.file.DirectoryStream
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.NotDirectoryException
import java.nio.file.Path
import java.nio.file.attribute.BasicFileAttributes

class FolderReadingTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val dir: File get() = temp.root

    private fun file(name: String, text: String = "text"): File = File(dir, name).apply { writeText(text) }

    private fun attributes(path: Path): BasicFileAttributes =
        Files.readAttributes(path, BasicFileAttributes::class.java)

    private fun names(listing: StorageListing): List<String> = listing.entries.map { it.name }.sorted()

    @Test
    fun listsFilesAndFoldersWithTheirDetails() {
        file("a.txt", "hello").setLastModified(1_750_000_000_000)
        File(dir, "Photos").mkdir()

        val listing = readFolder(dir, isShown = { true })
        assertFalse(listing.incomplete)
        assertEquals(listOf("Photos", "a.txt"), names(listing))
        val (folder, text) = listing.entries.sortedBy { it.name }
        assertTrue(folder.isDir)
        assertEquals(0uL, folder.size)
        assertFalse(text.isDir)
        assertEquals(5uL, text.size)
        assertEquals(1_750_000_000_000, text.modified)
    }

    @Test
    fun whatIsKeptFromPcsDoesntMakeItIncomplete() {
        file("a.txt")
        file(".g7link-part-b.txt")
        file("private.txt")

        val listing = readFolder(dir, isShown = { it.name != "private.txt" })
        assertEquals(listOf("a.txt"), names(listing))
        assertFalse(listing.incomplete)
    }

    @Test
    fun anUnreadableEntryMakesItIncompleteAndTheRestIsListed() {
        file("a.txt")
        file("locked.txt")
        file("z.txt")

        for (error in listOf(AccessDeniedException("locked.txt"), IOException("i/o error"))) {
            val listing = readFolder(
                dir,
                isShown = { true },
                look = { if (it.endsWith("locked.txt")) throw error else attributes(it) },
            )
            assertEquals(listOf("a.txt", "z.txt"), names(listing))
            assertTrue(listing.incomplete)
        }
    }

    @Test
    fun anEntryDeletedMeanwhileIsJustGone() {
        file("a.txt")
        file("deleted.txt")

        val listing = readFolder(
            dir,
            isShown = { true },
            look = {
                if (it.endsWith("deleted.txt")) Files.delete(it)
                attributes(it)
            },
        )
        assertEquals(listOf("a.txt"), names(listing))
        assertFalse(listing.incomplete)
    }

    @Test
    fun aLinkToNothingIsStillThere() {
        file("a.txt")
        Files.createSymbolicLink(File(dir, "link.txt").toPath(), File(dir, "nothing.txt").toPath())

        val listing = readFolder(dir, isShown = { true })
        assertEquals(listOf("a.txt"), names(listing))
        assertTrue(listing.incomplete)
    }

    @Test
    fun readingThatBreaksOffKeepsWhatWasReadAndSaysSo() {
        val first = file("a.txt").toPath()
        file("b.txt")

        val listing = readFolder(dir, isShown = { true }, open = { breaksOffAfter(first) })
        assertEquals(listOf("a.txt"), names(listing))
        assertTrue(listing.incomplete)
    }

    @Test
    fun aFolderThatCantBeReadIsAnError() {
        fun listWhenOpeningFailsWith(error: IOException) {
            readFolder(dir, isShown = { true }, open = { throw error })
        }
        assertThrows(StorageFailure.Denied::class.java) { listWhenOpeningFailsWith(AccessDeniedException("x")) }
        assertThrows(StorageFailure.Failed::class.java) { listWhenOpeningFailsWith(IOException("i/o error")) }
        assertThrows(StorageFailure.NotFound::class.java) { listWhenOpeningFailsWith(NoSuchFileException("x")) }
        assertThrows(StorageFailure.NotFound::class.java) { listWhenOpeningFailsWith(NotDirectoryException("x")) }
    }

    @Test
    fun aFolderThatIsGoneIsNotFound() {
        assertThrows(StorageFailure.NotFound::class.java) {
            readFolder(File(dir, "missing"), isShown = { true })
        }
        // Deleted while it's read, it isn't a folder that was emptied.
        val folder = temp.newFolder("Trip")
        File(folder, "a.txt").writeText("text")
        assertThrows(StorageFailure.NotFound::class.java) {
            readFolder(
                folder,
                isShown = { true },
                look = {
                    folder.deleteRecursively()
                    attributes(it)
                },
            )
        }
    }

    @Test
    fun aPickedFolderIsWholeWhenEveryRowWasRead() {
        val rows = listOf(
            listOf("1", "a.txt", "text/plain", 5L, 1_000L),
            listOf("2", "Photos", "vnd.android.document/directory", null, null),
            listOf("3", ".g7link-part-b.txt", null, 1L, 1L),
        )
        val children = readSafChildren(cursor(rows), partial = false)
        assertFalse(children.incomplete)
        assertEquals(
            listOf(
                SafDocMeta("1", "a.txt", "text/plain", 5L, 1_000L),
                SafDocMeta("2", "Photos", "vnd.android.document/directory", 0L, 0L),
            ),
            children.docs,
        )
        assertTrue(children.docs[1].isDir)
        assertFalse(readSafChildren(cursor(emptyList()), partial = false).incomplete)
    }

    @Test
    fun aPickedFolderIsIncompleteWhenSomethingIsMissing() {
        val a = listOf("1", "a.txt", "text/plain", 5L, 1_000L)
        val b = listOf("2", "b.txt", "text/plain", 5L, 1_000L)
        val cases = mapOf(
            "a row without a name" to readSafChildren(cursor(listOf(a, listOf("2", null, null, null, null))), false),
            "a row without an ID" to readSafChildren(cursor(listOf(a, listOf(null, "b.txt", null, null, null))), false),
            "rows that end early" to readSafChildren(cursor(listOf(a, b), readable = 1), false),
            "still loading" to readSafChildren(cursor(listOf(a)), partial = true),
        )
        for ((case, children) in cases) {
            assertTrue(case, children.incomplete)
            assertEquals(case, listOf("a.txt"), children.docs.map { it.name })
        }
    }

    /** Gives `first`, then fails as a disk does. */
    private fun breaksOffAfter(first: Path): DirectoryStream<Path> = object : DirectoryStream<Path> {
        private val paths = mutableListOf(first).iterator()

        override fun iterator(): MutableIterator<Path> = object : MutableIterator<Path> {
            override fun hasNext(): Boolean {
                if (!paths.hasNext()) throw DirectoryIteratorException(IOException("i/o error"))
                return true
            }

            override fun next(): Path = paths.next()

            override fun remove() {
                throw UnsupportedOperationException()
            }
        }

        override fun close() = Unit
    }

    /** A cursor over `rows` that can move to the first `readable` of them only, as Android's do then. */
    private fun cursor(rows: List<List<Any?>>, readable: Int = rows.size): Cursor {
        var at = -1
        return Proxy.newProxyInstance(Cursor::class.java.classLoader, arrayOf(Cursor::class.java)) { _, method, args ->
            when (method.name) {
                "moveToNext" -> {
                    at = if (at + 1 in readable until rows.size) -1 else at + 1
                    at in rows.indices
                }
                "isAfterLast" -> rows.isEmpty() || at == rows.size
                "isNull" -> rows[at][args[0] as Int] == null
                "getString" -> rows[at][args[0] as Int] as String?
                "getLong" -> rows[at][args[0] as Int] as Long
                else -> throw UnsupportedOperationException(method.name)
            }
        } as Cursor
    }
}
