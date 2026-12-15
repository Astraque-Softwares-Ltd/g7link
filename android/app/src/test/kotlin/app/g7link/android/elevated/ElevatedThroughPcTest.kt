// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.core.Link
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
}
