// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7RowAction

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
internal data class EarlierState(val shown: Boolean, val loading: Boolean) {
    companion object {
        fun of(first: ULong?, shown: ULong?, more: Boolean, loading: Boolean): EarlierState {
            val coming = first != null && shown != null && first < shown
            return EarlierState(shown = shown != null && (more || coming), loading = loading || coming)
        }
    }
}

/** Where a row goes so that what the reader sees stays still: its index in the list, and how far below the list's top it is. */
internal data class HeldPlace(val index: Int, val offset: Int) {
    /** A row on screen: its key, how far below the list's top it is, and how tall. */
    data class Seen(val key: Any, val offset: Int, val size: Int)

    companion object {
        /** The list finds a row that moved by fewer than this itself. */
        private const val NEAR = 90

        /**
         * The rows' keys were [before] and are [now], and others lead them: earlier ones came in above, or
         * the oldest were folded or let go. Null when the list keeps its place by itself, which it does by
         * its first item on screen, but not by the Earlier row: rows would come in below that, and push down
         * what's read. [seen] is what's on screen, [earlier] whether that row leads the list now.
         */
        fun of(before: List<Any>, now: List<Any>, seen: List<Seen>, earlier: Boolean): HeldPlace? {
            if (before.isEmpty() || now.isEmpty() || before.first() == now.first()) return null
            val lead = if (earlier) 1 else 0
            val rows = seen.filter { it.key != EARLIER_KEY }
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
    }
}

/**
 * Keeps what the reader sees where it is when other rows come to lead the list. [keys] are the rows' keys
 * in this composition; the list is told before it's laid out with them, so no frame shows anything else.
 */
@Composable
internal fun KeepPlace(state: LazyListState, keys: List<Any>, earlier: Boolean) {
    val shown = remember { arrayOf<List<Any>>(emptyList()) }
    SideEffect {
        val before = shown[0]
        if (before === keys) return@SideEffect
        shown[0] = keys
        val seen = state.layoutInfo.visibleItemsInfo.map { HeldPlace.Seen(it.key, it.offset, it.size) }
        val place = HeldPlace.of(before, keys, seen, earlier) ?: return@SideEffect
        state.requestScrollToItem(place.index, -place.offset)
    }
}

/**
 * A page that doesn't fill the list has the one before it read too: with room left, the rows on screen
 * would have to move down once it's asked for. Once for each oldest row, so one that can't be read isn't
 * asked for over and over.
 */
@Composable
internal fun FillList(state: LazyListState, keys: List<Any>, earlier: EarlierState, onLoad: () -> Unit) {
    var filledFrom by remember { mutableStateOf<Any?>(null) }
    val load by rememberUpdatedState(onLoad)
    LaunchedEffect(keys, earlier) {
        val first = keys.firstOrNull() ?: return@LaunchedEffect
        if (!earlier.shown || earlier.loading || first == filledFrom) return@LaunchedEffect
        // Once these rows are laid out.
        withFrameNanos { }
        withFrameNanos { }
        if (state.canScrollForward || state.canScrollBackward) return@LaunchedEffect
        filledFrom = first
        load()
    }
}
