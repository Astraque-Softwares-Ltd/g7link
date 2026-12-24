// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7PrimaryButton
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentContinueBlock
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionSource
import app.g7link.core.AgentSessionState

/** What the reply box and its lines do. */
internal class ReplyActions(
    val text: (String) -> Unit,
    val focus: (Boolean) -> Unit,
    val send: () -> Unit,
    val dismiss: () -> Unit,
    val why: () -> Unit,
    val cancelWait: () -> Unit,
)

/** "Move to G7" in the footer: where it stands, the PC's last line about it, and what its action and the line's close do. */
internal class MoveUi(val show: MoveShow, val note: MoveNote?, val move: () -> Unit, val dismiss: () -> Unit)

/**
 * Under the transcript, by state: where it waits for you (answered on the PC),
 * what it does now, or how to continue it here (and why not yet). One
 * component for every state, so a reply box can join it in one place
 * ("Reply on the PC", plans/reply-on-pc.md): with the box, "Working · 12 min"
 * is one line above it and an idle session needs no card; without it, the
 * quiet line says why when the PC can't take replies for it.
 */
@Composable
internal fun SessionFooter(
    session: AgentSession,
    agents: AgentsState,
    agentName: String,
    pcName: String,
    now: Long,
    running: app.g7link.core.AgentItem?,
    continuing: Boolean,
    onContinue: () -> Unit,
    reply: ReplyFooter,
    draft: String,
    onReply: ReplyActions,
    move: MoveUi,
) {
    val scheme = MaterialTheme.colorScheme
    val tints = g7Tints()
    val box = reply as? ReplyFooter.Box
    val card = Modifier
        .fillMaxWidth()
        .padding(horizontal = 12.dp, vertical = 8.dp)
        .clip(RoundedCornerShape(12.dp))
        .background(scheme.surfaceContainer)
        .padding(14.dp)
    Column(Modifier.fillMaxWidth()) {
        when {
            AgentsModel.needsYouExactly(session) -> Column(card, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(G7Icons.clock, contentDescription = null, tint = tints.amber, modifier = Modifier.size(18.dp))
                    Text(
                        when (session.source) {
                            AgentSessionSource.TERMINAL -> stringResource(R.string.agents_session_waiting_terminal, agentName)
                            AgentSessionSource.DESKTOP_APP -> stringResource(R.string.agents_session_waiting_app, agentName)
                            AgentSessionSource.OTHER -> stringResource(R.string.agents_session_waiting_other, agentName, pcName)
                        },
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.weight(1f),
                    )
                }
                RunningCommand(running = running, folder = session.folder)
                val asked = session.sinceMs?.takeIf { it > 0L }?.let { stringResource(R.string.agents_ask_when, relativeTime(it, now)) }
                Text(
                    listOfNotNull(asked, stringResource(R.string.agents_session_answer_on, pcName)).joinToString(" "),
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
            AgentsModel.mayNeedYou(session) -> Column(card, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(G7Icons.clock, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                    Text(mayWait(session, agentName, pcName), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                }
                RunningCommand(running = running, folder = session.folder)
            }
            // With the box: "Working · 12 min" as one line above it (§6.1).
            session.state == AgentSessionState.WORKING && box != null -> Row(
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                SessionStatusMark(needsYou = false, mayNeedYou = false, working = true)
                NowLine(step = session.step, sinceMs = session.sinceMs, modifier = Modifier.weight(1f))
            }
            session.state == AgentSessionState.WORKING -> Column(card, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    SessionStatusMark(needsYou = false, mayNeedYou = false, working = true)
                    Text(
                        session.step?.takeIf { it.isNotBlank() }?.let { stringResource(R.string.agents_step_now, it) }
                            ?: stringResource(R.string.agents_state_working),
                        style = MaterialTheme.typography.titleSmall,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    val since = session.sinceMs
                    if (since != null && since > 0L) {
                        ElapsedText(since, style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
                    }
                }
                RunningCommand(running = running, folder = session.folder)
            }
            // Idle and open where it runs: the box is how to answer it (and Move to G7 sits beside its target), so no card.
            box != null -> Unit
            else -> ContinueCard(
                session = session,
                agents = agents,
                agentName = agentName,
                pcName = pcName,
                now = now,
                continuing = continuing,
                onContinue = onContinue,
                move = move,
                modifier = card,
            )
        }
        move.note?.let { note ->
            MoveNoteLine(
                note = note,
                session = session,
                agentName = agentName,
                pcName = pcName,
                onDismiss = if (note.sticky) move.dismiss else null,
                modifier = Modifier.padding(start = 14.dp, end = 12.dp, bottom = 4.dp),
            )
        }
        when (reply) {
            ReplyFooter.None -> Unit
            is ReplyFooter.Cant -> CantReplyLine(reply, agentName = agentName, pcName = pcName, onWhy = onReply.why, onDismiss = onReply.dismiss)
            is ReplyFooter.Box -> ReplyBox(reply, draft = draft, agentName = agentName, pcName = pcName, actions = onReply, move = move)
        }
    }
}

/**
 * The reply box (§6.1): above it the target line ("Terminal · Claude ·
 * g7linux", a tap tells what happens), "Typing on guchu…" while it goes, or
 * the lock while the PC is locked; then the thread's text field and send
 * button, without the model, mode, image, `@` or `/` controls; under it the
 * PC's line for the last answer. "Move to G7" ends the target row while the
 * PC can move the session, also while it is locked (it ends the agent with a
 * signal, nothing is typed); while a move goes the field is read only.
 */
@Composable
private fun ReplyBox(box: ReplyFooter.Box, draft: String, agentName: String, pcName: String, actions: ReplyActions, move: MoveUi) {
    val scheme = MaterialTheme.colorScheme
    var whole by remember { mutableStateOf(false) }
    val moving = move.show == MoveShow.CLOSING || move.show == MoveShow.CLOSED
    val moveAction: (@Composable () -> Unit)? = if (move.show == MoveShow.OFFER && !box.sending) {
        { G7RowAction(label = stringResource(R.string.agents_move), onClick = move.move) }
    } else {
        null
    }
    Column(Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 6.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        val muted = scheme.onSurfaceVariant
        when {
            // Cancel ends only the waiting: a try already on its way is still read.
            box.waiting -> ReplyTargetRow(G7Icons.clock, stringResource(R.string.agents_pc_reply_waiting, pcName), muted) {
                G7RowAction(label = stringResource(R.string.action_cancel), onClick = actions.cancelWait)
            }
            box.sending -> ReplyTargetRow(G7Icons.keyboard, stringResource(R.string.agents_pc_reply_typing, pcName), muted)
            moving -> MoveProgressRow(moveProgressText(move.show, agentName, pcName))
            box.locked -> ReplyTargetRow(G7Icons.lock, stringResource(R.string.agents_pc_reply_unlock, pcName), scheme.onSurface, moveAction)
            else -> {
                val target = box.target
                if (target != null) {
                    val details = stringResource(R.string.agents_pc_reply_where, pcName)
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(6.dp))
                            .clickable(role = Role.Button, onClickLabel = details) { whole = !whole },
                    ) {
                        ReplyTargetRow(if (target.inApp) G7Icons.window else G7Icons.terminal, target.line, muted, moveAction)
                        if (whole) Text(details, style = MaterialTheme.typography.bodySmall, color = muted, modifier = Modifier.padding(start = 4.dp, bottom = 2.dp))
                    }
                } else if (moveAction != null) {
                    ReplyTargetRow(G7Icons.terminal, stringResource(R.string.agents_session_started_terminal, pcName), muted, moveAction)
                }
            }
        }
        if (box.tooLong) {
            Text(stringResource(R.string.agents_too_long), style = MaterialTheme.typography.bodySmall, color = scheme.error, modifier = Modifier.padding(start = 4.dp))
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(scheme.surfaceContainer)
                .padding(end = 8.dp)
                .dimmed(box.locked || moving),
            verticalAlignment = Alignment.Bottom,
        ) {
            AgentTextField(
                value = draft,
                onValueChange = actions.text,
                hint = stringResource(R.string.agents_pc_reply_hint, pcName),
                enabled = !box.locked && !box.sending && !moving,
                maxLines = 5,
                background = Color.Transparent,
                onFocus = actions.focus,
                modifier = Modifier.weight(1f),
            )
            Box(Modifier.padding(bottom = 4.dp)) {
                if (box.sending) {
                    Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    }
                } else {
                    val canSend = box.canSend && !moving
                    G7IconButton(
                        icon = G7Icons.cornerDownLeft,
                        contentDescription = stringResource(R.string.agents_send),
                        onClick = actions.send,
                        enabled = canSend,
                        filled = true,
                        tint = if (canSend) scheme.primary else scheme.onSurfaceVariant,
                    )
                }
            }
        }
        box.note?.let { note ->
            ReplyNoteLine(
                note = note,
                agentName = agentName,
                pcName = pcName,
                onRetry = if (box.canRetry && !moving) actions.send else null,
                onDismiss = if (box.canDismiss) actions.dismiss else null,
            )
        }
    }
}

/** "Closing Claude on guchu…" or "Closed on guchu. Continuing here…", with a small spinner, where the target line was. */
@Composable
private fun MoveProgressRow(text: String) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.5.dp)
        Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun moveProgressText(show: MoveShow, agentName: String, pcName: String): String =
    if (show == MoveShow.CLOSED) stringResource(R.string.agents_move_closed, pcName) else stringResource(R.string.agents_move_closing, agentName, pcName)

/** The PC's line for the last move: neutral for "try later", amber for what to do on the PC; a close for a sticky one. */
@Composable
private fun MoveNoteLine(note: MoveNote, session: AgentSession, agentName: String, pcName: String, onDismiss: (() -> Unit)?, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (note.amber) AgentGlyphs.warning else G7Icons.info,
            contentDescription = null,
            tint = if (note.amber) g7Tints().amber else scheme.onSurfaceVariant,
            modifier = Modifier.size(15.dp),
        )
        Text(
            moveNoteText(note, session, agentName, pcName),
            style = MaterialTheme.typography.bodySmall,
            color = if (note.amber) scheme.onSurface else scheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        if (onDismiss != null) {
            G7IconButton(icon = G7Icons.close, contentDescription = stringResource(R.string.action_dismiss), onClick = onDismiss, tint = scheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun moveNoteText(note: MoveNote, session: AgentSession, agentName: String, pcName: String): String = when (note) {
    MoveNote.BUSY -> stringResource(R.string.agents_move_busy, agentName)
    MoveNote.NEEDS_YOU -> stringResource(R.string.agents_pc_reply_needs_you, pcName)
    MoveNote.RATE -> stringResource(R.string.agents_move_rate)
    MoveNote.FOLDER -> stringResource(R.string.agents_session_add_folder, session.folder, pcName)
    MoveNote.AGENT -> stringResource(R.string.agents_session_agent_unavailable, agentName, pcName)
    MoveNote.CANT -> stringResource(R.string.agents_move_cant)
    MoveNote.OPEN -> stringResource(R.string.agents_move_open, agentName, pcName)
    MoveNote.NOT_KNOWN -> stringResource(R.string.agents_move_not_known)
    MoveNote.FAILED -> stringResource(R.string.agents_move_failed)
    MoveNote.UNREACHABLE -> stringResource(R.string.agents_unreachable_title, pcName)
}

/** The line above the box; [action] at its end ("Cancel" while a reply waits). */
@Composable
private fun ReplyTargetRow(icon: ImageVector, text: String, color: Color, action: @Composable (() -> Unit)? = null) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(14.dp))
        Text(
            text,
            style = MaterialTheme.typography.labelMedium,
            color = color,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = if (action != null) Modifier.weight(1f) else Modifier,
        )
        action?.invoke()
    }
}

/** The PC's line for the last answer: neutral for "try later", amber for what to do on the PC; Retry or a close where they apply. */
@Composable
private fun ReplyNoteLine(note: ReplyNote, agentName: String, pcName: String, onRetry: (() -> Unit)?, onDismiss: (() -> Unit)?) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 4.dp, top = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (note.amber) AgentGlyphs.warning else G7Icons.info,
            contentDescription = null,
            tint = if (note.amber) g7Tints().amber else scheme.onSurfaceVariant,
            modifier = Modifier.size(15.dp),
        )
        Text(
            replyNoteText(note, agentName, pcName),
            style = MaterialTheme.typography.bodySmall,
            color = if (note.amber) scheme.onSurface else scheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        if (onRetry != null) G7RowAction(label = stringResource(R.string.agents_try_again), onClick = onRetry)
        if (onDismiss != null) {
            G7IconButton(icon = G7Icons.close, contentDescription = stringResource(R.string.action_dismiss), onClick = onDismiss, tint = scheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun replyNoteText(note: ReplyNote, agentName: String, pcName: String): String = when (note) {
    ReplyNote.IN_USE -> stringResource(R.string.agents_pc_reply_in_use, pcName)
    ReplyNote.GAVE_UP -> stringResource(R.string.agents_pc_reply_gave_up, pcName)
    ReplyNote.BUSY -> stringResource(R.string.agents_pc_reply_busy, agentName)
    ReplyNote.RATE -> stringResource(R.string.agents_pc_reply_rate)
    ReplyNote.NEEDS_YOU -> stringResource(R.string.agents_pc_reply_needs_you, pcName)
    ReplyNote.TAB -> stringResource(R.string.agents_pc_reply_tab, pcName)
    ReplyNote.UNPROVEN -> stringResource(R.string.agents_pc_reply_unproven)
    ReplyNote.AMBIGUOUS -> stringResource(R.string.agents_pc_reply_ambiguous)
    ReplyNote.CLIPBOARD -> stringResource(R.string.agents_pc_reply_clipboard, pcName)
    ReplyNote.TEXT -> stringResource(R.string.agents_pc_reply_text, agentName)
    ReplyNote.FOCUS -> stringResource(R.string.agents_pc_reply_focus)
    ReplyNote.INTERRUPTED -> stringResource(R.string.agents_pc_reply_interrupted, pcName)
    ReplyNote.NOT_KNOWN -> stringResource(R.string.agents_pc_reply_not_known)
    ReplyNote.FAILED -> stringResource(R.string.agents_pc_reply_failed)
    ReplyNote.UNREACHABLE -> stringResource(R.string.agents_unreachable_title, pcName)
}

/** No box (§6.4): one quiet line, "Why?" opening the reason; a line still owed for an earlier reply under it. */
@Composable
private fun CantReplyLine(cant: ReplyFooter.Cant, agentName: String, pcName: String, onWhy: () -> Unit, onDismiss: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, bottom = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(G7Icons.terminal, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(14.dp))
            Text(
                stringResource(R.string.agents_pc_reply_cant),
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.weight(1f, fill = false),
            )
            Text(
                stringResource(R.string.agents_pc_reply_why),
                style = MaterialTheme.typography.labelLarge,
                color = scheme.primary,
                modifier = Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .clickable(role = Role.Button, onClick = onWhy)
                    .padding(horizontal = 8.dp, vertical = 10.dp),
            )
        }
        cant.note?.let { note ->
            ReplyNoteLine(note, agentName = agentName, pcName = pcName, onRetry = null, onDismiss = if (note == ReplyNote.INTERRUPTED) onDismiss else null)
        }
    }
}

/**
 * A reply entered on the PC, at the end of the transcript until its own row
 * arrives (§6.3): the text, and "Entered on guchu", or "Waiting for Claude
 * to pick it up" while the session works.
 */
@Composable
internal fun PendingReplyRow(row: PendingRow, agentName: String, pcName: String) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(start = 48.dp, top = 10.dp), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            row.text,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 12,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .clip(RoundedCornerShape(12.dp))
                .border(1.dp, scheme.outline, RoundedCornerShape(12.dp))
                .background(scheme.surfaceContainer)
                .padding(horizontal = 14.dp, vertical = 10.dp),
        )
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(if (row.waiting) G7Icons.history else G7Icons.check, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(13.dp))
            Text(
                if (row.waiting) stringResource(R.string.agents_pc_reply_picking_up, agentName) else stringResource(R.string.agents_pc_reply_entered, pcName),
                style = MaterialTheme.typography.labelMedium,
                color = scheme.onSurfaceVariant,
            )
        }
    }
}

/** The command or change a session runs now, with its folder's name. */
@Composable
private fun RunningCommand(running: app.g7link.core.AgentItem?, folder: String) {
    val detail = running?.tool?.detail?.takeIf { it.isNotBlank() } ?: return
    val scheme = MaterialTheme.colorScheme
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(scheme.surface)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (folder.isNotBlank()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(G7Icons.folder, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(14.dp))
                Text(folder, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1)
            }
        }
        Text(
            detail,
            style = MaterialTheme.typography.bodySmall.mono(LocalAppFonts.current),
            maxLines = 6,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * Idle or ended: Continue here when it can be (it becomes a thread on the PC,
 * started from this phone in the folder's last mode for the agent, else
 * asking first; nothing runs until something is sent), else why not: still
 * open where it runs, a folder that isn't an agent folder (added on the PC),
 * or the agent can't run there now.
 * Still open in a terminal on a PC that can move it: "Move to G7" instead of
 * the Continue here it can't do yet, then how the move goes.
 */
@Composable
private fun ContinueCard(
    session: AgentSession,
    agents: AgentsState,
    agentName: String,
    pcName: String,
    now: Long,
    continuing: Boolean,
    onContinue: () -> Unit,
    move: MoveUi,
    modifier: Modifier = Modifier,
) {
    val scheme = MaterialTheme.colorScheme
    val blocked = session.blocked ?: if (session.canContinue) null else AgentContinueBlock.OPEN
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (session.state == AgentSessionState.ENDED) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Icon(G7Icons.stop, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                Text(
                    stringResource(R.string.agents_session_ended, relativeTime(session.sinceMs?.takeIf { it > 0L } ?: session.updatedMs, now)),
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
            }
        }
        val reason = when (blocked) {
            null -> null
            AgentContinueBlock.OPEN -> when (session.source) {
                AgentSessionSource.TERMINAL -> stringResource(R.string.agents_session_open_terminal)
                AgentSessionSource.DESKTOP_APP -> stringResource(R.string.agents_session_open_app, agentName)
                AgentSessionSource.OTHER -> stringResource(R.string.agents_session_open_other, pcName)
            }
            AgentContinueBlock.FOLDER -> stringResource(R.string.agents_session_add_folder, session.folder, pcName)
            AgentContinueBlock.AGENT -> {
                val info = agents.catalog?.agents?.firstOrNull { it.id == session.agent }
                val hint = info?.loginHint?.takeIf { it.isNotBlank() }
                if (info != null && info.installed && !info.signedIn && hint != null) {
                    stringResource(R.string.agents_login_failed, agentName, hint, pcName)
                } else {
                    stringResource(R.string.agents_session_agent_unavailable, agentName, pcName)
                }
            }
        }
        val moving = move.show == MoveShow.CLOSING || move.show == MoveShow.CLOSED
        Text(
            when (move.show) {
                MoveShow.CLOSING, MoveShow.CLOSED -> moveProgressText(move.show, agentName, pcName)
                MoveShow.OFFER -> stringResource(R.string.agents_move_body, pcName, agentName)
                MoveShow.HIDDEN -> reason ?: stringResource(R.string.agents_session_continue_body, pcName)
            },
            style = MaterialTheme.typography.bodyMedium,
            color = scheme.onSurfaceVariant,
        )
        if (continuing || moving) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
            }
        } else if (move.show == MoveShow.OFFER) {
            G7PrimaryButton(label = stringResource(R.string.agents_move), onClick = move.move)
        } else {
            G7PrimaryButton(
                label = stringResource(R.string.agents_session_continue),
                onClick = onContinue,
                enabled = blocked == null && session.canContinue,
            )
        }
    }
}
