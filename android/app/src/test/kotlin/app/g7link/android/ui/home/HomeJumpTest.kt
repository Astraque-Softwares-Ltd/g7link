// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.runtime.Composable
import app.g7link.android.ui.guide.GuideHighlightTarget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A "Show me" on Home lands on what it names, wherever that is in the list, or stays where it is. */
class HomeJumpTest {
    /** Home with a PC, two phones and everything else it can hold. */
    private val everything = listOf(
        HomeKeys.HEADER, "whats_new_guide_banner", "keyboard_a", "keyboard_b", "update_card", "pc_agents",
        HomeKeys.PC_SEND, HomeKeys.PC_CONTROL, "pc_phone", HomeKeys.SETUP, "phone-1", "phone-2",
        HomeKeys.ACTIVITY, HomeKeys.SEND_QUEUE, "transfers_card", HomeKeys.LOCALSEND,
    )

    /** What each target lands on with [everything] shown. */
    private val landsOn = mapOf(
        GuideHighlightTarget.HOME_PAIR_PC to HomeKeys.HEADER,
        GuideHighlightTarget.HOME_PC_CARD to HomeKeys.PC_SEND,
        GuideHighlightTarget.HOME_PC_AUDIO to HomeKeys.PC_CONTROL,
        GuideHighlightTarget.HOME_CLIPBOARD_HISTORY to HomeKeys.ACTIVITY,
        GuideHighlightTarget.HOME_TIMELINE to HomeKeys.ACTIVITY,
        GuideHighlightTarget.HOME_SEND_QUEUE to HomeKeys.SEND_QUEUE,
        GuideHighlightTarget.HOME_SETUP_PERMISSIONS to HomeKeys.SETUP,
        GuideHighlightTarget.HOME_LOCALSEND to HomeKeys.LOCALSEND,
    )

    private fun landing(target: GuideHighlightTarget, shown: List<Any?>): Any? =
        homeJumpIndex(target, shown)?.let { shown[it] }

    @Test
    fun `with everything shown, every target lands on its own row`() {
        val home = GuideHighlightTarget.values().filter { it.name.startsWith("HOME_") }
        assertEquals("every target of Home is checked", home.toSet(), landsOn.keys)
        for ((target, key) in landsOn) assertEquals(target.name, key, landing(target, everything))
        assertEquals(6, homeJumpIndex(GuideHighlightTarget.HOME_PC_CARD, everything))
        assertEquals(15, homeJumpIndex(GuideHighlightTarget.HOME_LOCALSEND, everything))
    }

    @Test
    fun `hidden sections move the rows, not where a jump lands`() {
        val jumpable = landsOn.values.toSet()
        val fewer = everything.filter { it in jumpable }
        for ((target, key) in landsOn) assertEquals(target.name, key, landing(target, fewer))
        assertEquals(1, homeJumpIndex(GuideHighlightTarget.HOME_PC_CARD, fewer))
    }

    @Test
    fun `a target whose section is hidden goes nowhere`() {
        for ((target, key) in landsOn) assertNull(target.name, homeJumpIndex(target, everything - key))
        for (target in landsOn.keys) assertNull("before the list is there", homeJumpIndex(target, emptyList()))
    }

    @Test
    fun `without a PC, its card is the row that pairs one`() {
        val shown = listOf(HomeKeys.HEADER, "update_card", HomeKeys.NO_PC)
        assertEquals(2, homeJumpIndex(GuideHighlightTarget.HOME_PC_CARD, shown))
        assertNull(homeJumpIndex(GuideHighlightTarget.HOME_PC_AUDIO, shown))
    }

    @Test
    fun `a jump to Settings doesn't move Home`() {
        val settings = GuideHighlightTarget.values().filter { it.name.startsWith("SETTINGS_") }
        assertTrue(settings.isNotEmpty())
        for (target in settings) assertNull(target.name, homeJumpIndex(target, everything))
    }

    /** Counts the items it's given, as the list would hold them. */
    private class CountingScope : LazyListScope {
        var total = 0

        override fun item(key: Any?, contentType: Any?, content: @Composable LazyItemScope.() -> Unit) {
            total += 1
        }

        override fun items(
            count: Int,
            key: ((index: Int) -> Any)?,
            contentType: (index: Int) -> Any?,
            itemContent: @Composable LazyItemScope.(index: Int) -> Unit,
        ) {
            total += count
        }
    }

    @Test
    fun `the keys noted are the list's own, one for each item`() {
        val shown = ShownItems()
        val list = CountingScope()
        shown.note(list) {
            item(key = "first") {}
            items(count = 2, key = { "phone-$it" }) {}
            item {}
            items(count = 1) {}
            item(key = "last") {}
        }
        assertEquals(listOf("first", "phone-0", "phone-1", null, null, "last"), shown.keys)
        assertEquals(shown.keys.size, list.total)

        shown.note(CountingScope()) { item(key = "last") {} }
        assertEquals("put together again, it starts over", listOf<Any?>("last"), shown.keys)
    }
}
