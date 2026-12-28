// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import app.g7link.android.ui.agents.HeldPlace.Seen
import app.g7link.core.AgentItem
import app.g7link.core.AgentItemKind
import app.g7link.core.AgentTool
import app.g7link.core.AgentToolStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AgentEarlierTest {
    private val before = listOf("m1", "m2", "m3", "m4")

    // At the top: the Earlier row, then the first messages.
    private val top = listOf(Seen(EARLIER_KEY, 0, 30), Seen("m1", 30, 60), Seen("m2", 90, 40))

    @Test
    fun `earlier rows go in above what's read, which stays at its height`() {
        assertEquals(HeldPlace(5, 90), HeldPlace.of(before, listOf("e1", "e2", "e3") + before, top, earlier = true))
    }

    @Test
    fun `the last page leaves no Earlier row, and the place is the same`() {
        assertEquals(HeldPlace(4, 90), HeldPlace.of(before, listOf("e1", "e2", "e3") + before, top, earlier = false))
    }

    @Test
    fun `a row taller than the screen is held by itself`() {
        val tall = listOf(Seen(EARLIER_KEY, -10, 30), Seen("m1", 20, 4000))
        assertEquals(HeldPlace(3, 20), HeldPlace.of(before, listOf("e1", "e2") + before, tall, earlier = true))
    }

    @Test
    fun `further down the list keeps its place by itself`() {
        val down = listOf(Seen("m2", -5, 40), Seen("m3", 35, 40))
        assertNull(HeldPlace.of(before, listOf("e1", "e2") + before, down, earlier = true))
    }

    @Test
    fun `but not when more rows come than it looks through`() {
        val down = listOf(Seen("m2", -5, 40), Seen("m3", 35, 40))
        val many = List(200) { "e$it" }
        assertEquals(HeldPlace(202, -5), HeldPlace.of(before, many + before, down, earlier = true))
    }

    @Test
    fun `rows that fold with the earlier ones leave the rest where it was`() {
        assertEquals("m1 and m2 are in the fold now", HeldPlace(3, 90), HeldPlace.of(listOf("m0") + before, listOf("e1", "fold") + before.drop(1), listOf(Seen("m0", 0, 30), Seen("m1", 30, 60), Seen("m2", 90, 40)), earlier = true))
        assertEquals("all that was seen is: what came next is under it", HeldPlace(3, 130), HeldPlace.of(before, listOf("e1", "fold", "m3", "m4"), top, earlier = true))
    }

    @Test
    fun `nothing is held when no other row leads the list`() {
        assertNull("new rows at the end", HeldPlace.of(before, before + "m5", top, earlier = true))
        assertNull("the first rows of all", HeldPlace.of(emptyList(), before, emptyList(), earlier = true))
        assertNull("another thread's rows", HeldPlace.of(before, listOf("x1", "x2"), top, earlier = true))
        assertNull("none are left", HeldPlace.of(before, emptyList(), top, earlier = false))
    }

    @Test
    fun `the Earlier row stays, loading, until the rows that were read are shown`() {
        assertEquals(EarlierState(shown = true, loading = false), EarlierState.of(first = 50uL, shown = 50uL, more = true, loading = false))
        assertEquals(EarlierState(shown = true, loading = true), EarlierState.of(first = 50uL, shown = 50uL, more = true, loading = true))
        // The last page was read; its rows aren't made yet.
        assertEquals(EarlierState(shown = true, loading = true), EarlierState.of(first = 1uL, shown = 50uL, more = false, loading = false))
        assertEquals(EarlierState(shown = false, loading = false), EarlierState.of(first = 1uL, shown = 1uL, more = false, loading = false))
        assertEquals("nothing here yet", EarlierState(shown = false, loading = false), EarlierState.of(first = null, shown = null, more = true, loading = false))
    }

    private fun item(seq: UInt, id: String = "i$seq", tool: AgentToolStatus? = null) = AgentItem(
        seq = seq.toULong(),
        id = id,
        kind = if (tool == null) AgentItemKind.ASSISTANT else AgentItemKind.TOOL,
        whenMs = 0L,
        text = "text",
        truncated = false,
        tool = tool?.let { AgentTool(name = "Bash", title = "ls", detail = "ls", status = it, output = null) },
    )

    private fun before(vararg shown: AgentItem) =
        AgentsModel.stillBefore(listOf(item(30u), item(40u)), shown.toList()).map { it.seq.toInt() }

    @Test
    fun `connected again, the earlier pages that were loaded stay`() {
        assertEquals(listOf(10, 20), before(item(10u), item(20u), item(30u)))
    }

    @Test
    fun `they go when something may be missing or have changed`() {
        assertEquals("items came in between", emptyList<Int>(), before(item(10u), item(20u)))
        assertEquals("another item has its place", emptyList<Int>(), before(item(10u), item(30u, id = "other")))
        assertEquals("a step was running", emptyList<Int>(), before(item(10u, tool = AgentToolStatus.RUNNING), item(30u)))
        assertEquals(listOf(10), before(item(10u, tool = AgentToolStatus.OK), item(30u)))
    }
}
