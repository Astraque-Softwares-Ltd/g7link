// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.toggles

import org.junit.Assert.assertEquals
import org.junit.Test

class HotspotCheckTest {
    private var on: Boolean? = false
    private var asks = 0
    private val looks = mutableListOf<() -> Unit>()
    private val check = HotspotCheck(isOn = { on }, ask = { asks++ }, lookLater = { looks += it })

    private fun time() = looks.toList().also { looks.clear() }.forEach { it() }

    @Test
    fun `a hotspot that stays off is asked of the user`() {
        check.requested(on = true, taken = true)
        assertEquals("not before it had time to come on", 0, asks)
        time()
        assertEquals(1, asks)
    }

    @Test
    fun `one that came on isn't`() {
        check.requested(on = true, taken = true)
        on = true
        time()
        assertEquals(0, asks)
    }

    @Test
    fun `without Elevated the user is asked at once`() {
        check.requested(on = true, taken = false)
        assertEquals(1, asks)
        time()
        assertEquals("and once", 1, asks)
    }

    @Test
    fun `turned off again, or on a phone that doesn't say, nobody is asked`() {
        check.requested(on = true, taken = true)
        check.requested(on = false, taken = true)
        time()
        assertEquals(0, asks)

        on = null
        check.requested(on = true, taken = true)
        time()
        assertEquals(0, asks)
    }

    @Test
    fun `asked twice in a row, the user hears of it once`() {
        check.requested(on = true, taken = true)
        check.requested(on = true, taken = true)
        time()
        assertEquals(1, asks)
    }
}
