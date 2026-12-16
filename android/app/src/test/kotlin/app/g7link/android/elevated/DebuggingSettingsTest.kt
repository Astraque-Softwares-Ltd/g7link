// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.DebuggingSettings.Setting
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DebuggingSettingsTest {
    @Test
    fun `before Android 17 a setting is what it reads`() {
        assertTrue(DebuggingSettings.known(read = true, hidden = false, said = false)!!)
        assertFalse(DebuggingSettings.known(read = false, hidden = false, said = true)!!)
    }

    @Test
    fun `a hidden setting that reads off is what was last said, or not known`() {
        assertTrue(DebuggingSettings.known(read = false, hidden = true, said = true)!!)
        assertFalse(DebuggingSettings.known(read = false, hidden = true, said = false)!!)
        assertNull(DebuggingSettings.known(read = false, hidden = true, said = null))
        assertTrue(DebuggingSettings.known(read = true, hidden = true, said = false)!!)
    }

    @Test
    fun `the helper's report says each setting it could read`() {
        val line = DebuggingSettings.report(listOf("1\n", "null\n", null))
        assertEquals("DBG\t1\t0\t?", line)
        assertEquals(mapOf(Setting.Developer to true, Setting.Usb to false), DebuggingSettings.parse(line))
    }

    @Test
    fun `anything else isn't a report`() {
        for (line in listOf("", "DBG", "DBG\t1\t1", "DBG\t1\t1\t1\t1", "CLIP\tYQ==\t\t0", "CLIPIMG")) {
            assertNull(line, DebuggingSettings.parse(line))
        }
    }
}
