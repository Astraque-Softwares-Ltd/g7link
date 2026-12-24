// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.IntOffset
import app.g7link.android.ui.theme.G7Motion
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind

/**
 * A row's motion while a tap's rows settle ([RowsMotion]): what it opened fades in as the rows below
 * slide down, what it closed fades out as they slide up. Otherwise none, so rows streaming in, the
 * first load and Earlier's rows stay as they were.
 */
internal fun LazyItemScope.rowMotion(moving: Boolean): Modifier =
    if (moving) {
        Modifier.animateItem(fadeInSpec = ROW_IN, placementSpec = ROW_MOVE, fadeOutSpec = ROW_OUT)
    } else {
        Modifier.animateItem(fadeInSpec = null, placementSpec = null, fadeOutSpec = null)
    }

/** The footer's items (the thread's end, held messages, a reply on its way), moving with the rows ([rowMotion]). */
internal class MovingItems(private val scope: LazyListScope, private val moving: () -> Boolean) : LazyListScope {
    override fun item(key: Any?, contentType: Any?, content: @Composable LazyItemScope.() -> Unit) {
        // Read outside the item's scope: its DSL marker hides this class's members.
        val moves = moving
        scope.item(key, contentType) {
            val itemScope = this
            Column(rowMotion(moves())) { itemScope.content() }
        }
    }

    override fun items(
        count: Int,
        key: ((index: Int) -> Any)?,
        contentType: (index: Int) -> Any?,
        itemContent: @Composable LazyItemScope.(index: Int) -> Unit,
    ) {
        val moves = moving
        scope.items(count, key, contentType) { index ->
            val itemScope = this
            Column(rowMotion(moves())) { itemScope.itemContent(index) }
        }
    }
}

/** To the end of the last row: at once, or as a short scroll. */
internal suspend fun LazyListState.toEnd(animate: Boolean) {
    val total = layoutInfo.totalItemsCount
    if (total <= 0) return
    if (animate) animateScrollToItem(total - 1) else scrollToItem(total - 1)
    scrollBy(END_SCROLL)
}

/** More than any row is tall: scrolls to the end of the last one. */
private const val END_SCROLL = 100_000f

/**
 * The first message on screen when Earlier was tapped: its key, its index in the list
 * and how far below the list's top it was, so it can be put back after rows go in above it.
 */
/**
 * When the timeline follows its end and when it offers to go there (the
 * owner's ask, 2026-11-24): it follows while the reader is at the end, stops
 * while they read further up, and goes back on their own send or the button.
 */
internal object TimelineFollow {
    /** The jump button shows while the reader is away from the end: they scrolled up and there's more below. */
    fun jumpShown(following: Boolean, moreBelow: Boolean): Boolean = !following && moreBelow

    /**
     * Whether rows came in below that the reader hasn't seen: the newest row
     * changed ([before] to [newest]) while they weren't following; following
     * again clears it.
     */
    fun unseen(was: Boolean, following: Boolean, before: Any?, newest: Any?): Boolean = when {
        following -> false
        before != null && newest != null && newest != before -> true
        else -> was
    }
}

/**
 * When the transcript's rows move (the owner's ask, 2026-11-24): only while what the reader just
 * opened or closed settles. A tap opens the window ([tapped], with whether its row was open); the
 * first rows where that row turned ([landed]) keep it open [SETTLE_MS] longer, for their motion to
 * end. If they don't come, it closes [WAIT_MS] after the tap. Rows streaming in, the first load and
 * Earlier's rows come while it's closed, so they don't move.
 */
@Immutable
internal data class RowsMotion(
    /** The row tapped, until its rows come. */
    val key: String? = null,
    /** Whether it was open when tapped; null when it wasn't found. */
    val wasOpen: Boolean? = null,
    /** When the window closes (uptime); null while it's closed. */
    val untilMs: Long? = null,
) {
    val moving: Boolean get() = untilMs != null

    /** The reader tapped [key], a row that was [open] (null: not in the rows). */
    fun tapped(key: String, open: Boolean?, nowMs: Long): RowsMotion = RowsMotion(key, open, nowMs + WAIT_MS)

    /**
     * New rows came, with the tapped row [open] (null: gone). When they're the ones the tap asked
     * for (the row turned), the motion that lets them settle, over [SETTLE_MS] times Android's
     * animation [scale] (never shorter); else null, as they're some other change.
     */
    fun landed(open: Boolean?, nowMs: Long, scale: Float = 1f): RowsMotion? {
        val until = untilMs ?: return null
        if (key == null || nowMs >= until) return null
        if (wasOpen != null && open == wasOpen) return null
        return RowsMotion(untilMs = nowMs + (SETTLE_MS * scale.coerceAtLeast(1f)).toLong())
    }

    companion object {
        /** From a tap to its rows, at most. */
        const val WAIT_MS = 1_000L

        /** From a tap's rows to the end of their motion ([ROW_MOVE_MS]), with room to spare. */
        const val SETTLE_MS = 400L

        /**
         * Whether the row a toggle names is open in [rows]: a step, group, thought, fold, plan or
         * question by its key, a changed file by its Changes row's key and its index ("key:2").
         * Null when there's no such row.
         */
        fun openIn(rows: List<AgentRow>, key: String): Boolean? {
            rows.firstOrNull { it.key == key }?.let { return openOf(it.kind) }
            val cut = key.lastIndexOf(':')
            if (cut <= 0) return null
            val index = key.substring(cut + 1).toIntOrNull() ?: return null
            val head = key.substring(0, cut)
            val changes = rows.firstOrNull { it.key == head }?.kind as? AgentRowKind.Changes ?: return null
            return changes.files.getOrNull(index)?.open
        }

        private fun openOf(kind: AgentRowKind): Boolean? = when (kind) {
            is AgentRowKind.Tool -> kind.open
            is AgentRowKind.Group -> kind.open
            is AgentRowKind.Thought -> kind.open
            is AgentRowKind.Fold -> kind.open
            is AgentRowKind.Plan -> kind.open
            is AgentRowKind.Question -> kind.open
            is AgentRowKind.User, is AgentRowKind.Block, is AgentRowKind.Detail, is AgentRowKind.Changes,
            is AgentRowKind.ChangesNote, is AgentRowKind.Mark, is AgentRowKind.Notice, is AgentRowKind.Live,
            -> null
        }
    }
}

// A tap's rows: what opens fades in a beat after the rows below start sliding down, what closes
// fades quickly as they slide up over it; G7's move easing, no bounce.
private const val ROW_MOVE_MS = 240
private val ROW_MOVE: FiniteAnimationSpec<IntOffset> = tween(ROW_MOVE_MS, easing = G7Motion.Move)
private val ROW_IN: FiniteAnimationSpec<Float> = tween(180, delayMillis = 60, easing = LinearOutSlowInEasing)
private val ROW_OUT: FiniteAnimationSpec<Float> = tween(120, easing = LinearOutSlowInEasing)

/** A disclosure chevron's turn. */
internal const val TURN_MS = G7Motion.SMALL_IN

internal data class EarlierAnchor(val key: Any, val index: Int, val offset: Int) {
    companion object {
        /**
         * The held message's index now, if earlier rows went in above it; else null (nothing
         * came, or it's gone). [keys]: the rows' keys in order; [earlier]: the Earlier row
         * still leads the list.
         */
        fun moved(keys: List<Any>, held: EarlierAnchor, earlier: Boolean): Int? {
            val at = keys.indexOf(held.key)
            if (at < 0) return null
            val index = at + if (earlier) 1 else 0
            return index.takeIf { it > held.index }
        }
    }
}
