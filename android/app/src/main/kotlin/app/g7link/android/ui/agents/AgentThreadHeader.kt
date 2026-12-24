// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.core.AgentThread

/**
 * The header: Back, the title (one line), its state in words with the
 * agent and folder under it, the drawer of threads, and More (Share). Stop is
 * in the reply box.
 */
@Composable
internal fun ThreadHeader(
    thread: AgentThread?,
    status: ThreadStatus?,
    agentName: String,
    openOn: String?,
    onBack: () -> Unit,
    canShare: Boolean,
    onShare: () -> Unit,
    onDetails: () -> Unit,
    drawer: AgentsDrawerControl,
    /** "Continue on <PC>" (contract §V8.5): the PC's name, or null while it can't be offered. */
    continueOn: String? = null,
    onContinue: () -> Unit = {},
    /** Scripts (phase 6 §X5.2): shown once the folder has any or the thread has runs. */
    onScripts: (() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    var menu by remember { mutableStateOf(false) }
    Column {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 4.dp, bottom = 6.dp),
            verticalAlignment = Alignment.Top,
        ) {
            G7IconButton(icon = G7Icons.back, contentDescription = stringResource(R.string.action_back), onClick = onBack)
            Column(Modifier.weight(1f).padding(start = 4.dp, top = 8.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                // Two rows (owner's feedback, 2026-11-21): the title on one line, the state line under it.
                Text(
                    thread?.title.orEmpty(),
                    style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (thread != null && status != null) ThreadMeta(status, agentName, thread.folder, openOn)
            }
            AgentsDrawerButton(drawer)
            Box {
                G7IconButton(
                    icon = AgentGlyphs.more,
                    contentDescription = stringResource(R.string.agents_more),
                    onClick = { menu = true },
                    enabled = thread != null,
                )
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (continueOn != null) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.agents_handoff_continue_on, continueOn)) },
                            leadingIcon = { Icon(G7Icons.monitor, contentDescription = null, modifier = Modifier.size(18.dp)) },
                            onClick = {
                                menu = false
                                onContinue()
                            },
                        )
                    }
                    if (onScripts != null) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.agents_script_title)) },
                            onClick = {
                                menu = false
                                onScripts()
                            },
                        )
                    }
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.agents_details)) },
                        onClick = {
                            menu = false
                            onDetails()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.agents_share)) },
                        enabled = canShare,
                        onClick = {
                            menu = false
                            onShare()
                        },
                    )
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(scheme.outlineVariant))
    }
}

/**
 * "● Needs you · Claude · g7linux-phone": the state in its colour, then the
 * agent and the folder's label, and "open on Kilele" while the PC shows the
 * thread (contract §V4.4).
 */
@Composable
private fun ThreadMeta(status: ThreadStatus, agentName: String, folder: String, openOn: String?) {
    val scheme = MaterialTheme.colorScheme
    val word = threadStateWord(status)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        // The header's chip (§2.9): a mark of its own shape, then the word.
        ThreadStatusMark(status)
        StatusWord(status, word, MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold))
        val where = openOn?.let { stringResource(R.string.agents_open_on, it) }
        Text(
            listOfNotNull(agentName, folder, where).filter { it.isNotBlank() }.joinToString(" · ", prefix = "· "),
            style = MaterialTheme.typography.labelMedium,
            color = scheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** A thread's state in words, as its header says it. */
@Composable
internal fun threadStateWord(status: ThreadStatus): String = when (status) {
    ThreadStatus.NeedsYou -> stringResource(R.string.agents_state_waiting)
    ThreadStatus.Working -> stringResource(R.string.agents_state_working)
    ThreadStatus.Done -> stringResource(R.string.agents_state_done)
    ThreadStatus.PlanReady -> stringResource(R.string.agents_state_plan_ready)
    ThreadStatus.Stopped -> stringResource(R.string.agents_state_interrupted)
    is ThreadStatus.Paused -> stringResource(R.string.agents_state_paused)
    is ThreadStatus.Failed -> stringResource(R.string.agents_state_failed)
}
