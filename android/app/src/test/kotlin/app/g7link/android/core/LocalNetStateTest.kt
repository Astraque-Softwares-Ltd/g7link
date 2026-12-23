// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.core.LocalNetKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the core is told of this phone's network, from the networks Android lists. */
class LocalNetStateTest {
    private val wifi = SystemNetwork(LocalNetKind.WIFI, listOf("192.168.1.23/24"))
    private val wired = SystemNetwork(LocalNetKind.WIRED, listOf("10.0.0.5/16"))
    private val mobile = SystemNetwork(LocalNetKind.MOBILE, listOf("100.70.1.2/30"))
    private val bluetooth = SystemNetwork(LocalNetKind.OTHER, listOf("192.168.44.2/24"))

    private fun net(vararg networks: SystemNetwork, hotspot: Boolean = false) =
        localNetOf(networks.toList(), hotspot, tailnet = false, allowed = true)

    @Test
    fun `the kind is the one PCs can be on, before mobile data`() {
        assertEquals(LocalNetKind.NONE, net().kind)
        assertEquals(LocalNetKind.MOBILE, net(mobile).kind)
        assertEquals(LocalNetKind.WIFI, net(mobile, wifi).kind)
        assertEquals(LocalNetKind.WIRED, net(mobile, wired).kind)
        assertEquals(LocalNetKind.WIFI, net(wired, wifi).kind)
        assertEquals("not only mobile data", LocalNetKind.OTHER, net(mobile, bluetooth).kind)
    }

    @Test
    fun `only the subnets of Wi-Fi and wired networks go along`() {
        assertEquals(listOf("192.168.1.23/24"), net(mobile, wifi, bluetooth).subnets)
        assertEquals(emptyList<String>(), net(mobile).subnets)
        assertEquals(emptyList<String>(), net(bluetooth).subnets)
    }

    @Test
    fun `the same networks in another order aren't a change`() {
        assertEquals(net(wifi, wired), net(wired, wifi, wifi))
    }

    @Test
    fun `with the hotspot on, no claim is made about where a PC can be`() {
        for (state in listOf(net(mobile, hotspot = true), net(wifi, hotspot = true), net(hotspot = true))) {
            assertEquals(LocalNetKind.OTHER, state.kind)
            assertEquals(emptyList<String>(), state.subnets)
        }
    }

    @Test
    fun `Tailscale and the permission are passed on as they are`() {
        val state = localNetOf(listOf(mobile), hotspot = false, tailnet = true, allowed = false)
        assertTrue(state.tailnet)
        assertFalse(state.allowed)
    }
}
