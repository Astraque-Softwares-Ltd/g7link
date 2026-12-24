// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.util.Log
import app.g7link.android.R
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.webcam.WebcamRequests
import app.g7link.core.G7LinkException
import app.g7link.core.MirrorStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Opens this phone's screen stream to a PC (after the user agreed). */
suspend fun Core.mirrorOpen(pcId: String): MirrorStream {
    startJob?.join()
    val node = checkNotNull(node) { "the core isn't running" }
    return node.mirrorOpen(pcId)
}

/** Opens this phone's sound stream to a PC that asked for it with the screen. */
suspend fun Core.mirrorOpenAudio(pcId: String): MirrorStream {
    startJob?.join()
    val node = checkNotNull(node) { "the core isn't running" }
    return node.mirrorOpenAudio(pcId)
}

/**
 * Elevated through a PC's adb (`docs/protocol/elevated-usb.md`): asks each
 * connected PC to start this phone's helper. One it's plugged into with
 * USB debugging allowed can; so can one this phone's Wireless debugging
 * has paired, when told the port it listens on ([adbPort]). Returns the
 * helper's port, or `null`.
 */
suspend fun Core.elevatedUsbStart(apk: String, token: String, grants: List<String>, adbPort: Int? = null): Int? {
    startJob?.join()
    val node = node ?: return null
    for (pc in _state.value.devices.filter { it.online }) {
        val port = runCatching {
            node.elevatedUsbStart(pc.id, apk, token, grants, adbPort?.toUShort())
        }.onFailure { Log.i(TAG, "a PC couldn't start Elevated: ${it.message}") }.getOrNull()
        if (port != null) return port.toInt()
    }
    return null
}

/** Accepted codecs from the connected PC; an unknown receiver gets H.264. */
suspend fun Core.webcamCodecs(pcId: String): List<String> {
    startJob?.join()
    return runCatching { node?.webcamCodecs(pcId) }.getOrNull() ?: listOf("h264")
}

/** Accepted screen codecs from the connected PC; unknown receivers use H.264. */
suspend fun Core.mirrorCodecs(pcId: String): List<String> {
    startJob?.join()
    return runCatching { node?.mirrorCodecs(pcId) }.getOrNull() ?: listOf("h264")
}

/** Opens this phone's camera stream to a PC (`webcam`), or emits a message on failure. */
suspend fun Core.webcamOpenOrMessage(pcId: String): MirrorStream? {
    startJob?.join()
    val node = node ?: return null
    return try {
        node.webcamOpen(pcId)
    } catch (e: G7LinkException) {
        val name = _state.value.nameOf(pcId).orEmpty()
        val msg = when (e) {
            is G7LinkException.Denied -> context.getString(R.string.webcam_denied_text, name)
            else -> describe(e)
        }
        _messages.tryEmit(msg)
        null
    }
}

/** Opens this phone's microphone stream to [pcId] (docs/protocol/mic.md); null if it can't. */
suspend fun Core.micOpen(pcId: String): MirrorStream? {
    startJob?.join()
    val node = node ?: return null
    return try {
        node.micOpen(pcId)
    } catch (e: G7LinkException) {
        _messages.tryEmit(describe(e))
        null
    }
}

/** Whether [id] is a paired phone or tablet (not a PC), and its name. */
internal fun Core.peerOf(id: String): Pair<Boolean, String> {
    val device = _state.value.devices.firstOrNull { it.id == id }
    return (device?.isAndroid == true) to device?.name.orEmpty()
}

/** Stops this phone's microphone stream to [pcId] and tells the PC. */
fun Core.micStop(pcId: String) {
    command { it.micStop(pcId) }
}

/** The PC's request for the microphone is answered or withdrawn: take it off Home and the shade. */
fun Core.clearMicRequest(pcId: String) {
    app.g7link.android.mic.MicRequests.dismiss(context, pcId)
    _state.update { if (it.micRequestFrom == pcId) it.copy(micRequestFrom = null) else it }
}

/** Not now: the PC stops waiting. */
fun Core.declineMicRequest(pcId: String) {
    clearMicRequest(pcId)
    micStop(pcId)
}

fun Core.clearWebcamRequest(pcId: String? = null) {
    if (pcId != null) WebcamRequests.dismiss(context, pcId)
    _state.update { s ->
        if (pcId == null || s.webcamRequest?.pcId == pcId) s.copy(webcamRequest = null) else s
    }
}

/** Sends a captured photo or scanned document back to the requesting PC (`camera.result`). */
fun Core.sendCameraCaptureResult(
    pcId: String,
    requestId: String,
    mode: String,
    fileName: String,
    mime: String,
    width: Int,
    height: Int,
    data: ByteArray,
) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        try {
            currentNode.sendCameraCaptureResult(
                pcId = pcId,
                requestId = requestId,
                mode = mode,
                fileName = fileName,
                mime = mime,
                width = width.coerceAtLeast(1).toUInt(),
                height = height.coerceAtLeast(1).toUInt(),
                data = data,
            )
        } catch (e: G7LinkException) {
            _messages.tryEmit(describe(e))
        }
    }
}

/** Notifies the requesting PC that a Continuity Camera capture was cancelled (`camera.cancel`). */
fun Core.cancelCameraCapture(pcId: String, requestId: String, reason: String? = null) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.cancelCameraCapture(pcId, requestId, reason) }
    }
}

/** Records whether `pcId` is currently typing on this phone without mirroring. */
fun Core.setKeyboardFromPc(pcId: String, on: Boolean) {
    _state.update {
        it.copy(keyboardFromPc = if (on) it.keyboardFromPc + pcId else it.keyboardFromPc - pcId)
    }
}

/** Stops remote keyboard typing from `pcId` and notifies the PC. */
fun Core.stopKeyboardFromPc(pcId: String) {
    _state.update { it.copy(keyboardFromPc = it.keyboardFromPc - pcId) }
    val currentNode = node ?: return
    scope.launch(Dispatchers.IO) {
        runCatching { currentNode.mirrorStop(pcId, 0u) }
    }
}
