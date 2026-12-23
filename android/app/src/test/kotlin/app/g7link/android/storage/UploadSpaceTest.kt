// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.storage

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UploadSpaceTest {
    @Test
    fun aNewFileNeedsRoomForAllOfIt() {
        assertFalse(surelyTooLarge(size = 100, replaced = 0, free = 101))
        assertFalse("it just fits", surelyTooLarge(size = 100, replaced = 0, free = 100))
        assertTrue(surelyTooLarge(size = 100, replaced = 0, free = 99))
        assertFalse("an empty file", surelyTooLarge(size = 0, replaced = 0, free = 0))
    }

    @Test
    fun aReplacedFileGivesItsRoom() {
        assertFalse(surelyTooLarge(size = 100, replaced = 60, free = 40))
        assertTrue(surelyTooLarge(size = 100, replaced = 60, free = 39))
        // No larger than what it replaces, it fits on a full phone too.
        assertFalse(surelyTooLarge(size = 100, replaced = 100, free = 0))
        assertFalse(surelyTooLarge(size = 100, replaced = 5_000, free = 0))
        assertTrue("a size that isn't known gives none", surelyTooLarge(size = 100, replaced = -1, free = 99))
    }

    @Test
    fun withoutKnowingTheFreeSpaceNothingIsRefused() {
        assertFalse(surelyTooLarge(size = Long.MAX_VALUE, replaced = 0, free = null))
    }
}
