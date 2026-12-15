// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CopiedImageTest {
    private val own = "app.g7link.android"

    private fun readable(scheme: String?, authority: String?) = InputServer.isReadableImageUri(scheme, authority, own)

    @Test
    fun readsAnotherAppsPicture() {
        assertTrue(readable("content", "media"))
        assertTrue(readable("content", "com.google.android.apps.photos.contentprovider"))
        // Another app whose name only starts like this one's.
        assertTrue(readable("content", "app.g7link.androidx.files"))
    }

    @Test
    fun leavesOutFilesOtherUsersAndWhatG7LinkPutThere() {
        assertFalse(readable("file", ""))
        assertFalse(readable("file", "media"))
        assertFalse(readable(null, "media"))
        assertFalse(readable("content", null))
        assertFalse(readable("content", ""))
        assertFalse("a work profile's", readable("content", "10@media"))
        assertFalse("a picture from a PC", readable("content", "$own.files"))
        assertFalse(readable("content", own))
    }
}
