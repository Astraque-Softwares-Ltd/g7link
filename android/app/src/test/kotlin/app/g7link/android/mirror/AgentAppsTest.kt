// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import android.content.pm.ApplicationInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentAppsTest {
    private val own = "app.g7link.android"
    private val habits = AgentApps.App("com.example.habits", "Habits")
    private val notes = AgentApps.App("com.example.notes", "Notes")
    private val notesBeta = AgentApps.App("com.example.notes.beta", "Notes")
    private val apps = listOf(habits, notes, notesBeta)

    @Test
    fun onlyAppsBeingBuilt() {
        val debuggable = ApplicationInfo.FLAG_DEBUGGABLE or ApplicationInfo.FLAG_HAS_CODE
        assertTrue(AgentApps.mayUse("com.example.habits", debuggable, own))
        assertFalse(AgentApps.mayUse("com.bank.app", ApplicationInfo.FLAG_HAS_CODE, own))
        assertTrue("Expo Go runs them", AgentApps.mayUse("host.exp.exponent", 0, own))
        assertFalse("a debug build of G7 Link itself", AgentApps.mayUse(own, debuggable, own))
    }

    @Test
    fun foundByPackageNameOrPartOfEither() {
        assertEquals(habits, AgentApps.match("habits", apps))
        assertEquals(habits, AgentApps.match(" HABIT ", apps))
        assertEquals(notes, AgentApps.match("com.example.notes", apps))
        assertEquals(notesBeta, AgentApps.match("beta", apps))
    }

    @Test
    fun whatCouldBeSeveralAppsIsNone() {
        assertNull(AgentApps.match("Notes", apps))
        assertNull(AgentApps.match("example", apps))
        assertNull(AgentApps.match("Calculator", apps))
        assertNull(AgentApps.match("  ", apps))
    }
}
