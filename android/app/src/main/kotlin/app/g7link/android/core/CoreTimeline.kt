// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.net.Uri
import android.util.Log
import app.g7link.android.R
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.core.FileToSend
import app.g7link.core.G7LinkException
import app.g7link.core.TimelineEntry
import app.g7link.core.TimelineKind
import app.g7link.core.TimelinePage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// ---- Timeline ----

internal fun Core.refreshTimeline() {
    val currentNode = node ?: return
    val retention = runCatching { currentNode.timelineRetention() }.getOrNull()
    val page = runCatching { currentNode.timelinePage(null, null, null, 0u, 100u) }.getOrNull()
    _state.update {
        it.copy(
            timeline = page?.items ?: it.timeline,
            timelineTotal = page?.total ?: it.timelineTotal,
            timelineHasMore = page?.hasMore ?: it.timelineHasMore,
            timelineRetentionDays = retention?.maxDays ?: it.timelineRetentionDays,
        )
    }
    refreshDataRetention()
}

suspend fun Core.queryTimelinePage(
    kind: TimelineKind?,
    deviceId: String?,
    search: String?,
    offset: UInt,
    limit: UInt = 100u,
): TimelinePage? = withContext(Dispatchers.IO) {
    startJob?.join()
    runCatching { node?.timelinePage(kind, deviceId, search, offset, limit) }.getOrNull()
}

fun Core.setTimelineRetentionDays(days: UInt) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.setTimelineRetention(days, 5_000u) }
        refreshTimeline()
    }
}

fun Core.deleteTimelineEntry(id: Long) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.deleteTimelineEntry(id) }
        refreshTimeline()
    }
}

fun Core.clearTimeline() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.clearTimeline() }.onFailure {
            Log.w(TAG, "couldn't clear the Timeline", it)
            _messages.tryEmit(context.getString(R.string.data_clear_failed))
        }
        refreshTimeline()
    }
}

// ---- Data retention & Clear everything ----

internal fun Core.pruneOldTempCaches() {
    val cutoff = System.currentTimeMillis() - 24L * 60 * 60 * 1000
    listOf("continuity_camera", "clipboard").forEach { dirName ->
        java.io.File(context.cacheDir, dirName).listFiles()?.forEach { file ->
            if (file.isFile && file.lastModified() in 1 until cutoff) {
                runCatching { file.delete() }
            }
        }
    }
}

internal fun Core.refreshDataRetention() {
    val counts = runCatching { node?.dataRetentionCounts() }.getOrNull()
    val photoFiles = listOf("continuity_camera", "clipboard").sumOf { dirName ->
        java.io.File(context.cacheDir, dirName).listFiles()?.count { it.isFile } ?: 0
    }
    val mmsFiles = java.io.File(context.cacheDir, "mms")
        .listFiles()
        ?.count { it.isFile && it.name.endsWith(".mms", ignoreCase = true) } ?: 0
    _state.update {
        it.copy(
            receivedFileRecords = counts?.receivedFileRecords?.toInt() ?: it.receivedFileRecords,
            cachedPhotoFiles = photoFiles,
            cachedMmsFiles = mmsFiles,
        )
    }
}

fun Core.clearMessageCache() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        java.io.File(context.cacheDir, "mms").listFiles()?.forEach { file ->
            if (file.isFile && file.name.endsWith(".mms", ignoreCase = true)) {
                runCatching { file.delete() }
            }
        }
        runCatching { node?.clearMessageCache() }.onFailure {
            Log.w(TAG, "couldn't clear the message cache", it)
            _messages.tryEmit(context.getString(R.string.data_clear_failed))
        }
        refreshDataRetention()
    }
}

fun Core.clearPhotoThumbnailsCache() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        listOf("continuity_camera", "clipboard").forEach { dirName ->
            java.io.File(context.cacheDir, dirName).listFiles()?.forEach { file ->
                runCatching { file.deleteRecursively() }
            }
        }
        refreshDataRetention()
    }
}

fun Core.clearReceivedFileHistory() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        java.io.File(context.cacheDir, "received").listFiles()?.forEach { file ->
            runCatching { file.deleteRecursively() }
        }
        _state.update { s -> s.copy(transfers = s.transfers.filterNot { it.isFinished() }) }
        runCatching { node?.clearReceivedFileHistory() }.onFailure {
            Log.w(TAG, "couldn't clear the received file history", it)
            _messages.tryEmit(context.getString(R.string.data_clear_failed))
        }
        refreshTimeline()
        refreshDataRetention()
    }
}

fun Core.clearEverything() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val failed = runCatching { node?.clearAllLocalData() }
            .onFailure { Log.w(TAG, "couldn't clear local data", it) }
            .isFailure
        listOf("mms", "continuity_camera", "clipboard", "received", PcAppIcons.DIR).forEach { dirName ->
            java.io.File(context.cacheDir, dirName).listFiles()?.forEach { file ->
                runCatching { file.deleteRecursively() }
            }
        }
        pcAppIcons.evictAll()
        _state.update { s -> s.copy(transfers = s.transfers.filterNot { it.isFinished() }) }
        refreshClipboardHistory()
        refreshTimeline()
        refreshSendQueue()
        refreshDataRetention()
        _messages.tryEmit(
            context.getString(if (failed) R.string.data_clear_failed else R.string.data_cleared_everything_toast),
        )
    }
}

fun Core.resendTimelineEntry(entry: TimelineEntry) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        val pcName = _state.value.nameOf(entry.deviceId).orEmpty().ifEmpty { context.getString(R.string.your_pc) }
        val wasOnline = _state.value.device(entry.deviceId)?.online == true
        when (entry.kind) {
            TimelineKind.CLIP -> {
                val clipId = entry.refId ?: return@launch
                try {
                    currentNode.resendClipboardHistory(clipId, entry.deviceId)
                    if (wasOnline) {
                        _messages.tryEmit(context.getString(R.string.clip_sent_to, pcName))
                    } else {
                        refreshSendQueue()
                        emitOfflineQueuedNotice(entry.deviceId, pcName)
                    }
                } catch (e: G7LinkException) {
                    _messages.tryEmit(describe(e))
                }
            }
            TimelineKind.LINK -> {
                val url = entry.target.ifEmpty { entry.title }
                val msg = openLinkOnPc(entry.deviceId, url)
                if (wasOnline) {
                    _messages.tryEmit(msg)
                }
            }
            TimelineKind.FILE, TimelineKind.PHOTO -> {
                val target = entry.target
                when {
                    target.startsWith("content://") -> sendFiles(entry.deviceId, listOf(Uri.parse(target)))
                    target.isNotEmpty() && java.io.File(target).exists() -> {
                        val f = java.io.File(target)
                        send(
                            entry.deviceId,
                            listOf(
                                FileToSend.Path(
                                    path = f.absolutePath,
                                    name = f.name,
                                    folder = null,
                                ),
                            ),
                        )
                    }
                }
            }
            TimelineKind.RECORDING -> {
                val target = entry.target
                if (target.isNotEmpty() && java.io.File(target).exists()) {
                    val f = java.io.File(target)
                    try {
                        currentNode.sendRecording(
                            entry.deviceId,
                            FileToSend.Path(path = f.absolutePath, name = f.name, folder = null),
                            emptyList(),
                        )
                    } catch (e: G7LinkException) {
                        _messages.tryEmit(describe(e))
                    }
                }
            }
            TimelineKind.SESSION -> Unit
        }
    }
}
