// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentChangesNote
import app.g7link.core.AgentCheckpointWhy
import app.g7link.core.AgentLiveLabel
import app.g7link.core.AgentMarkKind
import app.g7link.core.AgentQuestionState
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind

/** A run of finished steps in one line: what they did, the first clause's glyph, red when one failed. */
@Composable
internal fun GroupRow(row: AgentRow, kind: AgentRowKind.Group, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val resources = LocalResources.current
    val text = remember(kind.summary, resources) { summaryText(resources, kind.summary) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 34.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(role = Role.Button) { actions.toggle(row.key) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Inside a collapsed group the glyph stays muted; red when one of its steps failed (§2.6).
        Gutter(open = kind.open, icon = classIcon(kind.summary.first.toolClass), tint = if (kind.failed) agentPalette().toolStatusFailed else scheme.onSurfaceVariant)
        Text(text, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What the agent thought: its first line, or "Thought" when it showed none. */
@Composable
internal fun ThoughtRow(row: AgentRow, kind: AgentRowKind.Thought, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val count = kind.count.toInt()
    val text = when {
        kind.preview.isNotBlank() -> kind.preview
        count > 1 -> pluralStringResource(R.plurals.agents_thought_times, count, count)
        else -> stringResource(R.string.agents_thought)
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 34.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(enabled = kind.hasText, role = Role.Button) { actions.toggle(row.key) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Gutter(open = if (kind.hasText) kind.open else null, icon = G7Icons.lightbulb, tint = scheme.onSurfaceVariant)
        Text(text, style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** A finished turn's fold: "Worked for 2m 14s" and a hairline to the edge. */
@Composable
internal fun FoldRow(row: AgentRow, kind: AgentRowKind.Fold, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val resources = LocalResources.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 36.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(role = Role.Button) { actions.toggle(row.key) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(GUTTER), contentAlignment = Alignment.Center) {
            Disclosure(kind.open, scheme.onSurfaceVariant)
        }
        Text(
            stringResource(R.string.agents_worked, durationText(resources, kind.workedMs)),
            style = MaterialTheme.typography.labelLarge,
            color = scheme.onSurfaceVariant,
            maxLines = 1,
            modifier = Modifier.padding(start = 4.dp),
        )
        Box(Modifier.weight(1f).padding(start = 10.dp).height(1.dp).background(scheme.outlineVariant))
    }
}

/**
 * The files a turn changed, each with its counts. Recorded by a restore point,
 * it opens the turn's diff (a file, at that file); else a file opens the
 * turn's edits to it below.
 */
@Composable
internal fun ChangesRow(row: AgentRow, kind: AgentRowKind.Changes, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val fonts = LocalAppFonts.current
    val total = kind.files.size + kind.more.toInt()
    val recorded = kind.recorded
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(scheme.surfaceContainer)
            .padding(4.dp),
    ) {
        val opensDiff = stringResource(R.string.agents_changes_open)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(40.dp)
                .clip(RoundedCornerShape(6.dp))
                .then(
                    if (recorded) {
                        Modifier.clickable(role = Role.Button, onClickLabel = opensDiff) { actions.openChanges(row.turn, null) }
                    } else {
                        Modifier
                    },
                )
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Icon(G7Icons.edit, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(14.dp))
            Text(pluralStringResource(R.plurals.agents_files_changed, total, total), style = MaterialTheme.typography.labelLarge)
            Counts(kind.adds.toLong(), kind.dels.toLong())
            if (recorded) {
                Spacer(Modifier.weight(1f))
                Icon(G7Icons.chevronRight, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(12.dp))
            }
        }
        kind.files.forEachIndexed { index, file ->
            val (dir, name) = AgentText.splitPath(file.path)
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(40.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(if (file.open && !recorded) scheme.surfaceContainerHigh else Color.Transparent)
                    .clickable(role = Role.Button) {
                        if (recorded) actions.openChanges(row.turn, file.path) else actions.toggle("${row.key}:$index")
                    }
                    .padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (!recorded) {
                    Disclosure(file.open, scheme.onSurfaceVariant)
                }
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(color = scheme.onSurfaceVariant)) { append(dir) }
                        append(name)
                    },
                    style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.5.sp),
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.weight(1f),
                )
                Counts(file.adds.toLong(), file.dels.toLong())
            }
        }
    }
}

/**
 * A request's state under its step: "Waiting for you" in amber (tapping brings
 * the request up), or how it ended; a step the agent's own reviewer approved
 * says so ("Approved by Codex's reviewer").
 */
@Composable
internal fun MarkRow(kind: AgentRowKind.Mark, actions: RowActions, context: RowsContext) {
    val scheme = MaterialTheme.colorScheme
    val needsYou = agentPalette().statusNeedsYou
    val by = kind.by.takeIf { it.isNotBlank() }
    val (icon, text) = when (kind.kind) {
        AgentMarkKind.WAITING, AgentMarkKind.HELD -> G7Icons.history to stringResource(R.string.agents_mark_waiting)
        AgentMarkKind.ALLOWED -> G7Icons.check to (by?.let { stringResource(R.string.agents_answered_allowed_on, it) } ?: stringResource(R.string.agents_answered_allowed))
        AgentMarkKind.DENIED -> G7Icons.close to (by?.let { stringResource(R.string.agents_answered_denied_on, it) } ?: stringResource(R.string.agents_answered_denied))
        AgentMarkKind.RULE -> G7Icons.shield to stringResource(R.string.agents_mark_rule)
        AgentMarkKind.REVIEWED -> G7Icons.sparkles to stringResource(R.string.agents_mark_reviewed, reviewerOf(context))
        AgentMarkKind.EXPIRED -> G7Icons.history to stringResource(R.string.agents_mark_expired)
        AgentMarkKind.CANCELLED -> G7Icons.close to stringResource(R.string.agents_mark_cancelled)
    }
    val waiting = kind.kind == AgentMarkKind.WAITING || kind.kind == AgentMarkKind.HELD
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 28.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(enabled = waiting, role = Role.Button, onClick = actions.mark)
            .padding(start = LABEL_X),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(icon, contentDescription = null, tint = if (waiting) needsYou else scheme.onSurfaceVariant, modifier = Modifier.size(13.dp))
        Text(
            text,
            style = MaterialTheme.typography.labelMedium.copy(fontWeight = if (waiting) FontWeight.SemiBold else FontWeight.Normal),
            color = if (waiting) needsYou else scheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Whose reviewer approved a step: the agent's name, else its id as a name. */
internal fun reviewerOf(context: RowsContext): String =
    context.agentName.ifBlank { context.thread?.agent?.replaceFirstChar { it.uppercaseChar() }.orEmpty() }

/**
 * A question at its place in the thread: "Asked you 2 questions", then how it
 * ended ("You answered", "Answered on Pixel 8 Pro", "Not answered"); "Waiting
 * for you" while it waits (tapping brings the dock up). It opens to what was
 * asked and answered when the item has that (never for a secret one).
 */
@Composable
internal fun QuestionRow(row: AgentRow, kind: AgentRowKind.Question, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val count = kind.count.toInt().coerceAtLeast(1)
    val asked = pluralStringResource(R.plurals.agents_question_asked, count, count)
    val by = kind.by.takeIf { it.isNotBlank() }
    val ended = when (kind.state) {
        AgentQuestionState.ASKED -> null
        AgentQuestionState.ANSWERED -> by?.let { stringResource(R.string.agents_question_answered_on, it) } ?: stringResource(R.string.agents_question_you_answered)
        AgentQuestionState.DISMISSED, AgentQuestionState.EXPIRED -> stringResource(R.string.agents_question_not_answered)
    }
    val needsYou = agentPalette().statusNeedsYou
    val waiting = kind.state == AgentQuestionState.ASKED
    Column(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 34.dp)
                .clip(RoundedCornerShape(6.dp))
                .clickable(enabled = kind.hasText, role = Role.Button) { actions.toggle(row.key) },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Gutter(open = if (kind.hasText) kind.open else null, icon = G7Icons.help, tint = scheme.onSurfaceVariant)
            Text(
                if (ended != null) "$asked · $ended" else asked,
                style = MaterialTheme.typography.bodyMedium,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (waiting) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 28.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .clickable(role = Role.Button, onClick = actions.mark)
                    .padding(start = LABEL_X),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(G7Icons.history, contentDescription = null, tint = needsYou, modifier = Modifier.size(13.dp))
                Text(
                    stringResource(R.string.agents_mark_waiting),
                    style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
                    color = needsYou,
                    maxLines = 1,
                )
            }
        }
    }
}

/**
 * One line in place of, or under, a turn's Changes (contract §U9.4):
 * "Recording changes…", not recorded and why, no longer kept, or files too
 * large to record.
 */
@Composable
internal fun ChangesNoteRow(kind: AgentRowKind.ChangesNote) {
    val scheme = MaterialTheme.colorScheme
    val text = when (kind.note) {
        AgentChangesNote.RECORDING -> stringResource(R.string.agents_changes_recording)
        AgentChangesNote.MISSING -> kind.why?.let { stringResource(R.string.agents_changes_missing_why, checkpointWhy(it)) }
            ?: stringResource(R.string.agents_changes_missing)
        AgentChangesNote.EXPIRED -> stringResource(R.string.agents_changes_expired)
        AgentChangesNote.UNRECORDED -> {
            val count = kind.count.toInt().coerceAtLeast(1)
            pluralStringResource(R.plurals.agents_changes_unrecorded, count, count)
        }
    }
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 32.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(Modifier.width(GUTTER + 4.dp), contentAlignment = Alignment.CenterEnd) {
            Icon(G7Icons.edit, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(14.dp))
        }
        Text(text, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
    }
}

/** Why a turn's restore point is missing, in one sentence. */
@Composable
internal fun checkpointWhy(why: AgentCheckpointWhy): String = stringResource(
    when (why) {
        AgentCheckpointWhy.BUSY -> R.string.agents_why_busy
        AgentCheckpointWhy.SLOW -> R.string.agents_why_slow
        AgentCheckpointWhy.LARGE -> R.string.agents_why_large
        AgentCheckpointWhy.REFUSED -> R.string.agents_why_refused
        AgentCheckpointWhy.OFF -> R.string.agents_why_off
        AgentCheckpointWhy.BEFORE -> R.string.agents_why_before
    },
)

/**
 * A line the PC wrote. A rewind's ("Rewound to here") carries Undo while the
 * thread can still be put back; one that put files back is undone on the PC
 * ("Undo it on %1.", the button off).
 */
@Composable
internal fun NoticeRow(kind: AgentRowKind.Notice, context: RowsContext, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val undo = UndoOffer.shown(kind.notice, context.thread, context.nowMs)
    if (undo == UndoOffer.Shown.NONE) {
        Text(
            kind.text,
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp),
        )
        return
    }
    Column(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth().heightIn(min = 40.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.width(GUTTER + 4.dp), contentAlignment = Alignment.CenterEnd) {
                Icon(G7Icons.history, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(14.dp))
            }
            Text(kind.text, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant, modifier = Modifier.weight(1f))
            if (context.undoing) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            } else {
                G7RowAction(
                    label = stringResource(R.string.agents_undo),
                    onClick = actions.undo,
                    enabled = undo == UndoOffer.Shown.ON,
                )
            }
        }
        if (undo == UndoOffer.Shown.ON_PC) {
            Text(
                stringResource(R.string.agents_undo_on_pc, context.pcName),
                style = MaterialTheme.typography.labelMedium,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(start = GUTTER + 12.dp),
            )
        }
    }
}

/** The working line, last: "Thinking" in the light band, how long, and the thought so far when there is one. */
@Composable
internal fun LiveRow(kind: AgentRowKind.Live) {
    val scheme = MaterialTheme.colorScheme
    val word = when (kind.label) {
        AgentLiveLabel.STARTING -> stringResource(R.string.agents_live_starting)
        AgentLiveLabel.THINKING -> stringResource(R.string.agents_step_thinking)
    }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 34.dp), verticalAlignment = Alignment.CenterVertically) {
            Gutter(open = null, icon = G7Icons.lightbulb, tint = scheme.onSurfaceVariant)
            BandText(AnnotatedString(word), MaterialTheme.typography.bodyMedium, scheme.onSurfaceVariant, Modifier.weight(1f))
            if (kind.sinceMs > 0L) {
                ElapsedText(kind.sinceMs, style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
            }
        }
        if (kind.thought.isNotBlank()) {
            Text(
                kind.thought,
                style = MaterialTheme.typography.bodySmall.copy(lineHeight = 18.sp),
                color = scheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = LABEL_X, bottom = 2.dp),
            )
        }
    }
}

/**
 * Muted text with the light band: a brighter sweep through it every 2.2 s, in
 * 30 steps, drawn without composing again. Still when reduced motion is on and
 * while the screen isn't in front.
 */
@Composable
internal fun BandText(text: AnnotatedString, style: TextStyle, color: Color, modifier: Modifier = Modifier) {
    val reduced = LocalReducedMotion.current
    val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    val moving = !reduced && lifecycle.isAtLeast(Lifecycle.State.RESUMED)
    val shine = MaterialTheme.colorScheme.onSurface
    val textModifier = if (moving) {
        val transition = rememberInfiniteTransition(label = "AgentBand")
        val phase = transition.animateFloat(
            initialValue = 0f,
            targetValue = 1f,
            animationSpec = infiniteRepeatable(tween(BAND_MS, easing = LinearEasing)),
            label = "AgentBandPhase",
        )
        Modifier
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithContent {
                drawContent()
                val step = kotlin.math.floor(phase.value * BAND_STEPS) / BAND_STEPS
                val half = size.width * 0.18f + 24.dp.toPx()
                val center = -half + (size.width + 2f * half) * step
                drawRect(
                    brush = Brush.horizontalGradient(listOf(Color.Transparent, shine, Color.Transparent), startX = center - half, endX = center + half),
                    blendMode = BlendMode.SrcAtop,
                )
            }
    } else {
        Modifier
    }
    Text(text, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = modifier.then(textModifier))
}

private const val BAND_MS = 2_200
private const val BAND_STEPS = 30f
