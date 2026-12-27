// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BleAfterLossTest {
    /** When each look begins and ends, from the loss, if none finds the PC. */
    private val spans = LOSS_LOOKS.runningFold(0L to 0L) { (_, end), look ->
        val from = end + look.afterMs
        from to from + look.forMs
    }.drop(1)

    @Test
    fun `the looks fall into the windows a pc opens`() {
        assertEquals("the window a PC opens when it loses a phone", 0L to 45_000L, spans.first())
        // With no internet its windows last this long, and may begin a little after the loss.
        assertTrue(spans.last().second <= 195_000L)
        assertTrue(spans.drop(1).all { (from, _) -> from >= 45_000L })
    }

    @Test
    fun `a loss costs under two minutes of searching`() {
        assertTrue(LOSS_LOOKS.sumOf { it.forMs } < 120_000L)
    }
}
