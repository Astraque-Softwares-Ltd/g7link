// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.net.Uri
import android.util.Log
import app.g7link.android.R
import app.g7link.android.clipboard.PhoneClipboard
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.core.Core.OfflineQueuedNotice
import app.g7link.android.files.OutgoingFiles
import app.g7link.android.files.ReceivedFiles
import app.g7link.android.files.TransferNotifications
import app.g7link.android.files.transferTitle
import app.g7link.android.recorder.DeliveryState
import app.g7link.android.recorder.SavedRecording
import app.g7link.android.storage.PhoneStorage
import app.g7link.core.FileToSend
import app.g7link.core.G7LinkException
import app.g7link.core.RecordingMarker
import app.g7link.core.RemoteStorageEntry
import app.g7link.core.TimelineKind
import app.g7link.core.Transfer
import app.g7link.core.TransferDirection
import app.g7link.core.TransferStatus
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// ---- Files & Recordings ----

internal fun Core.onTransfer(transfer: Transfer) {
    val pc = _state.value.nameOf(transfer.deviceId).orEmpty()
    val pcOnline = _state.value.device(transfer.deviceId)?.online == true
    recordings.onTransferEvent(transfer, pcOnline)
    TransferNotifications.update(context, transfer, pc)
    if (transfer.status is TransferStatus.Failed || transfer.status is TransferStatus.Cancelled) {
        pcCapture.onTransferGone(transfer.id)
    }
    val done = transfer.status as? TransferStatus.Done ?: return
    if (transfer.direction != TransferDirection.INCOMING) {
        scope.launch(Dispatchers.IO) { refreshDataRetention() }
        return
    }
    // A screenshot this phone asked a PC for opens to crop; it doesn't land in Downloads.
    if (pcCapture.claim(transfer, done.saved)) return
    // Out of the app's cache, into Downloads, then tell the user.
    scope.launch(Dispatchers.IO) {
        val published = done.saved.flatMap { ReceivedFiles.publish(context, java.io.File(it)) }
        if (published.isNotEmpty()) {
            if (published.size == 1 && transfer.files <= 1u && !transfer.recording) {
                val first = published.first()
                val label = transfer.names.firstOrNull()?.takeIf(String::isNotBlank)
                    ?: first.name.ifBlank { "File" }
                PhoneClipboard.setFileUri(context, first.uri, label)
            }
            val title = transferTitle(context.resources, transfer)
            val detail = if (transfer.files > 1u) {
                context.resources.getQuantityString(R.plurals.transfer_files, transfer.files.toInt(), transfer.files.toInt())
            } else {
                ""
            }
            node?.updateTimelineByRef(
                transfer.id,
                TimelineKind.FILE,
                title,
                detail,
                published.first().uri.toString(),
                transfer.total,
            )
            refreshTimeline()
        } else {
            refreshDataRetention()
        }
        TransferNotifications.received(context, transfer, published, pc)
    }
}

/** Saves a finished voice recording and sends it to the chosen PC. */
fun Core.onRecordingFinished(
    pcId: String,
    file: java.io.File,
    durationMs: Long,
    markers: List<RecordingMarker>,
): SavedRecording {
    val online = _state.value.device(pcId)?.online == true
    val saved = recordings.add(
        file = file,
        durationMs = durationMs,
        markers = markers,
        targetPcId = pcId,
        waiting = !online,
    )
    sendSavedRecording(pcId, saved.id)
    return saved
}

/** Sends (or re-sends) a saved voice recording and its markers to `pcId`. */
fun Core.sendSavedRecording(pcId: String, recordingId: String) {
    val rec = recordings.get(recordingId) ?: return
    val file = recordings.fileFor(rec)
    if (!file.exists()) return
    val online = _state.value.device(pcId)?.online == true
    recordings.updateDelivery(
        id = recordingId,
        pcId = pcId,
        transferId = rec.transferId,
        delivery = if (online) DeliveryState.Sending else DeliveryState.Waiting,
    )
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val node = node ?: return@launch
        try {
            val tid = node.sendRecording(
                pcId,
                FileToSend.Path(
                    path = file.absolutePath,
                    name = file.name,
                    folder = null,
                ),
                rec.markers,
            )
            val nowOnline = _state.value.device(pcId)?.online == true
            val existing = _state.value.transfers.firstOrNull { it.id == tid }
            val delivery = when (existing?.status) {
                is TransferStatus.Done -> DeliveryState.Sent
                is TransferStatus.Running -> DeliveryState.Sending
                is TransferStatus.Waiting -> DeliveryState.Waiting
                else -> if (nowOnline) DeliveryState.Sending else DeliveryState.Waiting
            }
            recordings.updateDelivery(
                id = recordingId,
                pcId = pcId,
                transferId = tid,
                delivery = delivery,
            )
        } catch (e: G7LinkException) {
            val name = _state.value.nameOf(pcId).orEmpty()
            when (e) {
                is G7LinkException.Denied -> {
                    recordings.updateDelivery(recordingId, pcId, null, DeliveryState.Denied)
                    _messages.tryEmit(context.getString(R.string.recorder_denied_text, name))
                }
                is G7LinkException.Offline -> {
                    recordings.updateDelivery(recordingId, pcId, null, DeliveryState.Waiting)
                }
                else -> {
                    recordings.updateDelivery(recordingId, pcId, null, DeliveryState.Failed)
                    _messages.tryEmit(describe(e))
                }
            }
        }
    }
}

internal fun Core.retryWaitingRecordings(pcId: String) {
    val activeIds = _state.value.transfers.filterNot { it.isFinished() }.map { it.id }.toSet()
    for (rec in recordings.waitingForPc(pcId)) {
        if (rec.transferId == null || rec.transferId !in activeIds) {
            sendSavedRecording(pcId, rec.id)
        }
    }
}

/**
 * Sends picked or shared files to a PC; problems arrive as messages.
 */
fun Core.sendFiles(pcId: String, uris: List<Uri>, handoff: Boolean = false) {
    scope.launch(Dispatchers.IO) {
        val files = try {
            OutgoingFiles.open(context, uris)
        } catch (_: OutgoingFiles.TooManyFiles) {
            _messages.tryEmit(context.getString(R.string.transfer_too_many))
            return@launch
        }
        send(pcId, files, handoff)
    }
}

/** Sends a folder the user picked, with everything in it. */
fun Core.sendFolder(pcId: String, tree: Uri) {
    scope.launch(Dispatchers.IO) {
        val files = try {
            OutgoingFiles.openFolder(context, tree)
        } catch (_: OutgoingFiles.TooManyFiles) {
            _messages.tryEmit(context.getString(R.string.transfer_too_many))
            return@launch
        } catch (e: Exception) {
            Log.w(TAG, "can't read a picked folder", e)
            emptyList()
        }
        send(pcId, files)
    }
}

internal fun Core.send(pcId: String, files: List<FileToSend>, handoff: Boolean = false) {
    if (files.isEmpty()) {
        _messages.tryEmit(context.getString(R.string.transfer_nothing))
        return
    }
    scope.launch(Dispatchers.IO) {
        var handedToCore = false
        try {
            startJob?.join()
            val node = node ?: return@launch
            val wasOnline = _state.value.device(pcId)?.online == true
            try {
                val singleFileName = if (files.size == 1) {
                    when (val f = files[0]) {
                        is FileToSend.Fd -> f.name.takeIf { f.folder == null }
                        is FileToSend.Path -> f.name.takeIf { f.folder == null }
                    }
                } else {
                    null
                }
                handedToCore = true
                val returnedId = if (handoff && singleFileName != null && app.g7link.core.isSafeHandoffDocument(singleFileName)) {
                    node.sendHandoffFiles(pcId, files)
                } else {
                    node.sendFiles(pcId, files)
                }
                refreshSendQueue()
                if (!wasOnline) {
                    val name = _state.value.nameOf(pcId).orEmpty()
                    val qid = runCatching { node.latestQueuedIdForPeer(pcId) }.getOrNull()
                        ?: returnedId.takeIf { it.isNotBlank() }
                    emitOfflineQueuedNotice(pcId, name, qid)
                }
            } catch (e: G7LinkException) {
                val name = _state.value.nameOf(pcId).orEmpty()
                _messages.tryEmit(
                    if (e is G7LinkException.Denied) context.getString(R.string.transfer_off_for, name) else describe(e),
                )
            }
        } finally {
            if (!handedToCore) {
                OutgoingFiles.closeAll(files)
            }
        }
    }
}

fun Core.acceptTransfer(id: String) {
    scope.launch(Dispatchers.IO) { runCatching { node?.acceptTransfer(id) } }
}

fun Core.cancelTransfer(id: String) {
    scope.launch(Dispatchers.IO) { runCatching { node?.cancelTransfer(id) } }
}

fun Core.pauseTransfer(id: String) {
    scope.launch(Dispatchers.IO) { runCatching { node?.pauseTransfer(id) } }
}

fun Core.resumeTransfer(id: String) {
    scope.launch(Dispatchers.IO) { runCatching { node?.resumeTransfer(id) } }
}

fun Core.refreshSendQueue() {
    refreshQueuePending.set(true)
    if (!refreshQueueRunning.compareAndSet(false, true)) return
    scope.launch(Dispatchers.IO) {
        try {
            while (refreshQueuePending.compareAndSet(true, false)) {
                val currentNode = node ?: break
                val items = runCatching { currentNode.sendQueue(null).map { it.toUi() } }.getOrDefault(emptyList())
                _state.update { prev ->
                    val merged = items.map { item ->
                        if (item.kind.isFileBacked() && item.status is app.g7link.core.FfiQueueStatus.Sending) {
                            val targetId = item.activeTransferId ?: item.id
                            val liveTransfer = prev.transfers.firstOrNull {
                                it.id == targetId && it.direction == TransferDirection.OUTGOING
                            }
                            val prevItem = prev.sendQueue.firstOrNull { it.id == item.id }
                            val liveDone = maxOf(
                                item.bytesDone,
                                liveTransfer?.done?.toLong() ?: 0L,
                                prevItem?.bytesDone ?: 0L,
                            )
                            val liveTotal = if (item.totalBytes > 0L) {
                                item.totalBytes
                            } else {
                                liveTransfer?.total?.toLong() ?: prevItem?.totalBytes ?: 0L
                            }
                            item.copy(
                                totalBytes = liveTotal.coerceAtLeast(0L),
                                bytesDone = liveDone.coerceIn(0L, liveTotal.coerceAtLeast(0L)),
                            )
                        } else {
                            item
                        }
                    }
                    prev.copy(sendQueue = merged)
                }
            }
        } finally {
            refreshQueueRunning.set(false)
            if (refreshQueuePending.get()) {
                refreshSendQueue()
            }
        }
    }
}

fun Core.cancelQueueItem(id: String) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.cancelQueueItem(id) }
        refreshSendQueue()
    }
}

fun Core.cancelAllQueueItems(peerId: String? = null) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.cancelAllQueueItems(peerId) }
        refreshSendQueue()
    }
}

fun Core.retryQueueItem(id: String) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.retryQueueItem(id) }
        refreshSendQueue()
    }
}

fun Core.clearFinishedQueueItems(peerId: String? = null) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.clearFinishedQueueItems(peerId) }
        refreshSendQueue()
    }
}

internal fun Core.emitOfflineQueuedNotice(pcId: String, pcName: String, queueId: String? = null) {
    val resolvedQueueId = queueId ?: runCatching { node?.latestQueuedIdForPeer(pcId) }.getOrNull()
    val displayName = pcName.ifBlank { context.getString(R.string.your_pc) }
    val message = context.getString(R.string.send_queue_offline_toast, displayName)
    _queuedNotices.tryEmit(
        OfflineQueuedNotice(
            message = message,
            queueId = resolvedQueueId,
            peerId = pcId,
        ),
    )
}

fun Core.dismissStorageRequest() {
    _state.update { it.copy(storageRequestedFrom = null) }
}

fun Core.addSafFolder(treeUri: Uri) {
    PhoneStorage.addSafFolder(context, treeUri)
    refreshNotificationAccess()
}

fun Core.removeSafFolder(name: String) {
    PhoneStorage.removeSafFolder(context, name)
    refreshNotificationAccess()
}

/**
 * Play on phone: up to [length] bytes from [offset] of the video file a PC offered.
 * Blocks; call off the main thread.
 */
fun Core.readWatchFile(pcId: String, offset: Long, length: Long): ByteArray {
    val running = node ?: throw java.io.IOException("G7 Link isn't running")
    return running.watchFileRead(pcId, offset.toULong(), length.toULong()).data
}

/** Lists files and folders in `path` on a paired PC (`storage.list`). */
fun Core.listPcFiles(
    deviceId: String,
    path: String,
    onResult: (PcFolder) -> Unit,
) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val folder = try {
            PcFolder(node?.listRemoteStorage(deviceId, path).orEmpty())
        } catch (e: G7LinkException) {
            Log.i(TAG, "can't list a PC's folder: $e")
            PcFolder(
                emptyList(),
                when (e) {
                    is G7LinkException.Denied -> R.string.pc_files_not_shared
                    is G7LinkException.Offline, is G7LinkException.NotPaired -> R.string.pc_files_offline
                    is G7LinkException.Unsupported -> R.string.pc_files_update
                    is G7LinkException.NotFound -> R.string.pc_files_not_found
                    is G7LinkException.Busy -> R.string.pc_files_busy
                    else -> R.string.pc_files_error
                },
            )
        }
        withContext(Dispatchers.Main) {
            onResult(folder)
        }
    }
}

/** Downloads `remotePath` from a paired PC (`storage.read`) and saves it into Downloads. */
fun Core.downloadPcFile(
    deviceId: String,
    remotePath: String,
    fileName: String,
    onSaved: (Uri?) -> Unit,
) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node
        if (currentNode == null) {
            withContext(Dispatchers.Main) { onSaved(null) }
            return@launch
        }
        val cacheDir = java.io.File(context.cacheDir, "pc_downloads").apply { mkdirs() }
        val safeName = fileName.replace(Regex("""[\\/:*?"<>|]"""), "_").ifBlank { "file" }
        val tempFile = java.io.File(cacheDir, "${System.currentTimeMillis()}_$safeName")
        val ok = runCatching {
            currentNode.downloadRemoteStorage(deviceId, remotePath, tempFile.absolutePath)
        }.getOrDefault(false)
        val savedUri = if (ok && tempFile.exists()) {
            ReceivedFiles.saveToDownloads(context, tempFile, safeName)
        } else {
            null
        }
        runCatching { tempFile.delete() }
        withContext(Dispatchers.Main) {
            onSaved(savedUri)
        }
    }
}

/** A folder on a PC: its files, or why they can't be listed (a string resource). */
data class PcFolder(
    val entries: List<RemoteStorageEntry>,
    @androidx.annotation.StringRes val problem: Int? = null,
)
