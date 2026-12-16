// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.core.Link
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ElevatedThroughPcTest {
    private val wifi = Link.Online(relayed = false, usb = false, rttMs = 5u)
    private val cable = Link.Online(relayed = false, usb = true, rttMs = 1u)

    @Test
    fun `only a PC without a cable needs Wireless debugging kept on`() {
        assertTrue(Elevated.isOverWifi(wirelessDebugging = true, links = listOf(wifi)))
        assertFalse(Elevated.isOverWifi(wirelessDebugging = true, links = listOf(cable)))
        assertFalse(Elevated.isOverWifi(wirelessDebugging = true, links = listOf(wifi, cable)))
        assertFalse(Elevated.isOverWifi(wirelessDebugging = false, links = listOf(wifi)))
    }

    @Test
    fun `a PC that can't be kept yet is tried again until it can`() = runBlocking {
        var attempts = 0
        assertTrue(Elevated.keepTrying(longArrayOf(0L, 1L, 1L, 1L), goOn = { true }, attempt = { ++attempts == 3 }))
        assertEquals(3, attempts)
    }

    @Test
    fun `it isn't tried once the helper stopped, nor for ever`() = runBlocking {
        var attempts = 0
        assertFalse(Elevated.keepTrying(longArrayOf(0L, 1L, 1L), goOn = { attempts < 1 }, attempt = { attempts++; false }))
        assertEquals(1, attempts)
        assertFalse(Elevated.keepTrying(longArrayOf(0L, 1L), goOn = { true }, attempt = { attempts++; false }))
        assertEquals(3, attempts)
    }
}
