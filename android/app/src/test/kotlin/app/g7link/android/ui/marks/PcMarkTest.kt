// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.marks

import androidx.compose.ui.graphics.toArgb
import app.g7link.android.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class PcMarkTest {
    @Test
    fun aLinuxPcWithAListedDistroHasItsMark() {
        val kind = pcMarkKind("linux", "ubuntu")
        assertTrue(kind is PcMarkKind.Distro)
        assertEquals("ubuntu", (kind as PcMarkKind.Distro).mark.token)
    }

    @Test
    fun aLinuxPcWithoutOneHasTux() {
        assertEquals(PcMarkKind.Tux, pcMarkKind("linux", null))
        assertEquals(PcMarkKind.Tux, pcMarkKind("linux", "nosuch"))
        assertEquals(PcMarkKind.Tux, pcMarkKind("linux", "tux"))
    }

    @Test
    fun anyOtherPcOrNoneHasNoMarkOfItsOwn() {
        assertEquals(PcMarkKind.None, pcMarkKind("windows", null))
        assertEquals(PcMarkKind.None, pcMarkKind(null, null))
        assertEquals(PcMarkKind.None, pcMarkKind("", "ubuntu"))
    }

    @Test
    fun everyDistroMarkHasItsOwnTokenAndAShape() {
        val all = DistroMark.ALL + DistroMark.TUX
        assertEquals(all.size, all.map { it.token }.toSet().size)
        for (mark in all) {
            val slots = listOfNotNull(mark.symbol, mark.wordmark)
            assertTrue("${mark.token} has a slot", slots.isNotEmpty())
            for (slot in slots) {
                assertTrue("${mark.token} has an aspect above 0", slot.aspect > 0f)
                assertNotNull("${mark.token} has a file for one theme", pickMark(slot, dark = false))
                assertNotNull("${mark.token} has a file for one theme", pickMark(slot, dark = true))
            }
        }
        for (mark in DistroMark.ALL) assertSame(mark, DistroMark.of(mark.token))
        assertNull(DistroMark.of(null))
        assertNull(DistroMark.of("tux"))
    }

    @Test
    fun theStatusLineTakesTheSystemWithoutTheKernel() {
        assertEquals("Ubuntu 26.04.1 LTS", pcOsLabel("linux", "Ubuntu 26.04.1 LTS (7.0.0-44-gen"))
        assertEquals("Arch Linux", pcOsLabel("linux", "Arch Linux"))
        assertEquals("Debian GNU/Linux 13", pcOsLabel("linux", "  Debian GNU/Linux 13 (6.12.38) "))
        assertNull(pcOsLabel("linux", ""))
        assertNull(pcOsLabel("linux", "(6.8)"))
        assertNull(pcOsLabel("linux", "   "))
        assertNull(pcOsLabel("android", "16"))
    }

    @Test
    fun aThemesOwnFileIsDrawnAsItIs() {
        val kali = DistroMark.of("kali")!!.symbol!!
        assertEquals(MarkPick(R.drawable.mark_distro_kali, plate = null), pickMark(kali, dark = false))
        assertEquals(MarkPick(R.drawable.mark_distro_kali_dark, plate = null), pickMark(kali, dark = true))
    }

    @Test
    fun withoutAFileForTheThemeTheOtherIsDrawnOnItsPlate() {
        // Debian's red swirl has a light-theme file only: on a dark theme it sits on white.
        val debian = DistroMark.of("debian")!!.symbol!!
        assertEquals(MarkPick(R.drawable.mark_distro_debian, plate = null), pickMark(debian, dark = false))
        assertEquals(MarkPick(R.drawable.mark_distro_debian, plate = MarkPlate.LIGHT), pickMark(debian, dark = true))
        // A dark-theme file alone sits on the near-black plate on a light theme.
        val darkOnly = MarkSlot(1f, light = null, dark = R.drawable.mark_distro_kali_dark)
        assertEquals(MarkPick(R.drawable.mark_distro_kali_dark, plate = MarkPlate.DARK), pickMark(darkOnly, dark = false))
        assertNull(pickMark(MarkSlot(1f, light = null, dark = null), dark = false))
        assertEquals(0xFFFFFFFF.toInt(), MarkPlate.LIGHT.color.toArgb())
        assertEquals(0xFF1D1D1F.toInt(), MarkPlate.DARK.color.toArgb())
    }

    @Test
    fun aMarkFitsItsBoxKeepingItsAspect() {
        // A square symbol fills the height.
        assertFit(MarkFit(24f, 24f, 0f), fitMark(1f, height = 24f, maxWidth = 72f, plate = false))
        // A wide wordmark is held to the width.
        assertFit(MarkFit(72f, 18f, 0f), fitMark(4f, height = 24f, maxWidth = 72f, plate = false))
        // On a plate, the plate takes the box: padding is an eighth of the mark's height.
        val plated = fitMark(1f, height = 24f, maxWidth = 72f, plate = true)
        assertFit(MarkFit(19.2f, 19.2f, 2.4f), plated)
        assertEquals(24f, plated.plateHeight, 0.001f)
        val wide = fitMark(4f, height = 24f, maxWidth = 72f, plate = true)
        assertEquals(72f, wide.width + 2 * wide.padding, 0.001f)
        assertTrue(wide.plateHeight <= 24f)
    }

    private fun assertFit(expected: MarkFit, actual: MarkFit) {
        assertEquals(expected.width, actual.width, 0.001f)
        assertEquals(expected.height, actual.height, 0.001f)
        assertEquals(expected.padding, actual.padding, 0.001f)
    }
}
