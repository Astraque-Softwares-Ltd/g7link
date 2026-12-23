// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import app.g7link.core.StorageEntry
import app.g7link.core.StorageExpect
import app.g7link.core.StorageFailure
import app.g7link.core.StorageStamp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.attribute.BasicFileAttributes

class PlacingUploadTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val gib = 1024L * 1024 * 1024
    private val roomy = FreeSpace(sure = gib, most = gib)
    private val full = FreeSpace(sure = 0, most = 4096)
    private val nothing = StorageExpect(file = null)

    private lateinit var folder: File
    private lateinit var staged: File

    @Before
    fun anUploadIsStaged() {
        folder = temp.newFolder("Documents")
        staged = File(temp.newFolder("incoming"), "1.part").apply { writeText("from the PC") }
    }

    private fun asExpected(file: File): StorageExpect {
        val entry = lookAt(file)!!
        return StorageExpect(file = StorageStamp(size = entry.size, modified = entry.modified))
    }

    /** Which file has this name, as opposed to what's in it. */
    private fun identity(file: File): Any =
        Files.readAttributes(file.toPath(), BasicFileAttributes::class.java).fileKey()

    private fun names(): List<String> = folder.list()!!.sorted()

    private fun place(
        dest: File,
        expect: StorageExpect? = null,
        inGallery: Boolean = false,
        space: FreeSpace? = roomy,
        copy: (File, File) -> Unit = { from, to -> to.writeBytes(from.readBytes()) },
    ) = placeUpload(staged, dest, modified = 1_600_000_000_000, expect, inGallery, space, copy)

    @Test
    fun aNewFileGoesBesideUnlessItCantFit() {
        for (inGallery in listOf(false, true)) {
            assertEquals(Placing.BESIDE, howToPlace(100, null, inGallery, roomy))
            assertEquals("it just fits", Placing.BESIDE, howToPlace(4096, null, inGallery, full))
            assertEquals(Placing.NO_ROOM, howToPlace(4097, null, inGallery, full))
            assertEquals("not known", Placing.BESIDE, howToPlace(gib, null, inGallery, null))
        }
    }

    @Test
    fun aFileIsReplacedByAWholeOneWhenBothFit() {
        val spare = 64L * 1024 * 1024
        assertEquals(Placing.BESIDE, howToPlace(gib - spare, 10, inGallery = false, roomy))
        assertEquals("no room for both", Placing.OVER, howToPlace(gib - spare + 1, 10, inGallery = false, roomy))
        assertEquals("not known", Placing.OVER, howToPlace(100, 10, inGallery = false, null))
        // On a full phone what's no larger still goes over the old file.
        assertEquals(Placing.OVER, howToPlace(5_000, 5_000, inGallery = false, full))
        assertEquals(Placing.NO_ROOM, howToPlace(10_000, 5_000, inGallery = false, full))
    }

    @Test
    fun aPictureVideoOrSoundIsWrittenOver() {
        assertEquals(Placing.OVER, howToPlace(100, 10, inGallery = true, roomy))
        assertEquals(Placing.OVER, howToPlace(100, 10, inGallery = true, null))
        assertEquals(Placing.NO_ROOM, howToPlace(10_000, 5_000, inGallery = true, full))
    }

    @Test
    fun aNewFileComesWithItsDateAndNothingElse() {
        for (expect in listOf(null, nothing)) {
            val dest = File(folder, "new.txt")
            place(dest, expect)
            assertEquals("from the PC", dest.readText())
            assertEquals(1_600_000_000_000, dest.lastModified())
            assertEquals(listOf("new.txt"), names())
            assertTrue("only read", staged.isFile)
            dest.delete()
        }
    }

    @Test
    fun aDocumentIsReplacedAndAPictureKeepsItsIdentity() {
        for ((name, inGallery) in listOf("notes.txt" to false, "photo.jpg" to true)) {
            val dest = File(folder, name).apply { writeText("a longer text from before") }
            val before = identity(dest)
            place(dest, asExpected(dest), inGallery)
            assertEquals("from the PC", dest.readText())
            assertEquals(1_600_000_000_000, dest.lastModified())
            if (inGallery) assertEquals(before, identity(dest)) else assertNotEquals(before, identity(dest))
        }
        assertEquals(listOf("notes.txt", "photo.jpg"), names())
    }

    @Test
    fun untilItsWholeAnUploadHasAHiddenName() {
        val old = File(folder, "old.txt").apply { writeText("as synced") }
        for (dest in listOf(old, File(folder, "new.txt"))) {
            val failure = assertThrows(StorageFailure.Failed::class.java) {
                place(dest) { _, to ->
                    to.writeText("from")
                    // What a PC sees if the app is killed now.
                    assertEquals(listOf("old.txt"), readFolder(folder, isShown = { true }).entries.map { it.name })
                    assertEquals("as synced", old.readText())
                    throw IOException("no space left")
                }
            }
            assertTrue(failure.toString().contains("no space left"))
            assertEquals(listOf("old.txt"), names())
            assertEquals("as synced", old.readText())
        }
    }

    @Test
    fun whatChangedDuringTheCopyIsKept() {
        val dest = File(folder, "notes.txt").apply { writeText("as synced") }
        assertThrows(StorageFailure.Conflict::class.java) {
            place(dest, asExpected(dest)) { _, _ -> dest.writeText("edited on the phone") }
        }
        assertEquals("edited on the phone", dest.readText())

        // Deleted on the phone, it isn't brought back.
        assertThrows(StorageFailure.Conflict::class.java) {
            place(dest, asExpected(dest)) { _, _ -> dest.delete() }
        }
        assertEquals(emptyList<String>(), names())

        assertThrows(StorageFailure.Conflict::class.java) {
            place(dest, nothing) { _, _ -> dest.writeText("made on the phone") }
        }
        assertEquals("made on the phone", dest.readText())
        assertEquals(listOf("notes.txt"), names())
    }

    @Test
    fun whatIsNotAsExpectedIsLeftAlone() {
        val dest = File(folder, "photo.jpg").apply { writeText("as synced") }
        val synced = asExpected(dest)
        dest.writeText("edited on the phone")
        for (expect in listOf(synced, nothing)) {
            for (inGallery in listOf(false, true)) {
                assertThrows(StorageFailure.Conflict::class.java) { place(dest, expect, inGallery) }
            }
        }
        assertEquals("edited on the phone", dest.readText())
        assertThrows(StorageFailure.NoSpace::class.java) { place(File(folder, "new.txt"), space = FreeSpace(0, 0)) }
        assertThrows(StorageFailure.Invalid::class.java) { place(folder) }
        assertEquals(listOf("photo.jpg"), names())
    }

    @Test
    fun withoutExpectANameTakenMeanwhileIsReplaced() {
        for (inGallery in listOf(false, true)) {
            val dest = File(folder, "new.txt")
            var taken = false
            place(dest, inGallery = inGallery) { from, to ->
                if (!taken) dest.writeText("made on the phone")
                taken = true
                to.writeBytes(from.readBytes())
            }
            assertEquals("from the PC", dest.readText())
            assertEquals(listOf("new.txt"), names())
            dest.delete()
        }
    }

    @Test
    fun aRenameToAFreeNameNeverReplaces() {
        val file = File(folder, "a.txt").apply { writeText("a") }
        val dest = File(folder, "b.txt").apply { writeText("b") }
        assertFalse(renameToFree(file, dest))
        assertEquals("a", file.readText())
        assertEquals("b", dest.readText())
        assertTrue(renameToFree(file, File(folder, "c.txt")))
        assertEquals(listOf("b.txt", "c.txt"), names())
    }

    @Test
    fun whatAKillLeftIsClearedAfterADay() {
        val hour = 60 * 60 * 1000L
        val now = 1_700_000_000_000
        val old = besideName(now - 25 * hour)
        val recent = besideName(now - 24 * hour + hour / 4)
        val others = listOf("notes.txt", ".g7link-part-notes.txt", ".hidden")
        for (name in others + old + recent) File(folder, name).writeText("x")
        val leftOvers = LeftOverUploads()
        leftOvers.clear(folder, now)
        assertEquals((others + recent).sorted(), names())

        // By now it's old, but the same folder isn't read again so soon.
        leftOvers.clear(folder, now + hour / 2)
        assertEquals((others + recent).sorted(), names())
        leftOvers.clear(folder, now + 2 * hour)
        assertEquals(others.sorted(), names())
    }

    @Test
    fun theAnswerHasWhatAListingHas() {
        val found = StorageEntry(name = "notes.txt", size = 5uL, modified = 2_000, isDir = false)
        assertEquals(5uL to 2_000L, writtenAs(found).let { it.size to it.modified })
        assertEquals("before 1970", 0L, writtenAs(found.copy(modified = -7)).modified)
        assertEquals("not known", 0uL to 0L, writtenAs(null).let { it.size to it.modified })
    }
}
