// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.net.Uri
import android.os.Build
import android.util.Log
import android.widget.Toast
import app.g7link.android.R
import app.g7link.android.clipboard.PhoneClipboard
import app.g7link.android.core.Core.ClipSend
import app.g7link.android.core.Core.ClipSuggestionNotice
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.core.Core.OfflineQueuedNotice
import app.g7link.android.core.Core.RemoteAccess
import app.g7link.android.elevated.Elevated
import app.g7link.android.links.LinkNotifications
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The largest image a PC takes on its clipboard (`clip::MAX_IMAGE_BYTES`). */
private const val MAX_CLIPBOARD_PNG_BYTES = 32 * 1024 * 1024

internal fun Core.onClipboardReceived(pcId: String) {
    if (!app.g7link.android.ui.Preferences.isSuggestClipboardActionsEnabled(context)) return
    val suggestion = runCatching { node?.lastClipSuggestion() }.getOrNull() ?: return
    val pcName = _state.value.nameOf(pcId).orEmpty()
    val from = pcName.ifEmpty { context.getString(R.string.your_pc) }
    val message = LinkNotifications.clipTitle(context, suggestion.kind, from)
    val actionLabel = LinkNotifications.actionLabel(context, suggestion.kind)
    _clipSuggestions.tryEmit(ClipSuggestionNotice(message, actionLabel, suggestion))
    LinkNotifications.showClipSuggestion(context, pcName, suggestion)
}

/** Executes the action for a smart clipboard suggestion. */
fun Core.runClipSuggestion(suggestion: app.g7link.core.ClipSuggestion) {
    LinkNotifications.runSuggestion(context, suggestion)
}

/**
 * Sends text (and optional HTML) to every connected PC (or to `pcId` when chosen via Direct Share).
 * Waits for the core when the app was just launched.
 */
suspend fun Core.sendClipboard(text: String, pcId: String? = null, html: String? = null): ClipSend =
    sendToPcs(image = false, pcId = pcId) { node, pc -> node.sendClipboardRich(pc, text, html, null) }

/**
 * Runs a clipboard send ([sendClipboard], [sendClipboardImage] or [sendClipboardSensitive])
 * in the background and returns at once; what it says shows as a toast.
 */
fun Core.sendClipboardInBackground(send: suspend Core.() -> ClipSend) {
    scope.launch {
        val message = try {
            send().message
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "clipboard not sent", e)
            context.getString(R.string.error_generic)
        }
        if (message.isNotBlank()) {
            withContext(Dispatchers.Main) { Toast.makeText(context, message, Toast.LENGTH_SHORT).show() }
        }
    }
}

/**
 * Starts a clipboard send ([sendClipboard], [sendClipboardImage] or [sendClipboardSensitive])
 * that keeps going when the screen that asked for it closes.
 */
fun Core.startClipboardSend(send: suspend Core.() -> ClipSend): Deferred<ClipSend> =
    scope.async {
        try {
            send()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "clipboard not sent", e)
            ClipSend.Failed(context.getString(R.string.error_generic))
        }
    }

/** Says how a send from [startClipboardSend] ended in a toast, once the screen that started it is gone. */
fun Core.toastWhenSent(send: Deferred<ClipSend>) {
    scope.launch {
        val message = send.await().message
        if (message.isNotBlank()) {
            withContext(Dispatchers.Main) { Toast.makeText(context, message, Toast.LENGTH_SHORT).show() }
        }
    }
}

/** Sends what a password manager copied, when the user chose that. Never queued. */
suspend fun Core.sendClipboardSensitive(text: String, pcId: String? = null): ClipSend =
    sendToPcs(image = false, pcId = pcId) { node, pc -> node.sendClipboardPrivate(pc, text) }

/** A password manager copied this in the background while Elevated is running. */
fun Core.onElevatedSensitiveCopied(text: String) {
    if (!PhoneClipboard.syncPasswords(context) || PhoneClipboard.isRecentEcho(text, null)) return
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        for (pc in _state.value.devices.filter { it.online }) {
            runCatching { currentNode.sendClipboardPrivate(pc.id, text) }
                .onFailure { Log.d(TAG, "private clip not sent to ${pc.id}") }
        }
    }
}

/** Elevated's taps are refused: tells the PC that sent the last ones what to turn on. */
fun Core.onElevatedInputBlocked() {
    val (pcId, session) = PhonePlatform.lastMirrorInput ?: return
    scope.launch(Dispatchers.IO) {
        runCatching { node?.mirrorInputBlocked(pcId, session) }
    }
}

/** Sends a picture copied in the background while Elevated runs, as it does text. */
fun Core.onElevatedImageCopied() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        val pcs = _state.value.devices.filter { it.online }
        if (pcs.isEmpty()) return@launch
        val bytes = Elevated.readCopiedImage(PhoneClipboard.MAX_IMAGE_BYTES.toInt()) ?: return@launch
        val image = (PhoneClipboard.imageFromBytes(bytes) as? PhoneClipboard.ImageResult.Ready)?.image ?: return@launch
        for (pc in pcs) {
            runCatching { currentNode.sendClipboardImage(pc.id, image.mime, image.bytes) }
                .onFailure { Log.w(TAG, "copied image not sent to ${pc.id}: ${it.javaClass.simpleName}") }
        }
    }
}

/**
 * Automatically sends non-sensitive text copied in the background while Elevated mode is running.
 * Skips clips G7 Link itself wrote from a PC (`PhoneClipboard.isRecentEcho`).
 */
fun Core.onElevatedClipboardChanged(text: String, html: String?) {
    if (text.isBlank() || PhoneClipboard.isRecentEcho(text, html)) return
    val now = android.os.SystemClock.elapsedRealtime()
    val key = text to html
    if (lastAutoSentClip == key && (now - lastAutoSentAtMs) in 0..1_500L) return
    lastAutoSentClip = key
    lastAutoSentAtMs = now
    PhoneClipboard.recordLocalCopy(text, html)
    scope.launch(Dispatchers.IO) {
        if (Build.FINGERPRINT.startsWith("generic") || Build.HARDWARE.contains("ranchu")) {
            delay(80)
        }
        startJob?.join()
        val currentNode = node ?: return@launch
        val onlinePcs = _state.value.devices.filter { it.online }
        for (pc in onlinePcs) {
            runCatching { currentNode.sendClipboardRich(pc.id, text, html, null) }
                .onFailure { Log.w(TAG, "copied text not sent to ${pc.id}: ${it.javaClass.simpleName}") }
        }
    }
}

private fun Core.targetPcsForSend(pcId: String?): List<Device> {
    val all = _state.value.devices
    if (pcId != null) {
        return all.filter { it.id == pcId }
    }
    val online = all.filter { it.online }
    return if (online.isNotEmpty()) online else all
}

/** Sends a copied image to the connected PCs (or to `pcId`, queueing if offline). */
suspend fun Core.sendClipboardImage(uri: Uri, pcId: String? = null): ClipSend {
    startJob?.join()
    val targets = targetPcsForSend(pcId)
    if (targets.isEmpty()) return ClipSend.Failed(context.getString(R.string.clip_no_pc))
    val image = when (val read = withContext(Dispatchers.IO) { PhoneClipboard.readImage(context, uri) }) {
        is PhoneClipboard.ImageResult.Ready -> read.image
        PhoneClipboard.ImageResult.TooLarge -> return ClipSend.Failed(context.getString(R.string.clip_image_too_large))
        PhoneClipboard.ImageResult.Unreadable -> return ClipSend.Failed(context.getString(R.string.clip_image_unreadable))
    }
    return sendToPcs(image = true, pcId = pcId) { node, pc -> node.sendClipboardImage(pc, image.mime, image.bytes) }
}

/** Puts a PNG (a screenshot of the PC, cropped here) on a PC's clipboard; returns what to tell the user. */
suspend fun Core.sendClipboardPng(pcId: String, png: ByteArray): String {
    if (png.size > MAX_CLIPBOARD_PNG_BYTES) return context.getString(R.string.clip_image_too_large)
    return sendToPcs(image = true, pcId = pcId) { node, pc -> node.sendClipboardImage(pc, "image/png", png) }.message
}

/**
 * Pastes an image where PC [pcId] is typing: onto its clipboard (sized to
 * paste, the right way up), then the paste key, once the PC says its
 * clipboard has it. Only to a PC that's connected now, so nothing pastes
 * later somewhere else. Returns whether it was pasted; says why not.
 */
suspend fun Core.pasteImageOnPc(pcId: String, uri: Uri, onStatus: ((RemoteAccess) -> Unit)? = null): Boolean {
    val pc = _state.value.device(pcId)
    if (pc == null || !pc.online) {
        _messages.tryEmit(context.getString(R.string.clip_no_pc))
        return false
    }
    val image = when (val read = withContext(Dispatchers.IO) { PhoneClipboard.readImageForPaste(context, uri) }) {
        is PhoneClipboard.ImageResult.Ready -> read.image
        PhoneClipboard.ImageResult.TooLarge -> {
            _messages.tryEmit(context.getString(R.string.clip_image_too_large))
            return false
        }
        PhoneClipboard.ImageResult.Unreadable -> {
            _messages.tryEmit(context.getString(R.string.clip_image_unreadable))
            return false
        }
    }
    val node = node ?: return false
    try {
        node.pasteImage(pcId, image.mime, image.bytes)
    } catch (e: G7LinkException) {
        _messages.tryEmit(
            when (e) {
                is G7LinkException.Denied -> context.getString(R.string.clip_off_for, pc.name)
                is G7LinkException.Internal -> context.getString(R.string.remote_image_not_pasted, pc.name)
                else -> describe(e)
            },
        )
        return false
    }
    // The PC's paste key: Ctrl+Shift+V in a terminal.
    remoteKey(pcId, "paste", emptyList(), onStatus)
    return true
}

private suspend fun Core.sendToPcs(
    image: Boolean,
    pcId: String? = null,
    send: suspend (G7LinkNode, String) -> Unit,
): ClipSend {
    startJob?.join()
    val node = node ?: return ClipSend.Failed(context.getString(R.string.clip_no_pc))
    val pcs = targetPcsForSend(pcId)
    if (pcs.isEmpty()) return ClipSend.Failed(context.getString(R.string.clip_no_pc))
    val sentTo = mutableListOf<Device>()
    val queuedTo = mutableListOf<Device>()
    var lastQueueId: String? = null
    var failure: String? = null
    for (pc in pcs) {
        val wasOnline = pc.online
        try {
            send(node, pc.id)
            if (wasOnline) {
                sentTo += pc
            } else {
                queuedTo += pc
                lastQueueId = runCatching { node.latestQueuedIdForPeer(pc.id) }.getOrNull()
            }
        } catch (e: G7LinkException) {
            failure = when (e) {
                is G7LinkException.Denied -> context.getString(R.string.clip_off_for, pc.name)
                is G7LinkException.TooLarge -> context.getString(
                    if (image) R.string.clip_image_too_large else R.string.clip_too_large,
                )
                is G7LinkException.Unsupported ->
                    if (image) context.getString(R.string.clip_image_unsupported, pc.name) else describe(e)
                else -> describe(e)
            }
        }
    }
    if (queuedTo.isNotEmpty()) {
        refreshSendQueue()
        val names = queuedTo.joinToString { it.name }
        val msg = context.getString(R.string.send_queue_offline_toast, names)
        _queuedNotices.tryEmit(
            OfflineQueuedNotice(
                message = msg,
                queueId = if (queuedTo.size == 1) lastQueueId else null,
                peerId = queuedTo.singleOrNull()?.id,
            ),
        )
        if (sentTo.isEmpty()) {
            return ClipSend.Queued(msg)
        }
    }
    return if (sentTo.isNotEmpty()) {
        ClipSend.Sent(sentTo.map { it.id }, context.getString(R.string.clip_sent_to, sentTo.joinToString { it.name }))
    } else {
        ClipSend.Failed(failure.orEmpty())
    }
}

internal fun Core.refreshClipboardHistory() {
    val currentNode = node ?: return
    val enabled = runCatching { currentNode.clipboardHistoryEnabled() }.getOrDefault(true)
    val items = if (enabled) {
        runCatching { currentNode.clipboardHistory(null) }.getOrDefault(emptyList())
    } else {
        emptyList()
    }
    _state.update { it.copy(clipboardHistoryEnabled = enabled, clipboardHistory = items) }
    refreshDataRetention()
}

fun Core.setClipboardHistoryEnabled(enabled: Boolean) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        runCatching { currentNode.setClipboardHistoryEnabled(enabled) }
        refreshClipboardHistory()
    }
}

fun Core.copyClipboardHistory(id: String) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        try {
            currentNode.copyClipboardHistory(id)
            // Android 13 and later confirm copies themselves.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                _messages.tryEmit(context.getString(R.string.clipboard_history_copied))
            }
        } catch (e: G7LinkException) {
            _messages.tryEmit(describe(e))
        }
    }
}

fun Core.pinClipboardHistory(id: String, pinned: Boolean) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        node?.pinClipboardHistory(id, pinned)
        refreshClipboardHistory()
    }
}

fun Core.deleteClipboardHistory(id: String) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        node?.deleteClipboardHistory(id)
        refreshClipboardHistory()
    }
}

fun Core.clearClipboardHistory() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.clearClipboardHistory() }
        refreshClipboardHistory()
    }
}

suspend fun Core.clipboardHistoryImage(id: String): ByteArray? = withContext(Dispatchers.IO) {
    startJob?.join()
    node?.clipboardHistoryImage(id)
}
