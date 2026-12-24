// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import android.text.format.DateFormat
import androidx.compose.animation.AnimatedVisibility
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
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.g7Collapse
import app.g7link.android.ui.theme.g7Expand
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentPlanStatus
import app.g7link.core.AgentPlanStep
import app.g7link.core.AgentThread
import java.util.Date

/** "Draft from Kilele" over the reply box (board 08b): the words came with the thread from the PC. */
@Composable
internal fun DraftFromLine(pcName: String) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 28.dp).padding(start = 8.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(G7Icons.monitor, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(15.dp))
        Text(stringResource(R.string.agents_handoff_draft_from, pcName), style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
    }
}

/**
 * How the thread ended when it ended badly, after its rows: "Failed" and the
 * CLI's own message as it is (with the sign-in command when it's signed out),
 * or the usage limit and when it resets in amber.
 */
@Composable
internal fun threadEnd(status: ThreadStatus?, thread: AgentThread?, agents: AgentsState, pcName: String, told: Boolean): (LazyListScope.() -> Unit)? {
    if (thread == null) return null
    val context = LocalContext.current
    val scheme = MaterialTheme.colorScheme
    val tints = g7Tints()
    val colours = agentPalette()
    val fonts = LocalAppFonts.current
    return when (status) {
        is ThreadStatus.Failed -> {
            val login = if (status.login) {
                val hint = agents.catalog?.agents?.firstOrNull { it.id == thread.agent }?.loginHint?.takeIf { it.isNotBlank() }
                    ?: if (thread.agent == "codex") "codex login" else "claude auth login"
                stringResource(R.string.agents_login_failed, agents.agentName(thread.agent), hint, pcName)
            } else {
                null
            }
            val word = stringResource(R.string.agents_state_failed)
            val message = status.message
            val style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.5.sp, lineHeight = 19.sp)
            val loginStyle = MaterialTheme.typography.bodySmall
            val end: LazyListScope.() -> Unit = {
                item(key = "end", contentType = "end") {
                    Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        EndLine(AgentGlyphs.warning, colours.statusFailed, word, colours.statusFailedText)
                        if (message != null) Text(message, style = style, color = scheme.onSurfaceVariant, modifier = Modifier.padding(start = 42.dp))
                        if (login != null) Text(login, style = loginStyle, modifier = Modifier.padding(start = 42.dp))
                    }
                }
            }
            end
        }
        is ThreadStatus.Paused -> {
            val at = status.resetsMs?.let { DateFormat.getTimeFormat(context).format(Date(it)) }
            // With the limit alarm set (contract §V5): the bell, and that you'll be told.
            val text = when {
                at != null && told -> stringResource(R.string.agents_paused_told, at)
                at != null -> stringResource(R.string.agents_paused_resets, at)
                else -> stringResource(R.string.agents_usage_limit)
            }
            val icon = if (at != null && told) G7Icons.bell else G7Icons.history
            val end: LazyListScope.() -> Unit = {
                item(key = "end", contentType = "end") {
                    Box(Modifier.padding(top = 12.dp)) { EndLine(icon, tints.amber, text, tints.amber) }
                }
            }
            end
        }
        else -> null
    }
}

@Composable
private fun EndLine(icon: ImageVector, tint: Color, text: String, color: Color) {
    Row(Modifier.fillMaxWidth().heightIn(min = 34.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.width(18.dp))
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(16.dp))
        Text(
            text,
            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
            color = color,
            modifier = Modifier.padding(start = 8.dp),
        )
    }
}

/**
 * The plan, pinned above the reply box (reconcile file, item 1): "Tasks 4/5 ·
 * <the step under way>"; it opens upward into the checklist and never scrolls
 * with the thread.
 */
@Composable
internal fun TasksLine(plan: List<AgentPlanStep>, key: String) {
    val scheme = MaterialTheme.colorScheme
    var shown by rememberSaveable(key) { mutableStateOf(false) }
    val done = AgentsModel.planDone(plan)
    val current = AgentsModel.planPosition(plan)?.let { plan.getOrNull(it - 1)?.text }.orEmpty()
    Column(Modifier.fillMaxWidth().padding(bottom = 4.dp)) {
        AnimatedVisibility(visible = shown, enter = g7Expand(), exit = g7Collapse()) {
            val line = scheme.outlineVariant
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 240.dp)
                    .padding(start = 7.dp, bottom = 2.dp)
                    .drawBehind { drawLine(line, Offset(0f, 0f), Offset(0f, size.height), 1.dp.toPx()) }
                    .verticalScroll(rememberScrollState())
                    .padding(start = 15.dp),
            ) {
                for (step in plan) PlanStepRow(step)
            }
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 38.dp)
                .clip(RoundedCornerShape(6.dp))
                .clickable(role = Role.Button) { shown = !shown },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(14.dp), contentAlignment = Alignment.Center) {
                Icon(if (shown) G7Icons.chevronDown else AgentGlyphs.chevronUp, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(12.dp))
            }
            Box(Modifier.width(4.dp))
            Icon(G7Icons.clipboardList, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
            Text(
                stringResource(R.string.agents_tasks, done, plan.size),
                style = MaterialTheme.typography.bodyMedium,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                modifier = Modifier.padding(start = 8.dp),
            )
            if (current.isNotBlank()) {
                Text(" · ", style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant, maxLines = 1)
                Text(current, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun PlanStepRow(step: AgentPlanStep) {
    val scheme = MaterialTheme.colorScheme
    Row(Modifier.heightIn(min = 30.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        // Done steps a green check, the current one a blue ring (§2.9).
        Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
            when (step.status) {
                AgentPlanStatus.COMPLETED -> ThreadStatusMark(ThreadStatus.Done, size = 12.dp)
                AgentPlanStatus.IN_PROGRESS -> ThreadStatusMark(ThreadStatus.Working, size = 10.dp)
                AgentPlanStatus.PENDING -> Box(Modifier.size(6.dp).border(1.5.dp, scheme.outline, CircleShape))
            }
        }
        Text(
            step.text,
            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = if (step.status == AgentPlanStatus.IN_PROGRESS) FontWeight.Medium else FontWeight.Normal),
            color = if (step.status == AgentPlanStatus.IN_PROGRESS) scheme.onSurface else scheme.onSurfaceVariant,
        )
    }
}
