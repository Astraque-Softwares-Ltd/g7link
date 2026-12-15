// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.AdbExpiry.Change
import app.g7link.android.elevated.AdbExpiry.Memory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When G7 Link turns Android's limit on allowed computers off, and when it leaves it alone. */
class AdbExpiryTest {
    private val week = AdbExpiry.ANDROID_DEFAULT_MS

    @Test
    fun itsTurnedOffOnceByItself() {
        val (change, memory) = AdbExpiry.next(week, Memory())
        assertEquals(Change.TurnOff, change)
        assertEquals("what to put back", week, memory.before)
        // Until it worked, the next start tries again.
        assertEquals(Change.TurnOff, AdbExpiry.next(week, memory).first)
        val done = memory.copy(off = true)
        assertEquals(Change.None to done, AdbExpiry.next(0, done))
    }

    @Test
    fun anOffLimitIsLeftAlone() {
        assertEquals(Change.None to Memory(keep = true, off = true), AdbExpiry.next(0, Memory()))
    }

    @Test
    fun turnedOnAgainInDeveloperOptionsItStaysOn() {
        val (change, memory) = AdbExpiry.next(week, Memory(off = true, before = week))
        assertEquals(Change.None, change)
        assertFalse("the switch follows", memory.keep)
        // The next start asks nothing of it either.
        assertEquals(Change.None to memory, AdbExpiry.next(week, memory))
    }

    @Test
    fun turningDeveloperOptionsOffIsNoChoice() {
        val (change, memory) = AdbExpiry.next(week, Memory(off = true, before = week), developerOptions = false)
        assertEquals(Change.None, change)
        assertTrue(memory.keep)
        assertEquals(Change.TurnOff, AdbExpiry.next(week, memory).first)
    }

    @Test
    fun theSwitchPutsItBack() {
        val asked = Memory(keep = false, off = true, before = 86_400_000)
        val (change, memory) = AdbExpiry.next(0, asked)
        assertEquals(Change.PutBack, change)
        assertEquals("the value there was", 86_400_000L, memory.before)
        assertEquals("until it worked", Change.PutBack, AdbExpiry.next(0, memory).first)
    }

    @Test
    fun turnedOffInDeveloperOptionsTheSwitchFollows() {
        val (change, memory) = AdbExpiry.next(0, Memory(keep = false))
        assertEquals(Change.None, change)
        assertTrue(memory.keep)
    }

    @Test
    fun theHelperChangesOnlyThisSetting() {
        assertEquals("settings put global adb_allowed_connection_time ", ADB_EXPIRY_COMMAND)
        assertTrue(isAdbExpiryCommand("settings put global adb_allowed_connection_time 0"))
        assertTrue(isAdbExpiryCommand("settings put global adb_allowed_connection_time 604800000"))
        for (other in listOf(
            "settings put global adb_allowed_connection_time",
            "settings put global adb_allowed_connection_time ",
            "settings put global adb_allowed_connection_time -1",
            "settings put global adb_allowed_connection_time 0 default",
            "settings put global adb_allowed_connection_time 0;id",
            "settings put global adb_allowed_connection_time 0\nid",
            "settings put global adb_enabled 0",
            "settings put global adb_allowed_connection_time 1234567890123456789",
        )) {
            assertFalse(other, isAdbExpiryCommand(other))
        }
    }
}
