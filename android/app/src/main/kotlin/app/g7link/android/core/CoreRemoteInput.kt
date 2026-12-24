// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.graphics.Bitmap
import android.util.Log
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.core.Core.PcMirrorStartResult
import app.g7link.android.core.Core.RemoteAccess
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A PC with too much in flight is asked whether it takes input this many times, this far apart. */
private const val REMOTE_CHECK_BUSY_TRIES = 3
private const val REMOTE_CHECK_BUSY_WAIT_MS = 500L

// ---- Remote input (phone -> PC) ----

/** Checks whether a PC accepts mouse, keyboard and presentation input from this phone. */
suspend fun Core.remoteCheck(id: String): RemoteAccess {
    startJob?.join()
    val node = node ?: return RemoteAccess.Offline
    repeat(REMOTE_CHECK_BUSY_TRIES) { attempt ->
        try {
            node.remoteCheck(id)
            return RemoteAccess.Allowed
        } catch (e: G7LinkException) {
            when (e) {
                is G7LinkException.Denied -> return RemoteAccess.Denied
                is G7LinkException.Unsupported -> return RemoteAccess.Unsupported
                // Too much in flight on the PC, which says nothing about access: ask again shortly.
                is G7LinkException.Busy -> {}
                else -> return RemoteAccess.Offline
            }
        }
        if (attempt < REMOTE_CHECK_BUSY_TRIES - 1) delay(REMOTE_CHECK_BUSY_WAIT_MS)
    }
    return RemoteAccess.Offline
}

/** Moves a PC's cursor by `(dx, dy)` logical pixels over QUIC datagrams, coalescing rapid 120Hz touch samples. */
fun Core.remoteMove(id: String, dx: Float, dy: Float) {
    if (!pendingMoves.add(id, dx, dy)) return
    val queued = enqueuePointerOp { node ->
        pendingMoves.take()?.let { runCatching { node.remoteMove(it.target, it.dx, it.dy) } }
    }
    if (!queued) pendingMoves.clear()
}

/**
 * Scrolls on a PC (`dy` > 0 scrolls down, `dx` > 0 scrolls right, in wheel notches).
 * Smooth ([fast]) scrolls are datagrams, summed until sent; wheel clicks keep their order.
 */
fun Core.remoteScroll(id: String, dx: Float, dy: Float, fast: Boolean = true) {
    if (!fast) {
        enqueueRemoteOp { runCatching { it.remoteScroll(id, dx, dy, false) } }
        return
    }
    if (!pendingScrolls.add(id, dx, dy)) return
    val queued = enqueuePointerOp { node ->
        pendingScrolls.take()?.let { runCatching { node.remoteScroll(it.target, it.dx, it.dy, true) } }
    }
    if (!queued) pendingScrolls.clear()
}

/** Presses, releases or clicks a mouse button (`"left"`, `"right"` or `"middle"`). */
fun Core.remoteButton(id: String, button: String, action: String, onStatus: ((RemoteAccess) -> Unit)? = null) {
    if (action != "up") _pcCaretMoved.tryEmit(id)
    remoteCommand(onStatus) { it.remoteButton(id, button, action) }
}

/** Types Unicode text on a PC (dictation), splitting long strings into 256-byte chunks. */
fun Core.remoteText(id: String, text: String, onStatus: ((RemoteAccess) -> Unit)? = null) {
    _pcCaretMoved.tryEmit(id)
    remoteCommand(onStatus) { node ->
        for (chunk in app.g7link.android.ui.remote.UtteranceJoiner.chunkUtf8(text)) {
            node.remoteText(id, chunk)
        }
    }
}

/** Presses a named key or shortcut with optional modifiers on a PC. */
fun Core.remoteKey(id: String, key: String, mods: List<String> = emptyList(), onStatus: ((RemoteAccess) -> Unit)? = null) {
    if (key !in KEYS_KEEPING_CARET) _pcCaretMoved.tryEmit(id)
    remoteCommand(onStatus) { it.remoteKey(id, key, mods) }
}

/** Whether PC [id] mirrors its focused text field and takes [remoteTyping] edits by range. */
fun Core.remoteMirrorsText(id: String): Boolean = runCatching { node?.remoteMirrorsText(id) == true }.getOrDefault(false)

/**
 * Tells PC [id] the typing box opened ([on]) or closed: while open, the PC
 * sends its focused field ([CoreState.pcTextState]).
 */
fun Core.remoteTextWatch(id: String, on: Boolean) {
    if (!on) _state.update { it.copy(pcTextState = it.pcTextState - id) }
    enqueueRemoteOp { runCatching { it.remoteTextWatch(id, on) } }
}

/**
 * The icon of an app on PC [pcId] that its field state named by [key]:
 * from memory, from this phone's cache or from the PC. Null when there's
 * none to be had; never throws.
 */
suspend fun Core.pcAppIcon(pcId: String, key: String): Bitmap? {
    if (!PcAppIcons.isKey(key) || !PcAppIcons.isPcFolder(pcId)) return null
    val name = "$pcId/$key"
    pcAppIcons.get(name)?.let { return it }
    val icon = withContext(Dispatchers.IO) {
        val file = java.io.File(context.cacheDir, "${PcAppIcons.DIR}/$name.png")
        PcAppIcons.read(file) ?: fetchPcAppIcon(pcId, key)?.let { bytes ->
            PcAppIcons.decode(bytes)?.also { PcAppIcons.save(file, bytes) }
        }
    } ?: return null
    pcAppIcons.put(name, icon)
    return icon
}

/** An app icon's bytes as PC [pcId] sent them: not yet checked. */
private suspend fun Core.fetchPcAppIcon(pcId: String, key: String): ByteArray? {
    startJob?.join()
    val node = node ?: return null
    return try {
        node.remoteAppIcon(pcId, key)
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        Log.i(TAG, "an app icon wasn't fetched: ${e.javaClass.simpleName}")
        null
    }
}

/**
 * Sends one change of the typing box to PC [id], in order with keys and
 * clicks; [onDone] hears how it went, on the main thread. A PC that
 * doesn't take edits gets the same as arrow keys, Backspaces and text.
 */
internal fun Core.remoteTyping(
    id: String,
    op: app.g7link.android.ui.remote.TypingOp,
    onStatus: ((RemoteAccess) -> Unit)?,
    onDone: (app.g7link.android.ui.remote.TypingResult) -> Unit,
) {
    val send: suspend (G7LinkNode) -> Unit = { started ->
        // Whatever goes wrong, the box hears: it holds the next change until then.
        val result = try {
            runTyping(started, id, op, onStatus)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "typing failed: ${e.javaClass.simpleName}")
            app.g7link.android.ui.remote.TypingResult.Failed
        }
        withContext(Dispatchers.Main) { onDone(result) }
    }
    val queued = synchronized(opsLock) { isRunning && node != null && remoteOps.trySend(send).isSuccess }
    if (!queued) onDone(app.g7link.android.ui.remote.TypingResult.Failed)
}

private suspend fun Core.runTyping(
    node: G7LinkNode,
    id: String,
    op: app.g7link.android.ui.remote.TypingOp,
    onStatus: ((RemoteAccess) -> Unit)?,
): app.g7link.android.ui.remote.TypingResult {
    val focus = op.focus.toUInt()
    val seq = op.seq.toUInt()
    return try {
        when (op) {
            is app.g7link.android.ui.remote.TypingOp.Caret ->
                node.remoteCaret(id, focus, seq, op.caret.toUInt(), op.anchor.toUInt())
            is app.g7link.android.ui.remote.TypingOp.Edit ->
                if (node.remoteMirrorsText(id)) {
                    node.remoteEdit(
                        id,
                        focus,
                        seq,
                        op.rangeStart?.toUInt(),
                        op.rangeEnd?.toUInt(),
                        op.moves,
                        op.backspaces.toUShort(),
                        op.text,
                    )
                } else {
                    // An older PC: the same, a key at a time.
                    val arrow = if (op.moves < 0) "left" else "right"
                    repeat(kotlin.math.abs(op.moves)) { node.remoteKey(id, arrow, emptyList()) }
                    repeat(op.backspaces) { node.remoteKey(id, "backspace", emptyList()) }
                    op.text.split('\n').forEachIndexed { i, line ->
                        if (i > 0) node.remoteKey(id, "enter", listOf("shift"))
                        for (chunk in app.g7link.android.ui.remote.UtteranceJoiner.chunkUtf8(line)) {
                            node.remoteText(id, chunk)
                        }
                    }
                }
        }
        onStatus?.invoke(RemoteAccess.Allowed)
        app.g7link.android.ui.remote.TypingResult.Done
    } catch (e: G7LinkException) {
        when (e) {
            is G7LinkException.Denied -> onStatus?.invoke(RemoteAccess.Denied)
            is G7LinkException.Unsupported -> onStatus?.invoke(RemoteAccess.Unsupported)
            is G7LinkException.Offline, is G7LinkException.Timeout, is G7LinkException.Network ->
                onStatus?.invoke(RemoteAccess.Offline)
            else -> {}
        }
        val stale = e is G7LinkException.Internal && e.reason.endsWith("stale focus")
        if (stale) app.g7link.android.ui.remote.TypingResult.StaleFocus else app.g7link.android.ui.remote.TypingResult.Failed
    }
}

/** Sends a presentation slide command (`"next"`, `"previous"`, `"start"`, `"stop"`, `"black"`). */
fun Core.remoteSlide(id: String, action: String, onStatus: ((RemoteAccess) -> Unit)? = null) =
    remoteCommand(onStatus) { it.remoteSlide(id, action) }

/** Moves or hides the laser pointer on a PC (`x`, `y` in `0..1`). */
fun Core.remoteLaser(id: String, on: Boolean, x: Float = 0.5f, y: Float = 0.5f) {
    enqueueRemoteOp { runCatching { it.remoteLaser(id, on, x, y) } }
}

/**
 * Asks a paired PC to start streaming its desktop screen to this phone (`mirror.start`,
 * session 0), or with [watch], what that PC player plays, with its sound (Play on phone).
 * Says what the PC answered: sharing, sharing turned off for this phone, can't share
 * its screen, or not reached ([PcMirrorStartResult.Offline]).
 */
suspend fun Core.startPcMirror(
    id: String,
    maxSize: Int = app.g7link.android.ui.remote.PcMirrorQuality.SHARP_MAX_SIZE,
    fps: Int = app.g7link.android.ui.remote.PcMirrorQuality.FPS,
    bitrate: Int = app.g7link.android.ui.remote.PcMirrorQuality.SHARP_BITRATE,
    watch: String? = null,
): PcMirrorStartResult {
    startJob?.join()
    val node = node ?: return PcMirrorStartResult.Offline
    return try {
        val answer = node.startPcMirror(
            id,
            // The PC sends its own size up to this, and picks the bitrate from it.
            maxSize.coerceIn(320, app.g7link.android.ui.remote.PcMirrorQuality.SHARP_MAX_SIZE).toUInt(),
            fps.coerceIn(10, 60).toUInt(),
            bitrate.coerceIn(500_000, 20_000_000).toUInt(),
            watch,
        )
        when (answer) {
            app.g7link.core.PcMirrorStart.STARTED -> PcMirrorStartResult.Started
            app.g7link.core.PcMirrorStart.DENIED -> PcMirrorStartResult.Denied
            app.g7link.core.PcMirrorStart.UNSUPPORTED -> PcMirrorStartResult.Unsupported
        }
    } catch (e: G7LinkException) {
        when (e) {
            is G7LinkException.Denied -> PcMirrorStartResult.Denied
            is G7LinkException.Unsupported -> PcMirrorStartResult.Unsupported
            else -> {
                android.util.Log.i(TAG, "screen sharing not started: ${describe(e)}")
                PcMirrorStartResult.Offline
            }
        }
    }
}

/**
 * How a PC's clock stands to this phone's while it shares its screen: its
 * offset (PC minus phone `CLOCK_MONOTONIC`, µs) and the round trip, or null
 * until the first pong.
 */
fun Core.pcMirrorClock(id: String): app.g7link.core.PcMirrorClock? =
    runCatching { node?.pcMirrorClock(id) }.getOrNull()

/** Stops an active PC-to-phone screen mirror session (`mirror.stop`, session 0). */
fun Core.stopPcMirror(id: String) {
    if (_pcMirrorConfig.value?.pcId == id) {
        _pcMirrorConfig.value = null
    }
    if (lastPcMirrorKeyframe?.pcId == id) {
        lastPcMirrorKeyframe = null
    }
    scope.launch(Dispatchers.IO) {
        runCatching { node?.mirrorStop(id, 0u) }
    }
}

/** Requests an immediate IDR keyframe from a paired PC streaming its screen. */
fun Core.requestPcMirrorKeyframe(id: String) {
    enqueueRemoteOp { runCatching { it.requestPcMirrorKeyframe(id) } }
}

/** Sends a normalized touch, scroll, key, or text event to a paired PC during reverse mirroring. */
fun Core.sendPcMirrorInput(id: String, input: app.g7link.core.MirrorInputEvent) {
    enqueueRemoteOp { node ->
        runCatching { node.sendPcMirrorInput(id, input) }
            .onFailure { android.util.Log.w("G7Link", "screen input not sent", it) }
    }
}

private fun Core.remoteCommand(onStatus: ((RemoteAccess) -> Unit)?, block: suspend (G7LinkNode) -> Unit) {
    enqueueRemoteOp { node ->
        try {
            block(node)
            onStatus?.invoke(RemoteAccess.Allowed)
        } catch (e: G7LinkException) {
            val status = when (e) {
                is G7LinkException.Denied -> RemoteAccess.Denied
                is G7LinkException.Unsupported -> RemoteAccess.Unsupported
                // Too much in flight on the PC says nothing about access or the link.
                is G7LinkException.Busy -> null
                else -> RemoteAccess.Offline
            }
            if (status != null) onStatus?.invoke(status)
        }
    }
}

/** Keys that leave the PC's caret where it is: what the typing box holds still matches. */
private val KEYS_KEEPING_CARET =
    setOf("volume_up", "volume_down", "volume_mute", "play_pause", "next_track", "prev_track")
