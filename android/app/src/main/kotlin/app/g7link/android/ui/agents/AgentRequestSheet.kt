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
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentAskKind
import kotlinx.coroutines.delay

/** Diff rows the request sheet shows; a longer change is reviewed full-screen. */
private const val SHEET_DIFF_ROWS = 60

/** [AgentDock.settling] for what the dock of [threadId] shows; off again after [AgentDock.SETTLE_MS]. */
@Composable
internal fun rememberSettling(threadId: String, shown: String?): Boolean {
    var settled by remember(threadId) { mutableStateOf(shown) }
    LaunchedEffect(threadId, shown) {
        if (AgentDock.settling(settled, shown) || (settled != null && shown == null)) delay(AgentDock.SETTLE_MS)
        settled = shown
    }
    return AgentDock.settling(settled, shown)
}

/**
 * The request the thread waits on, as a sheet over the reply box (the phone
 * board, 4C): who wants what and "1 of 2", the agent's reason as its own words,
 * then the command with its folder or the change, scrolling between the title
 * and Deny and Allow, which stay in reach. Allow isn't offered for one the PC
 * cut; a held one shows with its buttons off. It never covers more than half
 * the thread and doesn't block scrolling it; its handle folds it to its first line.
 */
@Composable
internal fun RequestSheet(
    queue: AskQueue,
    agentName: String,
    folder: String,
    answering: Boolean,
    allowPrimary: Boolean,
    collapsed: Boolean,
    onToggle: () -> Unit,
    maxHeight: Dp,
    onAnswer: (Boolean) -> Unit,
    onReview: () -> Unit,
    /** A card in the beside view's Requests (contract §V9.1, board 10d): no handle, edged all round. */
    card: Boolean = false,
) {
    val scheme = MaterialTheme.colorScheme
    val tints = g7Tints()
    val fonts = LocalAppFonts.current
    val ask = queue.shown
    // A new request is a new sheet, scrolled to its top.
    key(ask.token) {
        val scroll = rememberScrollState()
        val doc = rememberDiff(if (ask.kind == AgentAskKind.EDIT) ask.diff else null)
        val body = remember(ask) { AgentsModel.askBody(ask) }
        val fitsHere = ask.kind != AgentAskKind.EDIT || ask.diff.isNullOrBlank() || (doc != null && !doc.more && diffRows(doc) <= SHEET_DIFF_ROWS)
        val shape = if (card) RoundedCornerShape(12.dp) else RoundedCornerShape(topStart = 12.dp, topEnd = 12.dp)
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = maxHeight)
                .clip(shape)
                .background(scheme.surfaceContainer)
                .then(if (card) Modifier.border(1.dp, scheme.outlineVariant, shape) else Modifier)
                .padding(start = 14.dp, end = 14.dp, top = if (card) 12.dp else 0.dp, bottom = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (!card) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(18.dp)
                        .clickable(role = Role.Button, onClick = onToggle),
                    contentAlignment = Alignment.BottomCenter,
                ) {
                    Box(Modifier.width(32.dp).height(4.dp).clip(RoundedCornerShape(2.dp)).background(scheme.outline))
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val (icon, title) = when (ask.kind) {
                    AgentAskKind.COMMAND -> G7Icons.terminal to R.string.agents_dock_wants_command
                    AgentAskKind.EDIT -> G7Icons.edit to R.string.agents_dock_wants_edit
                    AgentAskKind.OTHER -> G7Icons.help to R.string.agents_dock_wants_other
                }
                Icon(icon, contentDescription = null, tint = tints.amber, modifier = Modifier.size(16.dp))
                Text(
                    stringResource(title, agentName),
                    style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (queue.total > 1) {
                    Text(
                        stringResource(R.string.agents_dock_count, queue.position, queue.total),
                        style = MaterialTheme.typography.labelMedium,
                        color = scheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
            }
            if (!collapsed) {
                Column(
                    modifier = Modifier.weight(1f, fill = false).verticalScroll(scroll),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    ask.reason?.takeIf { it.isNotBlank() }?.let { AgentSays(agentName, it) }
                    when {
                        ask.kind == AgentAskKind.EDIT && doc != null -> Column(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(6.dp))
                                .background(scheme.surface)
                                .clickable(role = Role.Button, onClick = onReview)
                                .padding(vertical = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                                FolderLabel(listOfNotNull(folder.ifBlank { null }, ask.path?.takeIf { it.isNotBlank() }).joinToString(" · "), Modifier.weight(1f))
                                Counts(doc.adds.toLong(), doc.dels.toLong())
                            }
                            DiffView(doc, wrap = true, maxRows = SHEET_DIFF_ROWS)
                            if (!fitsHere) SmallTextButton(stringResource(R.string.agents_show_all), onClick = onReview)
                        }
                        body != null -> Column(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(6.dp))
                                .background(scheme.surface)
                                .padding(horizontal = 12.dp, vertical = 10.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            FolderLabel(folder)
                            Text(body, style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 13.sp, lineHeight = 19.5.sp))
                        }
                        else -> Text(ask.title, style = MaterialTheme.typography.bodyMedium)
                    }
                    if (ask.truncated) {
                        Text(stringResource(R.string.agents_ask_truncated), style = MaterialTheme.typography.bodySmall, color = tints.amber)
                    }
                }
                AnswerButtons(
                    queue = queue,
                    answering = answering,
                    allowPrimary = allowPrimary,
                    onAnswer = onAnswer,
                )
            }
        }
    }
}
