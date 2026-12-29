// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import app.g7link.core.AgentItem
import app.g7link.core.AgentItemKind
import app.g7link.core.AgentKept
import app.g7link.core.AgentLeftOut
import app.g7link.core.AgentMode
import app.g7link.core.AgentPage
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind
import app.g7link.core.AgentThread
import app.g7link.core.AgentThreadState
import app.g7link.core.Event
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A chat like the owner's: every answer has steps, most of them dozens. A page
 * used to be 50 steps, so opening one showed a single answer and "Earlier"
 * brought in steps nobody saw.
 */
class AgentTranscriptTest {
    /** The shared core's rule for joining, in short: steps read stay when they and what's told make up the run. */
    private object Rules : TranscriptRules {
        var asked = 0

        override fun meet(items: List<AgentItem>, leftOut: List<AgentLeftOut>, page: List<AgentLeftOut>, from: ULong): AgentKept {
            asked++
            val drop = page.flatMap { run ->
                val held = items.filter { it.seq in run && leftOut.none { l -> it.seq in l } }
                val told = leftOut.filter { it.to >= run.from && it.from <= run.to }.sumOf { it.steps }
                if (held.size.toUInt() + told == run.steps) emptyList() else items.filter { it.seq in run }.map { it.seq }
            }
            return AgentKept(drop, leftOut.filter { it.to < from } + page)
        }

        override fun shorten(items: List<AgentItem>, leftOut: List<AgentLeftOut>, state: AgentThreadState, open: List<String>): AgentKept =
            AgentKept(emptyList(), leftOut)
    }

    /** Exchange [n]: your message, 97 steps, the answer. */
    private fun question(n: Int) = item(n * 100 + 1, AgentItemKind.USER)
    private fun answer(n: Int) = item(n * 100 + 99)
    private fun steps(n: Int, range: IntRange = 2..98) = range.map { item(n * 100 + it, AgentItemKind.TOOL) }
    private fun run(n: Int, from: Int = 2, to: Int = 98) =
        AgentLeftOut(from = (n * 100 + from).toULong(), to = (n * 100 + to).toULong(), turn = n.toUInt(), steps = (to - from + 1).toUInt(), startMs = 0L, endMs = 0L, files = emptyList(), more = 0u, adds = 0u, dels = 0u)

    private fun item(seq: Int, kind: AgentItemKind = AgentItemKind.ASSISTANT, text: String = "text $seq") =
        AgentItem(seq = seq.toULong(), id = "i$seq", kind = kind, whenMs = seq.toLong(), text = text, truncated = false, tool = null, turn = (seq / 100).toUInt())

    private fun exchanges(range: IntRange, more: Boolean = true) =
        Transcript.of(range.flatMap { listOf(question(it), answer(it)) }, range.map { run(it) }, moreBefore = more)

    private fun Transcript.seqs() = items.map { it.seq.toInt() }

    private fun Transcript.questions() = items.count { it.kind == AgentItemKind.USER }

    @Test
    fun `every page brings whole exchanges in`() {
        var chat = Transcript().newest(exchanges(21..30), Rules)
        assertEquals("ten at first", 10, chat.questions())
        assertEquals(2101uL, chat.oldest)
        chat = chat.older(2101uL, exchanges(11..20))
        assertEquals(20, chat.questions())
        assertTrue(chat.moreBefore)
        chat = chat.older(chat.oldest!!, exchanges(1..10, more = false))
        assertEquals((1..30).flatMap { listOf(it * 100 + 1, it * 100 + 99) }, chat.seqs())
        assertEquals((1..30).map { run(it) }, chat.leftOut)
        assertFalse(chat.moreBefore)
    }

    @Test
    fun `a page asked for twice, or for what was let go, goes nowhere`() {
        val chat = Transcript().newest(exchanges(21..30), Rules).older(2101uL, exchanges(11..20))
        assertSame(chat, chat.older(2101uL, exchanges(11..20)))
        val later = Transcript().newest(exchanges(41..50), Rules)
        assertSame("it doesn't reach this one", later, later.older(2101uL, exchanges(11..20)))
    }

    @Test
    fun `the newest page read again leaves the earlier ones and the steps read`() {
        var chat = Transcript().newest(exchanges(21..30), Rules).older(2101uL, exchanges(11..20, more = false))
        chat = chat.withSteps(from = 2902uL, before = 2999uL, read = steps(29), more = false)
        assertEquals("all of them are here", 19, chat.leftOut.size)
        val again = chat.newest(exchanges(22..31), Rules)
        assertEquals((11..31).toList(), again.items.filter { it.kind == AgentItemKind.USER }.map { it.turn.toInt() })
        assertTrue("the steps of 29 stay", again.seqs().containsAll((2902..2998).toList()))
        assertFalse(again.moreBefore)
        // Too long ago: what came between isn't here.
        val far = chat.newest(exchanges(51..60), Rules)
        assertEquals((51..60).toList(), far.items.filter { it.kind == AgentItemKind.USER }.map { it.turn.toInt() })
        assertEquals((51..60).map { run(it) }, far.leftOut)
        assertTrue(far.moreBefore)
    }

    @Test
    fun `a chat without steps needs no rules`() {
        val asked = Rules.asked
        val page = Transcript.of(listOf(question(1), answer(1)), emptyList(), moreBefore = true)
        assertEquals(listOf(101, 199), Transcript().newest(page, Rules).newest(page, Rules).seqs())
        assertEquals(asked, Rules.asked)
    }

    @Test
    fun `the steps behind an answer come in from its newest back`() {
        var chat = Transcript().newest(exchanges(1..3, more = false), Rules)
        assertEquals("before the one after them", 299uL, chat.unreadBefore(202uL))
        chat = chat.withSteps(202uL, 299uL, steps(2, 60..98), more = true)
        assertEquals("the rest is still told", listOf(run(1), run(2), run(3)), chat.leftOut)
        assertEquals(260uL, chat.unreadBefore(202uL))
        // The read before it says there's more, but that's another answer's.
        val whole = chat.withSteps(202uL, 260uL, listOf(answer(1), question(2)) + steps(2, 2..59), more = true)
        assertEquals(listOf(run(1), run(3)), whole.leftOut)
        assertEquals((201..299).toList(), whole.seqs().filter { it / 100 == 2 })
        assertNull(whole.unreadBefore(202uL))
        assertSame("read twice", chat, chat.withSteps(202uL, 299uL, steps(2, 60..98), more = true))
    }

    @Test
    fun `an update to a step that wasn't read is left alone`() {
        val chat = Transcript().newest(exchanges(1..2, more = false), Rules)
        assertTrue(chat.isLeftOut(150uL))
        assertSame(chat, chat.with(steps(1, 50..50).single()))
        assertEquals("changed", chat.with(item(199, text = "changed")).items[1].text)
        assertEquals(listOf(101, 199, 201, 299, 301), chat.with(question(3)).seqs())
    }

    @Test
    fun `a rewind takes its turns, with what was left out of them`() {
        val chat = Transcript().newest(exchanges(1..4, more = false), Rules).without(301uL..499uL)
        assertEquals(listOf(101, 199, 201, 299), chat.seqs())
        assertEquals(listOf(run(1), run(2)), chat.leftOut)
    }

    @Test
    fun `leaving steps out again keeps what came meanwhile`() {
        val was = Transcript(items = listOf(question(1)) + steps(1) + answer(1))
        val kept = AgentKept(steps(1).map { it.seq }, listOf(run(1)))
        val short = was.with(question(2)).shortened(was, kept)
        assertEquals(listOf(101, 199, 201), short.seqs())
        assertEquals(listOf(run(1)), short.leftOut)
        val reading = was.copy(reading = setOf(102uL))
        assertSame("not while steps are being read", reading, reading.shortened(was, kept))
        // Others of its steps came meanwhile: these can't go, or there'd be a gap behind them.
        val partly = was.copy(items = listOf(question(1)) + steps(1, 50..98) + answer(1))
        assertSame("steps came", was, was.shortened(partly, AgentKept(steps(1, 50..98).map { it.seq }, listOf(run(1)))))
        val other = was.copy(leftOut = listOf(run(0)))
        assertSame("nor when others were left out since", other, other.shortened(was, kept))
    }

    @Test
    fun `only so many are held, and the oldest can be read again`() {
        val many = Transcript(items = (1..Transcript.MOST_ITEMS).map { item(it) }, leftOut = listOf(AgentLeftOut(0uL, 0uL, 0u, 1u, 0L, 0L, emptyList(), 0u, 0u, 0u)))
        val next = many.with(item(Transcript.MOST_ITEMS + 1))
        assertEquals(Transcript.MOST_ITEMS, next.items.size)
        assertEquals(2uL, next.oldest)
        assertTrue(next.moreBefore)
    }

    // ---- In the open thread ----

    private val thread = AgentThread(
        id = "t1", agent = "claude", folder = "shop", title = "Fix the test", state = AgentThreadState.WORKING, mode = AgentMode.ASK,
        fromPhone = true, updatedMs = 1_000L, asks = 0u, summary = null, error = null,
    )

    private fun page(range: IntRange, more: Boolean = true) = exchanges(range, more).let {
        AgentPage(thread = thread, items = it.items, moreBefore = it.moreBefore, asks = emptyList(), leftOut = it.leftOut)
    }

    @Test
    fun `the open thread's rows are made from what's held and what's left out`() {
        var state = AgentsModel.withPage(AgentsModel.opened(AgentsState(), "t1"), page(11..20), Rules)
        state = AgentsModel.withOlder(state, page(1..10, more = false), before = 1101uL)
        state = AgentsModel.withTranscript(state, "t1", session = false) { it.copy(reading = setOf(102uL)) }
        val input = AgentsModel.timelineInput(state, "t1", emptySet())!!
        assertEquals(20, input.items.count { it.kind == AgentItemKind.USER })
        assertEquals((1..20).map { run(it) }, input.leftOut)
        assertEquals(setOf(102uL), input.reading)
        assertEquals(101uL, input.oldest)
        assertSame("another thread's", state, AgentsModel.withTranscript(state, "t2", session = false) { Transcript() })
        assertSame("a session's", state, AgentsModel.withTranscript(state, "t1", session = true) { Transcript() })
    }

    @Test
    fun `the agent's next step after a page isn't a gap, nor is one it left out`() {
        val open = AgentsModel.withPage(AgentsModel.opened(AgentsState(), "t1"), page(1..2), Rules)
        val next = AgentsModel.reduce(open, Event.AgentItemChanged("pc", "t1", item(300)))
        assertNull(next.reread)
        val step = AgentsModel.reduce(open, Event.AgentItemChanged("pc", "t1", steps(2, 50..50).single()))
        assertNull(step.reread)
        assertEquals(open.open!!.items, step.state.open!!.items)
        val far = AgentsModel.reduce(open, Event.AgentItemChanged("pc", "t1", item(305)))
        assertEquals("t1", far.reread)
    }

    // ---- What a tap reads first ----

    private fun row(key: String, kind: AgentRowKind) = AgentRow(key = key, kind = kind, turn = 1u, depth = 0u, itemId = "", seq = 0uL)

    @Test
    fun `a row knows the steps behind it`() {
        val rows = listOf(
            row("f:3", AgentRowKind.Fold(workedMs = 1_000L, hidden = 90u, open = false, left = listOf(302uL, 350uL))),
            row("l:102", AgentRowKind.LeftOut(from = 102uL, steps = 40u)),
            row("c:3", AgentRowKind.Changes(files = emptyList(), adds = 1u, dels = 0u, more = 0u, left = listOf(302uL))),
            row("f:4", AgentRowKind.Fold(workedMs = 1_000L, hidden = 2u, open = false)),
        )
        assertEquals("the newest first", StepsBehind(listOf(350uL, 302uL)), StepsBehind.of(rows, "f:3"))
        assertEquals(StepsBehind(listOf(102uL), itself = true), StepsBehind.of(rows, "l:102"))
        assertEquals("a changed file", StepsBehind(listOf(302uL)), StepsBehind.of(rows, "c:3:0"))
        assertEquals(StepsBehind(emptyList()), StepsBehind.of(rows, "f:4"))
        assertEquals(StepsBehind(emptyList()), StepsBehind.of(rows, "gone"))
    }
}
