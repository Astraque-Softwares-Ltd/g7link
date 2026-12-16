// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.banking

import app.g7link.android.elevated.DebuggingSettings.Setting
import org.junit.Assert.assertEquals
import org.junit.Test

class BankingPauseSettingsTest {
    @Test
    fun `only settings known to be on are turned off`() {
        assertEquals(
            listOf(Setting.Wireless, Setting.Developer),
            BankingPause.toTurnOff(mapOf(Setting.Developer to true, Setting.Usb to false, Setting.Wireless to true)),
        )
        assertEquals(
            listOf(Setting.Usb),
            BankingPause.toTurnOff(mapOf(Setting.Developer to null, Setting.Usb to true, Setting.Wireless to null)),
        )
    }
}
