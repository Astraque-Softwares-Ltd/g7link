// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.R
import app.g7link.android.core.Core.OfflineQueuedNotice
import app.g7link.core.G7LinkException
import app.g7link.core.PairingFailure
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// ---- Pairing ----

/**
 * Pairs with a link another app opened (a browser, a chat, the system camera), once the
 * core has started (opening the link may have launched the app). Anyone can send such a
 * link, with a secret of their own, so its secret isn't trusted: both devices show a fresh
 * 6-digit code to compare, as in nearby pairing, and it arrives as a pairing event.
 */
fun Core.joinFromOtherApp(link: String) = command {
    _state.update { it.copy(pairing = PairingState.Joining) }
    try {
        it.pairingJoinLink(link)
    } catch (e: G7LinkException) {
        val failure = when (e) {
            is G7LinkException.InvalidPairingLink -> PairingFailure.Other("not a G7 Link code")
            is G7LinkException.Denied -> PairingFailure.Rejected
            else -> PairingFailure.Unreachable
        }
        // Past the code, the core reports how it ended itself.
        _state.update { s ->
            if (s.pairing == PairingState.Joining) s.copy(pairing = PairingState.Failed(failure)) else s
        }
    }
}

/** Pairs with the PC whose QR code was scanned. */
fun Core.joinWithLink(link: String) = command {
    _state.update { it.copy(pairing = PairingState.Joining) }
    try {
        it.pairingJoin(link)
    } catch (e: G7LinkException) {
        val failure = when (e) {
            is G7LinkException.InvalidPairingLink -> PairingFailure.Other("not a G7 Link code")
            is G7LinkException.Denied -> PairingFailure.Rejected
            else -> PairingFailure.Unreachable
        }
        _state.update { s -> s.copy(pairing = PairingState.Failed(failure)) }
    }
}

/**
 * A pairing link for another phone or tablet to scan (this device hosts the pairing,
 * as a PC does); null if the core can't make one now.
 */
suspend fun Core.pairingLink(): String? {
    startJob?.join()
    val node = node ?: return null
    return try {
        node.pairingStartQr()
    } catch (e: G7LinkException) {
        _messages.tryEmit(describe(e))
        null
    }
}

/** Pairs with a nearby PC that shows its pairing screen. */
fun Core.pairNearby(peer: String) = command {
    _state.update { it.copy(pairing = PairingState.Connecting(peer)) }
    try {
        it.pairingStartNearby(peer)
    } catch (e: G7LinkException) {
        _state.update { s ->
            if (s.pairing is PairingState.Connecting) s.copy(pairing = PairingState.Failed(PairingFailure.Unreachable)) else s
        }
    }
}

fun Core.confirmCode(matches: Boolean) {
    val comparing = _state.value.pairing as? PairingState.Comparing ?: return
    _state.update {
        it.copy(
            pairing = if (matches) PairingState.Confirmed(comparing.peer, comparing.code)
            else PairingState.Failed(PairingFailure.Declined),
        )
    }
    scope.launch(Dispatchers.IO) {
        // The result comes as an event; with no answer sent there won't be one.
        val sent = runCatching { node?.pairingConfirm(matches) != null }.getOrDefault(false)
        if (matches && !sent) {
            val failed = PairingState.Failed(PairingFailure.Other("the answer didn't reach the core"))
            _state.update { s -> if (s.pairing is PairingState.Confirmed) s.copy(pairing = failed) else s }
        }
    }
}

/**
 * Keeps local discovery working while the pairing screen is open, and has
 * it ask the network who's there often only then: asking all the time
 * kept the phone awake.
 */
fun Core.setPairingScreenOpen(open: Boolean) {
    pairingMulticast?.runCatching { if (open) acquire() else release() }
    scope.launch(discoveryPace) { runCatching { node?.setDiscoveryFast(open) } }
}

fun Core.resetPairing() {
    _state.update { it.copy(pairing = PairingState.Idle) }
    scope.launch(Dispatchers.IO) { runCatching { node?.pairingCancel() } }
}

// ---- Devices ----

/** Rings a PC, or stops; a problem goes to [say], and [onDone] is called once the PC took it. */
fun Core.ring(
    id: String,
    on: Boolean,
    say: (String) -> Unit = { _messages.tryEmit(it) },
    onDone: () -> Unit = {},
) = command(say) {
    it.ring(id, on)
    onDone()
}

/** Tells paired PCs that `version` is out on `channel`, so they needn't wait for their next check. */
fun Core.announceUpdate(channel: String, version: String) = command { it.announceUpdate(channel, version) }

/** Locks a PC, or puts it to sleep; [say]s how it went, and calls [onDone] on the main thread with whether it did. */
fun Core.pcPower(
    id: String,
    sleep: Boolean,
    say: (String) -> Unit = { _messages.tryEmit(it) },
    onDone: (Boolean) -> Unit = {},
) {
    scope.launch {
        var done = false
        try {
            startJob?.join()
            val node = node
            val name = _state.value.nameOf(id).orEmpty()
            val message = if (node == null) {
                context.getString(R.string.error_not_connected)
            } else {
                try {
                    node.pcPower(id, sleep)
                    done = true
                    context.getString(if (sleep) R.string.pc_sleeping else R.string.pc_locked, name)
                } catch (e: G7LinkException) {
                    if (e is G7LinkException.Denied) context.getString(R.string.pc_actions_off, name) else describe(e)
                }
            }
            say(message)
        } finally {
            withContext(NonCancellable + Dispatchers.Main) { onDone(done) }
        }
    }
}

/**
 * Sends Wake-on-LAN magic packets to a sleeping or shut-down PC and waits
 * up to ~60 s for it to connect before showing troubleshooting tips.
 * A problem with sending them goes to [say].
 */
fun Core.wake(id: String, say: (String) -> Unit = { _messages.tryEmit(it) }) {
    wakeTimers.remove(id)?.cancel()
    _state.update { it.withWakeState(id, WakeState.Waking) }
    val timer = scope.launch(Dispatchers.IO) {
        startJob?.join()
        val node = node ?: return@launch
        repeat(15) {
            delay(4_000)
            val dev = _state.value.device(id)
            if (dev == null || dev.online || dev.wakeState != WakeState.Waking) return@launch
            runCatching { node.refresh() }
        }
        _state.update { s ->
            val dev = s.device(id)
            if (dev != null && !dev.online && dev.wakeState == WakeState.Waking) {
                s.withWakeState(id, WakeState.TimedOut)
            } else {
                s
            }
        }
    }
    wakeTimers[id] = timer
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val node = node ?: return@launch
        try {
            node.wake(id)
            node.refresh()
        } catch (e: G7LinkException) {
            wakeTimers.remove(id)?.cancel()
            _state.update { it.withWakeState(id, WakeState.Idle) }
            val name = _state.value.nameOf(id).orEmpty()
            val msg = when (e) {
                is G7LinkException.Unsupported -> context.getString(R.string.wake_not_ready, name)
                else -> describe(e)
            }
            say(msg)
        }
    }
}

/**
 * Opens a link, video with timestamp, or map location on a PC; returns what to tell the user.
 * The PC asks its user before opening it, unless [userShared]: pass true only when the user
 * shared this link from the system share sheet.
 */
suspend fun Core.openLinkOnPc(id: String, url: String, userShared: Boolean = false): String {
    startJob?.join()
    val node = node ?: return context.getString(R.string.clip_no_pc)
    val name = _state.value.nameOf(id).orEmpty()
    val wasOnline = _state.value.device(id)?.online == true
    val handoff = app.g7link.core.extractHandoffLink(url)
    val finalUrl = if (
        handoff != null &&
        handoff.kind == app.g7link.core.HandoffKind.VIDEO_LINK &&
        handoff.timestampSecs == null
    ) {
        val activeSecs = phoneMedia.activePositionSeconds()
        if (activeSecs != null) app.g7link.core.withVideoTimestamp(handoff.url, activeSecs) else handoff.url
    } else {
        handoff?.url ?: url
    }
    return try {
        if (userShared) node.openSharedLink(id, finalUrl) else node.openLink(id, finalUrl)
        if (wasOnline) {
            context.getString(R.string.link_opened_on, name)
        } else {
            refreshSendQueue()
            val qid = runCatching { node.latestQueuedIdForPeer(id) }.getOrNull()
            val displayName = name.ifBlank { context.getString(R.string.your_pc) }
            val msg = context.getString(R.string.send_queue_offline_toast, displayName)
            _queuedNotices.tryEmit(
                OfflineQueuedNotice(
                    message = msg,
                    queueId = qid,
                    peerId = id,
                ),
            )
            msg
        }
    } catch (e: G7LinkException) {
        describe(e)
    }
}

/** Asks an online relay peer to broadcast a Wake-on-LAN magic packet (`pc.wake.relay`). */
fun Core.wakeViaRelay(relayPeerId: String, mac: String, broadcast: String? = null) {
    command { it.wakeViaRelay(relayPeerId, mac, broadcast) }
}

fun Core.unpair(id: String) = command { it.unpair(id) }

/** Stops this phone ringing. */
fun Core.stopRinging() = command { it.stopRinging() }
