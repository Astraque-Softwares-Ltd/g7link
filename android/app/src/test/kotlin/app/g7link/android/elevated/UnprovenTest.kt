// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UnprovenTest {
    @Test
    fun theOldestMakesRoomForOneMore() {
        val waiting = Unproven<String>(max = 2)
        assertNull(waiting.add("a"))
        assertNull(waiting.add("b"))
        assertEquals("a", waiting.add("c"))
        assertEquals("b", waiting.add("d"))
    }

    @Test
    fun oneThatProvedItselfIsNeverClosed() {
        val waiting = Unproven<String>(max = 2)
        waiting.add("the app")
        waiting.remove("the app")
        assertNull(waiting.add("a"))
        assertNull(waiting.add("b"))
        assertEquals("a", waiting.add("c"))
    }
}
