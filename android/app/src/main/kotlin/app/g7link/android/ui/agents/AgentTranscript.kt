// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.runtime.Immutable
import app.g7link.core.AgentItem
import app.g7link.core.AgentKept
import app.g7link.core.AgentLeftOut
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind
import app.g7link.core.AgentThreadState
import app.g7link.core.agentItemsMeet
import app.g7link.core.agentItemsShorten

/** Item [seq] is one of the steps of this run. */
internal operator fun AgentLeftOut.contains(seq: ULong): Boolean = seq in from..to

/** What the shared core says of joining and shortening a transcript. JVM tests, which can't load it, bring their own. */
interface TranscriptRules {
    /** A page that starts at [from] was read, having left [page] out: what stays of the [items] held beside it. */
    fun meet(items: List<AgentItem>, leftOut: List<AgentLeftOut>, page: List<AgentLeftOut>, from: ULong): AgentKept

    /** What stays of a transcript that got long: not the steps behind closed folds, nor all but the last turn's newest. */
    fun shorten(items: List<AgentItem>, leftOut: List<AgentLeftOut>, state: AgentThreadState, open: List<String>): AgentKept
}

object FfiTranscriptRules : TranscriptRules {
    /** Steps kept of the last turn. */
    private const val NEWEST_STEPS = 200

    override fun meet(items: List<AgentItem>, leftOut: List<AgentLeftOut>, page: List<AgentLeftOut>, from: ULong): AgentKept =
        agentItemsMeet(items, leftOut, page, from)

    override fun shorten(items: List<AgentItem>, leftOut: List<AgentLeftOut>, state: AgentThreadState, open: List<String>): AgentKept =
        agentItemsShorten(items, leftOut, state, NEWEST_STEPS.toUInt(), open)
}

/**
 * What the phone holds of a transcript: its [items] in `seq` order, the runs
 * of steps left out between them ([leftOut]) until the row they're behind is
 * opened, whether there's more before, and the runs being read now. A page is
 * made of whole exchanges, so every one of them brings messages in.
 */
@Immutable
data class Transcript(
    val items: List<AgentItem> = emptyList(),
    val leftOut: List<AgentLeftOut> = emptyList(),
    val moreBefore: Boolean = false,
    val reading: Set<ULong> = emptySet(),
) {
    /** Where what's here starts: what's before it is asked for. */
    val oldest: ULong? get() = oldestOf(items, leftOut)

    /** Item [seq] is a step that wasn't read. */
    fun isLeftOut(seq: ULong): Boolean = leftOut.any { seq in it } && items.none { it.seq == seq }

    /**
     * The newest page. Earlier ones stay when it goes on from them
     * ([AgentsModel.stillBefore]), and so do the steps read of its answers.
     */
    fun newest(page: Transcript, rules: TranscriptRules): Transcript {
        val from = page.oldest ?: return Transcript(moreBefore = page.moreBefore)
        val older = if (page.moreBefore) AgentsModel.stillBefore(page.items, items).filter { it.seq < from } else emptyList()
        val runs = leftOut.filter { if (page.moreBefore) older.isNotEmpty() || it.to >= from else it.from >= from }
        val steps = items.filter { item -> item.seq >= from && page.leftOut.any { item.seq in it } }
        val told = runs + page.leftOut
        val met = if (told.isEmpty()) null else rules.meet((older + steps).filter { item -> told.any { item.seq in it } }, runs, page.leftOut, from)
        val gone = met?.drop.orEmpty().toHashSet()
        val held = (older + steps).filter { it.seq !in gone }
        return copy(
            items = joined(held, page.items),
            leftOut = met?.leftOut.orEmpty(),
            moreBefore = if (older.isEmpty()) page.moreBefore else moreBefore,
        ).bounded()
    }

    /** The page before [before], where this started when it was asked for. */
    fun older(before: ULong, page: Transcript): Transcript {
        val first = oldest
        // Read twice, or what it would join was let go meanwhile.
        if (first != null && first != before) return this
        return copy(
            items = joined(page.items.filter { it.seq < before }, items),
            leftOut = page.leftOut.filter { it.to < before } + leftOut,
            moreBefore = page.moreBefore,
        )
    }

    /** The item to read before for the next steps of the run [from]; null when they're all here. */
    fun unreadBefore(from: ULong): ULong? {
        val run = leftOut.firstOrNull { it.from == from } ?: return null
        val oldest = items.firstOrNull { it.seq in run }?.seq ?: return run.to + 1uL
        return oldest.takeIf { it > run.from }
    }

    /** Steps of the run [from], [read] before item [before]; [more]: others come before them. */
    fun withSteps(from: ULong, before: ULong, read: List<AgentItem>, more: Boolean): Transcript {
        if (unreadBefore(from) != before) return this
        val run = leftOut.first { it.from == from }
        val whole = !more || (read.minOfOrNull { it.seq } ?: from) <= from
        return copy(
            items = joined(read.filter { it.seq in run && it.seq < before }, items),
            leftOut = if (whole) leftOut - run else leftOut,
        )
    }

    /** An item came or changed. A step that wasn't read stays so. */
    fun with(item: AgentItem): Transcript {
        val index = items.indexOfFirst { it.seq == item.seq }
        if (index >= 0) return copy(items = items.toMutableList().also { it[index] = item })
        if (leftOut.any { item.seq in it }) return this
        val at = items.indexOfFirst { it.seq > item.seq }.let { if (it < 0) items.size else it }
        return copy(items = items.toMutableList().also { it.add(at, item) }).bounded()
    }

    /** The messages in [range] left the thread, whole turns of it. */
    fun without(range: ULongRange): Transcript = copy(
        items = items.filterNot { it.seq in range },
        leftOut = leftOut.filter { it.to < range.first || it.from > range.last },
    )

    /** [kept] is what's to stay of what [was] held; nothing when more than new messages came since. */
    fun shortened(was: Transcript, kept: AgentKept): Transcript {
        val goesOn = items.size >= was.items.size && was.items.indices.all { items[it].seq == was.items[it].seq }
        if (!goesOn || leftOut != was.leftOut || reading.isNotEmpty() || kept.drop.isEmpty()) return this
        val gone = kept.drop.toHashSet()
        return copy(items = items.filter { it.seq !in gone }, leftOut = kept.leftOut)
    }

    /** At most [MOST_ITEMS]: the newest stay, the oldest can be read again. */
    private fun bounded(): Transcript {
        if (items.size <= MOST_ITEMS) return this
        val kept = items.takeLast(MOST_ITEMS)
        return copy(items = kept, leftOut = leftOut.filter { it.from > kept.first().seq }, moreBefore = true)
    }

    companion object {
        /** From here on the steps are left out again ([TranscriptRules.shorten]). */
        const val LONG = 1000

        /** The most held, whatever they are. Below the render crate's `MAX_ITEMS_IN`, so all of it is drawn. */
        const val MOST_ITEMS = 5000

        fun oldestOf(items: List<AgentItem>, leftOut: List<AgentLeftOut>): ULong? =
            listOfNotNull(items.firstOrNull()?.seq, leftOut.firstOrNull()?.from).minOrNull()

        /** A page as the PC sent it. */
        fun of(items: List<AgentItem>, leftOut: List<AgentLeftOut>, moreBefore: Boolean): Transcript =
            Transcript(joined(emptyList(), items), leftOut.sortedBy { it.from }, moreBefore)

        /** Both in `seq` order, those of [second] for the ones in both. */
        private fun joined(first: List<AgentItem>, second: List<AgentItem>): List<AgentItem> {
            val seqs = second.mapTo(HashSet()) { it.seq }
            return (first.filter { it.seq !in seqs } + second).distinctBy { it.seq }.sortedBy { it.seq }
        }
    }
}

/** What a tap on a row has to read first: the [runs] of steps left out behind it, the newest first. */
@Immutable
data class StepsBehind(val runs: List<ULong>, /** The row stands for them, and doesn't open. */ val itself: Boolean = false) {
    companion object {
        fun of(rows: List<AgentRow>, key: String): StepsBehind {
            when (val kind = rows.firstOrNull { it.key == key }?.kind) {
                is AgentRowKind.LeftOut -> return StepsBehind(listOf(kind.from), itself = true)
                is AgentRowKind.Fold -> return StepsBehind(kind.left.reversed())
                null -> Unit
                else -> return StepsBehind(emptyList())
            }
            // A changed file, by its Changes row and its index ("c:3:0").
            val changes = rows.firstOrNull { it.key == key.substringBeforeLast(':') }?.kind as? AgentRowKind.Changes
            return StepsBehind(changes?.left?.reversed().orEmpty())
        }
    }
}
