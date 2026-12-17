// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MirrorServicePowerTest {
    @Test
    fun `the phone sound alone keeps the phone on the network`() {
        assertTrue(MirrorService.streaming(screen = false, elevatedScreen = false, sound = true))
    }

    @Test
    fun `a screen stream keeps the phone on the network with or without sound`() {
        assertTrue(MirrorService.streaming(screen = true, elevatedScreen = false, sound = false))
        assertTrue(MirrorService.streaming(screen = false, elevatedScreen = true, sound = false))
        assertTrue(MirrorService.streaming(screen = true, elevatedScreen = false, sound = true))
    }

    @Test
    fun `nothing streaming lets the phone rest`() {
        assertFalse(MirrorService.streaming(screen = false, elevatedScreen = false, sound = false))
    }

    @Test
    fun `a PC changes which sound it gets without asking again`() {
        val apps = MirrorRequest("pc", 320, 1, 500_000, audio = true, soundOnly = true, appsOnly = true)
        val all = apps.copy(appsOnly = false)
        assertTrue(MirrorService.replacesSound(all, apps))
        assertTrue(MirrorService.replacesSound(apps, all))
    }

    @Test
    fun `another PC, or the screen, is a new request`() {
        val apps = MirrorRequest("pc", 320, 1, 500_000, audio = true, soundOnly = true, appsOnly = true)
        val screen = MirrorRequest("pc", 1920, 60, 8_000_000, audio = true)
        assertFalse(MirrorService.replacesSound(apps.copy(pcId = "other"), apps))
        assertFalse(MirrorService.replacesSound(screen, apps))
        assertFalse(MirrorService.replacesSound(apps, screen))
        assertFalse(MirrorService.replacesSound(apps, null))
    }
}
