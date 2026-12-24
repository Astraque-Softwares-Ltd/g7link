// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import android.os.SystemClock
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Motion
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.core.AgentBlockKind
import app.g7link.core.AgentDiffDoc
import app.g7link.core.AgentItem
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind
import app.g7link.core.AgentSpan
import app.g7link.core.AgentThread
import app.g7link.core.AgentVia
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// The gutter of a step's line (the design's GUT and LABEL_X): disclosure, gap, glyph, gap.
internal val GUTTER = 14.dp
internal val GLYPH = 16.dp
internal val LABEL_X = GUTTER + 4.dp + GLYPH + 8.dp

/** How far a nested row (inside an open group, fold or step) moves in, with its hairline. */
private val NEST = 17.dp

/**
 * What the rows need besides themselves: the items they came from (by id), the
 * folder's label, and for a plan's card whether it's the newest proposed one and
 * whether the thread runs; the thumbnails of images sent with messages.
 */
@Immutable
internal class RowsContext(
    val items: Map<String, AgentItem>,
    val folder: String,
    val newestPlan: String? = null,
    val running: Boolean = false,
    val implementing: Boolean = false,
    val thumbs: ImageThumbs? = null,
    /** The thread, for Undo on a rewind's notice (its `undo`). */
    val thread: AgentThread? = null,
    /** The PC's name ("Undo it on %1."). */
    val pcName: String = "",
    /** The time now, a little stale: whether Undo still lasts. */
    val nowMs: Long = 0L,
    /** The message lit for a moment (opened from a search hit). */
    val highlightSeq: ULong? = null,
    /** An undo is on its way. */
    val undoing: Boolean = false,
    /** The agent's name ("Approved by Codex's reviewer"); blank: the thread's agent id. */
    val agentName: String = "",
)

/** What a tap on a row does. */
@Immutable
internal class RowActions(
    /** Opens or closes the row with this key (a step, group, thought, fold or changed file). */
    val toggle: (String) -> Unit,
    /** A link was tapped: open it, or show where it goes first. */
    val link: (AgentSpan, String) -> Unit,
    /** Long-press Copy on a step, or Copy on code, a command or output. */
    val copy: (String) -> Unit,
    /** A step's output in full: the tool item's id. */
    val output: (String) -> Unit,
    /** An edit in full, with its heading ("Edit 1 of 3"). */
    val diff: (String, AgentDiffDoc) -> Unit,
    /** The "Waiting for you" line: bring the request into view. */
    val mark: () -> Unit,
    /** "Implement" on a plan's card, in the mode the folder remembers: the plan item's id. */
    val implement: (String) -> Unit = {},
    /** The arrow beside it: the modes it may be implemented in. */
    val implementIn: (String) -> Unit = {},
    /** "Change the plan": the reply box, to say what to change. */
    val changePlan: () -> Unit = {},
    /** Long-press on your message or a turn's final answer: its sheet (Copy, Edit, Rewind, Fork). */
    val messageActions: (AgentRow) -> Unit = {},
    /** A recorded Changes row: the turn's diff, at a file when one was tapped. */
    val openChanges: (UInt, String?) -> Unit = { _, _ -> },
    /** Undo on a rewind's notice. */
    val undo: () -> Unit = {},
) {
    /** The same actions, opening and closing rows with [toggle]. */
    fun withToggle(toggle: (String) -> Unit): RowActions =
        RowActions(toggle, link, copy, output, diff, mark, implement, implementIn, changePlan, messageActions, openChanges, undo)
}

/**
 * A thread's rows from the FFI (contract §P6.2), keyed by their keys and typed
 * by their kind; an Earlier row on top when more can be read; following the
 * end while it's in view. [footer] adds the thread's end (failed, paused).
 */
@Composable
internal fun AgentRowsList(
    rows: List<AgentRow>,
    context: RowsContext,
    actions: RowActions,
    earlier: Boolean,
    loadingEarlier: Boolean,
    onLoadEarlier: () -> Unit,
    listState: LazyListState,
    modifier: Modifier = Modifier,
    footer: (LazyListScope.() -> Unit)? = null,
    /** Scroll once to the first row at or after this message (a search hit), instead of following the end. */
    scrollTo: ULong? = null,
    /** Bumped when the user sends: the list goes to its end and follows it again, however far up they were. */
    jump: Int = 0,
) {
    // Follows new rows while the end is in view; scrolling up stops that, scrolling back down resumes it.
    var follow by remember { mutableStateOf(scrollTo == null) }
    var scrolledTo by remember { mutableStateOf<ULong?>(null) }
    // Rows that came in below while the reader was up the list, and the newest row's key, to tell.
    var unseen by remember { mutableStateOf(false) }
    var newestKey by remember { mutableStateOf<Any?>(null) }
    // The list's own scrolls to its end aren't the reader's: they don't stop following.
    var jumping by remember { mutableStateOf(false) }
    val reduced = LocalReducedMotion.current
    val scope = rememberCoroutineScope()
    // Rows move only while what the reader just opened or closed settles (RowsMotion).
    var motion by remember { mutableStateOf(RowsMotion()) }
    val moving by remember { derivedStateOf { motion.moving } }
    val currentRows by rememberUpdatedState(rows)
    val listActions = remember(actions, reduced) {
        if (reduced) {
            actions
        } else {
            actions.withToggle { key ->
                motion = motion.tapped(key, RowsMotion.openIn(currentRows, key), SystemClock.uptimeMillis())
                actions.toggle(key)
            }
        }
    }
    LaunchedEffect(motion.untilMs) {
        val until = motion.untilMs ?: return@LaunchedEffect
        delay((until - SystemClock.uptimeMillis()).coerceAtLeast(0L))
        motion = RowsMotion()
    }
    // A tap's rows came: following again only if the end is still in view once they're laid out.
    var landed by remember { mutableIntStateOf(0) }
    LaunchedEffect(landed) {
        if (landed == 0) return@LaunchedEffect
        withFrameNanos { }
        follow = !listState.canScrollForward
        if (follow) unseen = false
    }
    val toLatest: suspend (Boolean) -> Unit = { animate ->
        jumping = true
        try {
            listState.toEnd(animate)
        } finally {
            jumping = false
        }
        follow = true
        unseen = false
    }
    // The list keeps its place by the first item on screen, which is the Earlier row when
    // it's tapped: earlier rows would go in below it and the view would stay on it. Hold
    // the first message on screen instead, at the same height.
    var anchor by remember { mutableStateOf<EarlierAnchor?>(null) }
    val loadEarlier: () -> Unit = {
        val layout = listState.layoutInfo
        anchor = layout.visibleItemsInfo.firstOrNull { it.key != EARLIER_KEY }?.let {
            EarlierAnchor(it.key, it.index, it.offset - layout.viewportStartOffset)
        }
        onLoadEarlier()
    }
    LaunchedEffect(listState) {
        snapshotFlow { listState.isScrollInProgress to listState.canScrollForward }
            .collect { (scrolling, more) ->
                if (scrolling && !jumping) {
                    follow = !more
                    if (follow) unseen = false
                }
            }
    }
    // The user sent something: to the end, where their message and what answers it come in.
    LaunchedEffect(jump) {
        if (jump == 0) return@LaunchedEffect
        follow = true
        unseen = false
        // Rows the send added under the list (a held message, a reply on its way) are laid out first.
        withFrameNanos { }
        toLatest(!reduced)
    }
    LaunchedEffect(rows, scrollTo) {
        val newest = AgentPlanCards.units(rows).lastOrNull()?.key
        val tapped = motion.key?.let { key ->
            motion.landed(RowsMotion.openIn(rows, key), SystemClock.uptimeMillis(), coroutineContext[MotionDurationScale]?.scaleFactor ?: 1f)
        }
        if (tapped != null) motion = tapped
        // What the reader opened isn't news from below.
        if (tapped == null) unseen = TimelineFollow.unseen(unseen, follow, newestKey, newest)
        newestKey = newest
        val held = anchor
        val moved = held?.let { EarlierAnchor.moved(AgentPlanCards.units(rows).map { unit -> unit.key }, it, earlier) }
        if (held != null && moved != null) {
            anchor = null
            follow = false
            listState.scrollToItem(moved)
            listState.scrollBy(-held.offset.toFloat())
            return@LaunchedEffect
        }
        val target = scrollTo
        if (target != null && scrolledTo != target && rows.isNotEmpty()) {
            val units = AgentPlanCards.units(rows)
            val at = units.indexOfFirst { unit -> (lastRow(unit)?.seq ?: 0uL) >= target }
            if (at >= 0) {
                scrolledTo = target
                follow = false
                listState.scrollToItem(at + if (earlier) 1 else 0)
                return@LaunchedEffect
            }
        }
        if (tapped != null) {
            // The tapped row stays under the finger: no going to the end for what it opened.
            follow = false
            landed++
            return@LaunchedEffect
        }
        if (follow && rows.isNotEmpty()) toLatest(false)
    }
    val moreBelow by remember(listState) { derivedStateOf { listState.canScrollForward } }
    Box(modifier.fillMaxWidth()) {
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
        ) {
            if (earlier) {
                item(key = EARLIER_KEY, contentType = "earlier") {
                    Box(rowMotion(moving).fillMaxWidth().padding(bottom = 12.dp), contentAlignment = Alignment.Center) {
                        if (loadingEarlier) {
                            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        } else {
                            G7RowAction(label = stringResource(R.string.agents_load_earlier), onClick = loadEarlier)
                        }
                    }
                }
            }
            val units = AgentPlanCards.units(rows)
            items(units.size, key = { units[it].key }, contentType = { unitType(units[it]) }) { index ->
                val moves = rowMotion(moving)
                when (val unit = units[index]) {
                    is RowUnit.One -> {
                        val row = unit.row
                        val gap = topGap(lastRow(units.getOrNull(index - 1)), row)
                        NestedRow(row.depth.toInt(), gap, moves) {
                            Lit(lit = context.highlightSeq != null && row.seq == context.highlightSeq) { AgentRowView(row, context, listActions) }
                        }
                    }
                    is RowUnit.Plan -> NestedRow(unit.head.depth.toInt(), if (index > 0) 12.dp else 0.dp, moves) { PlanCard(unit, context, listActions) }
                }
            }
            footer?.invoke(MovingItems(this) { moving })
        }
        if (TimelineFollow.jumpShown(follow, moreBelow)) {
            JumpToLatest(
                unseen = unseen,
                onClick = { scope.launch { toLatest(!reduced) } },
                modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
            )
        }
    }
}

/**
 * Back to the newest rows, at the list's bottom end while the reader is up
 * it: a round button, or "New below" on the accent when rows came in since.
 */
@Composable
private fun JumpToLatest(unseen: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val label = stringResource(R.string.agents_jump_latest)
    val ground = if (unseen) scheme.primary else scheme.surfaceContainerHigh
    val ink = if (unseen) scheme.onPrimary else scheme.onSurface
    Row(
        modifier
            .shadow(4.dp, CircleShape)
            .clip(CircleShape)
            .background(ground)
            .clickable(role = Role.Button, onClickLabel = label, onClick = onClick)
            .semantics(mergeDescendants = true) { if (!unseen) contentDescription = label }
            .heightIn(min = 44.dp)
            .widthIn(min = 44.dp)
            .padding(horizontal = if (unseen) 14.dp else 0.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    ) {
        if (unseen) Text(stringResource(R.string.agents_new_below), style = MaterialTheme.typography.labelLarge, color = ink, maxLines = 1)
        Icon(G7Icons.chevronDown, contentDescription = null, tint = ink, modifier = Modifier.size(16.dp))
    }
}

/** A disclosure chevron: right when closed, turning down as its row opens. */
@Composable
internal fun Disclosure(open: Boolean, tint: Color) {
    val turn = animateFloatAsState(
        targetValue = if (open) 90f else 0f,
        animationSpec = if (LocalReducedMotion.current) snap() else G7Motion.move(TURN_MS),
        label = "Disclosure",
    )
    // Read in the layer, so a turn redraws the chevron without recomposing the row.
    Icon(G7Icons.chevronRight, contentDescription = null, tint = tint, modifier = Modifier.size(12.dp).graphicsLayer { rotationZ = turn.value })
}

private fun unitType(unit: RowUnit): String = when (unit) {
    is RowUnit.One -> kindName(unit.row.kind)
    is RowUnit.Plan -> "plan"
}

/** The last row an entry shows: a plan's last block, or the row itself. */
private fun lastRow(unit: RowUnit?): AgentRow? = when (unit) {
    is RowUnit.One -> unit.row
    is RowUnit.Plan -> unit.blocks.lastOrNull() ?: unit.head
    null -> null
}

/** A row kind's name, its list content type. */
private fun kindName(kind: AgentRowKind): String = when (kind) {
    is AgentRowKind.User -> "user"
    is AgentRowKind.Block -> "block"
    is AgentRowKind.Tool -> "tool"
    is AgentRowKind.Detail -> "detail"
    is AgentRowKind.Group -> "group"
    is AgentRowKind.Thought -> "thought"
    is AgentRowKind.Fold -> "fold"
    is AgentRowKind.Changes -> "changes"
    is AgentRowKind.ChangesNote -> "changes_note"
    is AgentRowKind.Mark -> "mark"
    is AgentRowKind.Notice -> "notice"
    is AgentRowKind.Live -> "live"
    is AgentRowKind.Plan -> "plan"
    is AgentRowKind.Question -> "question"
}

/**
 * Space above a row: a mark and a step's detail sit under their step, list items
 * close together, a message's blocks a little apart, everything else 12 dp.
 */
private fun topGap(prev: AgentRow?, row: AgentRow): Dp {
    if (prev == null) return 0.dp
    val kind = row.kind
    val prevKind = prev.kind
    return when {
        kind is AgentRowKind.Mark -> 0.dp
        kind is AgentRowKind.Detail -> 2.dp
        row.depth > 0u && prev.depth > 0u -> 2.dp
        kind is AgentRowKind.Block && prevKind is AgentRowKind.Block && prev.itemId == row.itemId ->
            if (kind.block.kind is AgentBlockKind.ListItem && prevKind.block.kind is AgentBlockKind.ListItem) 3.dp else 10.dp
        else -> 12.dp
    }
}

/** A row moved in by its depth, with one hairline per level: the only nesting mark. */
@Composable
private fun NestedRow(depth: Int, gap: Dp, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val line = MaterialTheme.colorScheme.outlineVariant
    val levels = depth.coerceIn(0, 8)
    Box(
        modifier
            .fillMaxWidth()
            .then(
                if (levels > 0) {
                    Modifier.drawBehind {
                        val stroke = 1.dp.toPx()
                        for (level in 0 until levels) {
                            val x = (GUTTER / 2).toPx() + level * NEST.toPx()
                            drawLine(line, Offset(x, 0f), Offset(x, size.height), stroke)
                        }
                    }
                } else {
                    Modifier
                },
            )
            .padding(start = NEST * levels, top = gap),
    ) {
        content()
    }
}

/** A row lit for a moment: the message a search hit opened the thread at. */
@Composable
private fun Lit(lit: Boolean, content: @Composable () -> Unit) {
    if (!lit) {
        content()
        return
    }
    val tint = MaterialTheme.colorScheme.primary.copy(alpha = 0.14f)
    Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(tint)) { content() }
}

@Composable
private fun AgentRowView(row: AgentRow, context: RowsContext, actions: RowActions) {
    when (val kind = row.kind) {
        is AgentRowKind.User -> UserRow(row, kind, context.items[row.itemId], context.thumbs, actions)
        is AgentRowKind.Block -> BlockRow(row, kind, context.items[row.itemId], actions)
        is AgentRowKind.Tool -> ToolRow(row, kind, context.items[row.itemId], actions)
        is AgentRowKind.Detail -> DetailRow(row, kind, context, actions)
        is AgentRowKind.Group -> GroupRow(row, kind, actions)
        is AgentRowKind.Thought -> ThoughtRow(row, kind, actions)
        is AgentRowKind.Fold -> FoldRow(row, kind, actions)
        is AgentRowKind.Changes -> ChangesRow(row, kind, actions)
        is AgentRowKind.ChangesNote -> ChangesNoteRow(kind)
        is AgentRowKind.Mark -> MarkRow(kind, actions, context)
        is AgentRowKind.Notice -> NoticeRow(kind, context, actions)
        is AgentRowKind.Live -> LiveRow(kind)
        // A plan's rows are drawn as one card (AgentRowsList); one on its own is its header.
        is AgentRowKind.Plan -> PlanCard(RowUnit.Plan(row, kind, emptyList()), context, actions)
        is AgentRowKind.Question -> QuestionRow(row, kind, actions)
    }
}

// ---- Your messages ----

@Composable
private fun UserRow(row: AgentRow, kind: AgentRowKind.User, item: AgentItem?, thumbs: ImageThumbs?, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(start = 48.dp), horizontalAlignment = Alignment.End) {
        val steered = when (kind.via) {
            AgentVia.STEER -> true
            AgentVia.QUEUE, null -> false
        }
        if (steered) {
            Text(
                stringResource(R.string.agents_sent_while_working),
                style = MaterialTheme.typography.labelMedium,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        val images = item?.let { AgentControlFfi.imageIds(it) }.orEmpty()
        if (images.isNotEmpty() && thumbs != null) {
            Row(Modifier.padding(bottom = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (id in images) {
                    ThumbImage(thumbs, id, Modifier.size(64.dp).clip(RoundedCornerShape(8.dp)).background(scheme.surfaceContainerHigh))
                }
            }
        }
        if (kind.denyOf) {
            // The wire doesn't say which device sent it, so it's said without a name.
            Text(
                stringResource(R.string.agents_you_denied_said),
                style = MaterialTheme.typography.labelMedium,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        if (kind.text.isNotEmpty() || images.isEmpty()) {
            // Long-press: Copy, and what may be done from here (board 20).
            Text(
                kind.text,
                style = MaterialTheme.typography.bodyLarge,
                modifier = Modifier
                    .clip(RoundedCornerShape(12.dp))
                    .background(scheme.surfaceContainerHigh)
                    .combinedClickable(role = Role.Button, onClick = {}, onLongClick = { actions.messageActions(row) })
                    .padding(horizontal = 14.dp, vertical = 10.dp),
            )
        }
        if (item?.truncated == true) {
            Text(
                stringResource(R.string.agents_truncated),
                style = MaterialTheme.typography.labelSmall,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
    }
}

/** The list's key for the Earlier row. */
private const val EARLIER_KEY = "earlier"
