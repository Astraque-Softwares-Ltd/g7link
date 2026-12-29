// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.core.AgentRowKind
import kotlinx.coroutines.flow.first

/** The Earlier row's key in the list. */
internal const val EARLIER_KEY = "earlier"

/** The row over the oldest one here, when more can be read. It's as tall while they load. */
@Composable
internal fun EarlierRow(loading: Boolean, onLoad: () -> Unit, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        G7RowAction(
            label = stringResource(R.string.agents_load_earlier),
            onClick = onLoad,
            enabled = !loading,
            modifier = Modifier.alpha(if (loading) 0f else 1f),
        )
        if (loading) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
    }
}

/**
 * Whether the Earlier row shows and whether it loads, for the rows on screen: they're made off the
 * main thread, a moment after the items they come from ([first] is the oldest item read, [shown] the
 * oldest the rows were made from). Until they're in, it stays as it was.
 */
internal data class EarlierState(val shown: Boolean, val loading: Boolean, /** Where the rows start. */ val from: ULong? = null) {
    companion object {
        fun of(first: ULong?, shown: ULong?, more: Boolean, loading: Boolean): EarlierState {
            val coming = first != null && shown != null && first < shown
            return EarlierState(shown = shown != null && (more || coming), loading = loading || coming, from = shown)
        }
    }
}

/** Where a row goes so that what the reader sees stays still: its index in the list, and how far below the list's top it is. */
internal data class HeldPlace(val index: Int, val offset: Int) {
    /** A row on screen: its key, how far below the list's top it is, and how tall. */
    data class Seen(val key: Any, val offset: Int, val size: Int)

    companion object {
        /** The list finds a row that moved by fewer than this itself. */
        const val NEAR = 90

        /**
         * The rows' keys were [before] and are [now], and others lead them (earlier ones came in above, or
         * the oldest were folded or let go), or steps came in under one of [lines], the "Show earlier steps"
         * rows with steps below. Null when the list keeps its place by itself, which it does by its first
         * item on screen, but not by the Earlier row: rows would come in below that, and push down what's
         * read. [seen] is what's on screen, [earlier] whether that row leads the list now.
         */
        fun of(before: List<Any>, now: List<Any>, seen: List<Seen>, earlier: Boolean, lines: Set<Any> = emptySet()): HeldPlace? {
            if (before.isEmpty() || now.isEmpty()) return null
            val lead = if (earlier) 1 else 0
            val shown = seen.filter { it.key != EARLIER_KEY }
            // The steps below such a line stay, not what's above it.
            val below = if (lines.isEmpty()) null else firstMoved(before, now, lines)?.let { from -> shown.filter { before.indexOf(it.key) >= from } }
            if (before.first() == now.first() && below.isNullOrEmpty()) return null
            val rows = below?.ifEmpty { null } ?: shown
            // By a row with the same one above it, so what's above it is no taller; else by any that's left.
            var held: HeldPlace? = null
            for (row in rows) {
                val was = before.indexOf(row.key)
                val at = now.indexOf(row.key)
                if (was < 0 || at < 0) continue
                val place = HeldPlace(at + lead, row.offset)
                if (was > 0 && at > 0 && before[was - 1] == now[at - 1]) {
                    val first = seen.first()
                    val byItself = first.key == rows.first().key && now.indexOf(first.key).let { it >= 0 && it - before.indexOf(first.key) in 0..NEAR }
                    return place.takeUnless { byItself }
                }
                if (held == null) held = place
            }
            if (held != null) return held
            // All of them were folded: what came after them stays under them.
            val last = rows.lastOrNull { it.key in before } ?: return null
            val next = before.drop(before.indexOf(last.key) + 1).firstOrNull { it in now } ?: return null
            return HeldPlace(now.indexOf(next) + lead, last.offset + last.size)
        }

        /** Where in [before] the row is that had one of [lines] above it and has another now. */
        private fun firstMoved(before: List<Any>, now: List<Any>, lines: Set<Any>): Int? = (1..before.lastIndex).firstOrNull { index ->
            if (before[index - 1] !in lines) return@firstOrNull false
            val at = now.indexOf(before[index])
            at > 0 && now[at - 1] != before[index - 1]
        }
    }
}

/** The rows a list shows, as [KeepPlace] compares them: their keys, and the "Show earlier steps" rows among them that have steps below. */
@Immutable
internal data class ListKeys(val all: List<Any>, val lines: Set<Any>) {
    companion object {
        fun of(units: List<RowUnit>): ListKeys = ListKeys(
            units.map { it.key },
            units.zipWithNext().mapNotNullTo(HashSet()) { (unit, next) ->
                val line = (unit as? RowUnit.One)?.row?.takeIf { it.kind is AgentRowKind.LeftOut }
                val under = when (next) {
                    is RowUnit.One -> next.row
                    is RowUnit.Plan -> next.head
                }
                line?.key?.takeIf { under.depth >= line.depth }
            },
        )
    }
}

/**
 * Keeps what the reader sees where it is when other rows come to lead the list, or go in above the ones
 * read. [keys] are the rows' keys in this composition; the list is told before it's laid out with them,
 * so no frame shows anything else.
 */
@Composable
internal fun KeepPlace(state: LazyListState, keys: ListKeys, earlier: Boolean) {
    val shown = remember { arrayOf(ListKeys(emptyList(), emptySet())) }
    SideEffect {
        val before = shown[0]
        if (before === keys) return@SideEffect
        shown[0] = keys
        val seen = state.layoutInfo.visibleItemsInfo.map { HeldPlace.Seen(it.key, it.offset, it.size) }
        val place = HeldPlace.of(before.all, keys.all, seen, earlier, before.lines) ?: return@SideEffect
        state.requestScrollToItem(place.index, -place.offset)
    }
}

/**
 * Many rows that come in above go in a few at a time, one frame after the other: as many as the list finds
 * its place among by itself, so a scroll under way isn't stopped. [whole]: all at once.
 */
@Composable
internal fun comingIn(units: List<RowUnit>, whole: Boolean): List<RowUnit> {
    val last = remember { arrayOf<List<RowUnit>>(emptyList()) }
    var skip by remember(units) { mutableIntStateOf(if (whole) 0 else rowsToHold(last[0], units)) }
    LaunchedEffect(units) {
        while (skip > 0) {
            withFrameNanos { }
            skip = (skip - ROWS_A_FRAME).coerceAtLeast(0)
        }
    }
    val shown = remember(units, skip) { if (skip == 0) units else units.subList(skip, units.size) }
    SideEffect { last[0] = shown }
    return shown
}

/** How many of the first rows [now] wait for the next frame, when those shown [before] have them come in above. */
internal fun rowsToHold(before: List<RowUnit>, now: List<RowUnit>): Int {
    if (before.isEmpty() || now.size <= ROWS_A_FRAME) return 0
    val index = HashMap<Any, Int>(now.size)
    now.forEachIndexed { at, unit -> index.putIfAbsent(unit.key, at) }
    val first = before.firstNotNullOfOrNull { index[it.key] } ?: return 0
    return (first - ROWS_A_FRAME).coerceAtLeast(0)
}

internal const val ROWS_A_FRAME = HeldPlace.NEAR - 10

/**
 * Reads the exchanges before the first ones as the reader nears them, so scrolling up is enough; and when
 * those here don't fill the list. Ones that couldn't be read aren't asked for over and over, but again
 * when the reader comes back up; the Earlier row always does.
 */
@Composable
internal fun LoadNearTop(state: LazyListState, earlier: EarlierState, onLoad: () -> Unit) {
    var asked by remember { mutableStateOf<ULong?>(null) }
    val load by rememberUpdatedState(onLoad)
    LaunchedEffect(earlier) {
        if (!earlier.shown) asked = null
        if (!earlier.shown || earlier.loading || earlier.from == null) return@LaunchedEffect
        // Once these rows are laid out.
        withFrameNanos { }
        withFrameNanos { }
        val near = snapshotFlow { nearTop(state.layoutInfo.visibleItemsInfo.firstOrNull()?.index, state.layoutInfo.visibleItemsInfo.size) }
        if (earlier.from == asked) near.first { !it }
        near.first { it }
        asked = earlier.from
        load()
    }
}

/** The reader is two screens of rows from the top, or closer: [first] is the first of the [count] on screen. */
internal fun nearTop(first: Int?, count: Int): Boolean = first != null && first <= 2 * count
