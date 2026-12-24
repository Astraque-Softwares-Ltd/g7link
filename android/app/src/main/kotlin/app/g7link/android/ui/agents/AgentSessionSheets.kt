// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7RaisedButton

/** What "Why?" opens: the reason in a sentence or two. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReplyWhySheet(cant: ReplyFooter.Cant, agentName: String, pcName: String, onDismiss: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val reason = when (cant.why) {
        CantReply.AGENT_APP -> listOf(stringResource(R.string.agents_pc_reply_cant_app, agentName, pcName))
        CantReply.CODEX_WINDOW -> listOf(stringResource(R.string.agents_pc_reply_cant_codex), stringResource(R.string.agents_pc_reply_cant_codex_tip))
        CantReply.TERMINAL -> listOfNotNull(
            stringResource(R.string.agents_pc_reply_cant_terminal),
            cant.app?.let { stringResource(R.string.agents_pc_reply_cant_in, it) },
        )
        CantReply.NO_WINDOW -> listOf(stringResource(R.string.agents_pc_reply_cant_window))
        CantReply.SETUP -> listOf(stringResource(R.string.agents_pc_reply_cant_setup, pcName))
        CantReply.DESKTOP -> listOf(stringResource(R.string.agents_pc_reply_cant_desktop, pcName))
        CantReply.KEYBOARD -> listOf(stringResource(R.string.agents_pc_reply_cant_keyboard, pcName))
        CantReply.OFF -> listOf(stringResource(R.string.agents_pc_reply_cant_off, pcName), stringResource(R.string.agents_pc_reply_cant_off_tip))
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state, containerColor = scheme.surfaceContainerHigh) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.agents_pc_reply_cant), style = MaterialTheme.typography.titleMedium)
            reason.forEachIndexed { index, line ->
                Text(line, style = if (index == 0) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.bodyMedium, color = if (index == 0) scheme.onSurface else scheme.onSurfaceVariant)
            }
            G7RaisedButton(label = stringResource(R.string.agents_close), onClick = onDismiss, modifier = Modifier.fillMaxWidth())
        }
    }
}

/**
 * The first reply to this window (§6.2): where it will type, large, what G7
 * does, and Send or Cancel. The draft stays in the box behind it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReplyConfirmSheet(confirm: ReplyConfirm, pcName: String, onSend: () -> Unit, onCancel: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onCancel, sheetState = state, containerColor = scheme.surfaceContainerHigh) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.agents_pc_reply_confirm_title, pcName), style = MaterialTheme.typography.titleMedium)
            confirm.target?.let { target ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(scheme.surface)
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(if (target.inApp) G7Icons.window else G7Icons.terminal, contentDescription = null, tint = scheme.onSurface, modifier = Modifier.size(22.dp))
                    Text(target.line, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            Text(stringResource(R.string.agents_pc_reply_confirm_body), style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
            ButtonPair(
                secondary = stringResource(R.string.action_cancel),
                onSecondary = onCancel,
                secondaryEnabled = true,
                primary = stringResource(R.string.agents_send),
                onPrimary = onSend,
                primaryEnabled = true,
            )
        }
    }
}

/**
 * The first move of this session (plans/move-and-focus.md §4.3): where it
 * runs, what G7 does, and Move or Cancel. A phone that already confirmed a
 * reply into it isn't asked.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MoveConfirmSheet(confirm: MoveConfirm, agentName: String, pcName: String, onMove: () -> Unit, onCancel: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onCancel, sheetState = state, containerColor = scheme.surfaceContainerHigh) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.agents_move_confirm_title), style = MaterialTheme.typography.titleMedium)
            confirm.target?.let { target ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(scheme.surface)
                        .padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Icon(if (target.inApp) G7Icons.window else G7Icons.terminal, contentDescription = null, tint = scheme.onSurface, modifier = Modifier.size(22.dp))
                    Text(target.line, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            Text(stringResource(R.string.agents_move_confirm_body, pcName, agentName), style = MaterialTheme.typography.bodyMedium, color = scheme.onSurfaceVariant)
            ButtonPair(
                secondary = stringResource(R.string.action_cancel),
                onSecondary = onCancel,
                secondaryEnabled = true,
                primary = stringResource(R.string.agents_move),
                onPrimary = onMove,
                primaryEnabled = true,
            )
        }
    }
}
