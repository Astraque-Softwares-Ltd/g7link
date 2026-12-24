// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.net.Uri
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.CoreState
import app.g7link.android.files.transferTitle
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.bentoWell
import app.g7link.android.core.QueueItemUi
import app.g7link.android.core.formatQueueItemTitle
import app.g7link.core.FfiQueueKind
import app.g7link.core.FfiQueueStatus
import app.g7link.core.LocalSendPeer
import app.g7link.core.Transfer
import app.g7link.core.TransferDirection
import app.g7link.core.TransferStatus
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import app.g7link.android.ui.theme.FirstLineIcon
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.g7Tints

@Composable
internal fun LocalSendCard(
    peers: List<LocalSendPeer>,
    onRefresh: () -> Unit,
    onSendFiles: (pcId: String, uris: List<Uri>) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.localsend_card_title),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            IconButton(
                onClick = onRefresh,
                modifier = Modifier.size(32.dp),
            ) {
                Icon(
                    painterResource(R.drawable.ic_refresh),
                    contentDescription = stringResource(R.string.action_refresh),
                    modifier = Modifier.size(20.dp),
                )
            }
        }
        if (peers.isEmpty()) {
            Text(
                stringResource(R.string.localsend_card_empty),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 12.dp),
            )
        } else {
            peers.forEach { peer ->
                LocalSendPeerRow(peer = peer, onSendFiles = onSendFiles)
            }
        }
    }
}

@Composable
private fun LocalSendPeerRow(
    peer: LocalSendPeer,
    onSendFiles: (pcId: String, uris: List<Uri>) -> Unit,
) {
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) onSendFiles(peer.id, uris)
    }
    G7Row(
        label = peer.alias,
        sublabel = peer.deviceModel?.takeIf { it.isNotBlank() } ?: peer.ip,
        icon = G7Icons.upload,
        tint = g7Tints().amber,
    ) {
        G7RowAction(label = stringResource(R.string.action_send_files), onClick = { pickFiles.launch(arrayOf("*/*")) })
    }
}

@Composable
internal fun SendQueueCard(
    state: CoreState,
    onCancel: (String) -> Unit,
    onCancelAll: () -> Unit,
    onRetry: (String) -> Unit,
    onClearFinished: () -> Unit,
) {
    val items = state.sendQueue
    if (items.isEmpty()) return
    val hasActive = items.any { it.status is FfiQueueStatus.Waiting || it.status is FfiQueueStatus.Sending }
    val hasFinished = items.any { it.status is FfiQueueStatus.Failed || it.status is FfiQueueStatus.Expired }
    val showPeerChip = state.devices.size > 1

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = stringResource(R.string.send_queue_title_count, items.size),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            if (hasActive) {
                TextButton(
                    onClick = onCancelAll,
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                    modifier = Modifier.heightIn(min = 28.dp),
                ) {
                    Text(
                        stringResource(R.string.send_queue_cancel_all),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
            if (hasFinished) {
                TextButton(
                    onClick = onClearFinished,
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 0.dp),
                    modifier = Modifier.heightIn(min = 28.dp),
                ) {
                    Text(
                        stringResource(R.string.send_queue_clear),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        items.forEachIndexed { index, item ->
            if (index > 0) {
                androidx.compose.material3.HorizontalDivider(
                    color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.35f),
                )
            }
            SendQueueRow(
                item = item,
                transfers = state.transfers,
                showPeerChip = showPeerChip,
                onCancel = { onCancel(item.id) },
                onRetry = { onRetry(item.id) },
            )
        }
    }
}

@Composable
private fun SendQueueRow(
    item: QueueItemUi,
    transfers: List<Transfer>,
    showPeerChip: Boolean = false,
    onCancel: () -> Unit,
    onRetry: () -> Unit,
) {
    val isFileKind = item.kind == FfiQueueKind.FILES ||
        item.kind == FfiQueueKind.FOLDER ||
        item.kind == FfiQueueKind.HANDOFF_DOCUMENT ||
        item.kind == FfiQueueKind.RECORDING
    val kindIcon = when (item.kind) {
        FfiQueueKind.CLIPBOARD, FfiQueueKind.CLIPBOARD_IMAGE -> G7Icons.clipboard
        FfiQueueKind.LINK -> G7Icons.link
        FfiQueueKind.FOLDER -> G7Icons.folder
        FfiQueueKind.RECORDING -> G7Icons.mic
        FfiQueueKind.CAMERA_REQUEST -> G7Icons.camera
        FfiQueueKind.TASK_NOTIFY -> G7Icons.bolt
        FfiQueueKind.FILES,
        FfiQueueKind.HANDOFF_DOCUMENT -> G7Icons.upload
    }
    val status = item.status
    val targetId = item.activeTransferId ?: item.id
    val activeTransfer = if (status is FfiQueueStatus.Sending && isFileKind) {
        transfers.firstOrNull {
            it.id == targetId &&
                it.direction == TransferDirection.OUTGOING &&
                (it.status is TransferStatus.Running || it.status is TransferStatus.Waiting)
        } ?: transfers.firstOrNull {
            it.deviceId == item.peerId &&
                it.direction == TransferDirection.OUTGOING &&
                (it.status is TransferStatus.Running || it.status is TransferStatus.Waiting)
        }
    } else {
        null
    }
    val progressDone = activeTransfer?.done?.toLong() ?: item.bytesDone
    val progressTotal = activeTransfer?.total?.toLong()?.takeIf { it > 0L } ?: item.totalBytes
    val progressPercent = if (status is FfiQueueStatus.Sending && isFileKind && progressTotal > 0L) {
        ((progressDone.toDouble() / progressTotal.toDouble()) * 100.0).roundToInt().coerceIn(0, 100)
    } else {
        null
    }
    val queueFallback = stringResource(queueKindLabel(item.kind))
    val displayTitle = remember(item.title, queueFallback) { formatQueueItemTitle(item.title, queueFallback) }
    val statusText = when (status) {
        is FfiQueueStatus.Waiting -> stringResource(R.string.send_queue_waiting_for, item.peerName)
        is FfiQueueStatus.Sending -> if (progressPercent != null) {
            stringResource(R.string.send_queue_sending_progress, progressPercent)
        } else {
            stringResource(R.string.send_queue_sending)
        }
        is FfiQueueStatus.Failed -> stringResource(R.string.send_queue_failed_reason, status.error)
        is FfiQueueStatus.Expired -> stringResource(R.string.send_queue_expired_reason, status.error)
    }
    val statusColor = when (status) {
        is FfiQueueStatus.Failed -> MaterialTheme.colorScheme.error
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FirstLineIcon(
                    icon = kindIcon,
                    tint = MaterialTheme.colorScheme.primary,
                    style = MaterialTheme.typography.titleSmall,
                    size = 18.dp,
                )
                Column(modifier = Modifier.weight(1f)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = displayTitle,
                            style = MaterialTheme.typography.titleSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        if (showPeerChip && item.peerName.isNotBlank()) {
                            Text(
                                text = item.peerName,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSecondaryContainer,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier
                                    .bentoWell(
                                        cornerRadius = 8.dp,
                                        fillColor = MaterialTheme.colorScheme.secondaryContainer,
                                    )
                                    .padding(horizontal = 6.dp, vertical = 2.dp),
                            )
                        }
                    }
                    Spacer(Modifier.height(2.dp))
                    Text(
                        text = statusText,
                        style = MaterialTheme.typography.bodySmall,
                        color = statusColor,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            when (status) {
                is FfiQueueStatus.Waiting, is FfiQueueStatus.Sending -> {
                    IconButton(
                        onClick = onCancel,
                        modifier = Modifier.size(32.dp),
                    ) {
                        Icon(
                            imageVector = G7Icons.close,
                            contentDescription = stringResource(R.string.action_cancel),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
                is FfiQueueStatus.Failed -> {
                    TextButton(onClick = onRetry) {
                        Text(stringResource(R.string.send_queue_retry))
                    }
                    TextButton(onClick = onCancel) {
                        Text(stringResource(R.string.send_queue_dismiss))
                    }
                }
                is FfiQueueStatus.Expired -> {
                    TextButton(onClick = onCancel) {
                        Text(stringResource(R.string.send_queue_dismiss))
                    }
                }
            }
        }
        if (status is FfiQueueStatus.Sending && isFileKind) {
            val reducedMotion = LocalReducedMotion.current
            if (progressPercent != null) {
                LinearProgressIndicator(
                    progress = { progressPercent / 100f },
                    modifier = Modifier.fillMaxWidth(),
                )
            } else if (reducedMotion) {
                LinearProgressIndicator(
                    progress = { 0.5f },
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
        }
    }
}

/** Running transfers and the latest finished ones. */
@Composable
internal fun TransfersCard(
    state: CoreState,
    onAccept: (String) -> Unit,
    onCancel: (String) -> Unit,
    onPause: (String) -> Unit = {},
    onResume: (String) -> Unit = {},
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(
            stringResource(R.string.transfers_title),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        state.transfers.forEach { transfer ->
            TransferRow(
                transfer = transfer,
                pc = state.nameOf(transfer.deviceId).orEmpty(),
                onAccept = onAccept,
                onCancel = onCancel,
                onPause = onPause,
                onResume = onResume,
            )
        }
    }
}

@Composable
private fun TransferRow(
    transfer: Transfer,
    pc: String,
    onAccept: (String) -> Unit,
    onCancel: (String) -> Unit,
    onPause: (String) -> Unit = {},
    onResume: (String) -> Unit = {},
) {
    val context = LocalContext.current
    val incoming = transfer.direction == TransferDirection.INCOMING
    val status = transfer.status
    val title = transferTitle(context.resources, transfer)
    val peerName = pc.ifEmpty { stringResource(R.string.localsend_nearby_device) }
    val detail = when (status) {
        is TransferStatus.Requested ->
            stringResource(
                R.string.transfer_requested_from_size,
                peerName,
                Formatter.formatShortFileSize(context, transfer.total.toLong()),
            )
        is TransferStatus.Waiting -> stringResource(R.string.transfer_waiting, peerName)
        is TransferStatus.Running ->
            stringResource(
                if (incoming) R.string.transfer_receiving_progress else R.string.transfer_sending_progress,
                peerName,
                Formatter.formatShortFileSize(context, transfer.done.toLong()),
                Formatter.formatShortFileSize(context, transfer.total.toLong()),
            )
        is TransferStatus.Paused ->
            stringResource(
                R.string.transfer_paused_progress,
                Formatter.formatShortFileSize(context, transfer.done.toLong()),
                Formatter.formatShortFileSize(context, transfer.total.toLong()),
            )
        is TransferStatus.Done ->
            if (incoming) stringResource(R.string.transfer_received_from, peerName) else stringResource(R.string.transfer_sent_to, peerName)
        is TransferStatus.Cancelled -> stringResource(R.string.transfer_cancelled)
        is TransferStatus.Failed -> when (status.reason) {
            "denied" -> stringResource(R.string.transfer_denied, peerName)
            "unreachable" -> stringResource(R.string.transfer_unreachable, peerName)
            "noSpace" -> stringResource(R.string.transfer_no_space)
            "integrity" -> stringResource(R.string.transfer_failed_integrity)
            else -> stringResource(R.string.transfer_failed)
        }
    }
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (status is TransferStatus.Running || status is TransferStatus.Waiting || status is TransferStatus.Paused) {
                    Spacer(Modifier.height(6.dp))
                    val reducedMotion = LocalReducedMotion.current
                    val progress = if (transfer.total == 0uL) {
                        if (status is TransferStatus.Paused) 0f else if (reducedMotion) 0.5f else 1f
                    } else {
                        (transfer.done.toDouble() / transfer.total.toDouble()).toFloat()
                    }
                    val isPaused = status is TransferStatus.Paused
                    val barAlpha = if (isPaused) 0.5f else 1f
                    LinearProgressIndicator(
                        progress = { progress },
                        color = MaterialTheme.colorScheme.primary.copy(alpha = barAlpha),
                        trackColor = MaterialTheme.colorScheme.secondaryContainer.copy(alpha = barAlpha),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Spacer(Modifier.height(4.dp))
                Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (status is TransferStatus.Running || status is TransferStatus.Waiting) {
                TextButton(onClick = { onPause(transfer.id) }) { Text(stringResource(R.string.transfer_pause)) }
                TextButton(onClick = { onCancel(transfer.id) }) { Text(stringResource(R.string.action_cancel)) }
            } else if (status is TransferStatus.Paused) {
                TextButton(onClick = { onResume(transfer.id) }) { Text(stringResource(R.string.transfer_resume)) }
                TextButton(onClick = { onCancel(transfer.id) }) { Text(stringResource(R.string.action_cancel)) }
            }
        }
        if (status is TransferStatus.Requested) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { onAccept(transfer.id) }) {
                    Text(stringResource(R.string.action_accept))
                }
                OutlinedButton(onClick = { onCancel(transfer.id) }) {
                    Text(stringResource(R.string.action_decline))
                }
            }
        }
    }
}

/** The localized fallback label for a queue item whose title is empty. */
private fun queueKindLabel(kind: FfiQueueKind): Int = when (kind) {
    FfiQueueKind.CLIPBOARD -> R.string.queue_kind_clipboard
    FfiQueueKind.CLIPBOARD_IMAGE -> R.string.queue_kind_clipboard_image
    FfiQueueKind.FILES -> R.string.queue_kind_files
    FfiQueueKind.FOLDER -> R.string.queue_kind_folder
    FfiQueueKind.LINK -> R.string.queue_kind_link
    FfiQueueKind.HANDOFF_DOCUMENT -> R.string.queue_kind_document
    FfiQueueKind.RECORDING -> R.string.queue_kind_recording
    FfiQueueKind.TASK_NOTIFY -> R.string.queue_kind_task_alert
    FfiQueueKind.CAMERA_REQUEST -> R.string.queue_kind_camera_request
}
