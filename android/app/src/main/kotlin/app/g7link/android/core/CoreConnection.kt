// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.util.Log
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.elevated.Elevated
import app.g7link.core.AwayReach
import app.g7link.core.Event
import app.g7link.core.G7LinkException
import app.g7link.core.LinkDrop
import app.g7link.core.PeerAddressResult
import app.g7link.core.RelayEdit
import app.g7link.core.RelayEditResult
import app.g7link.core.RelayProbe
import app.g7link.core.RelaySnapshot
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// ---- LocalSend interop & Mobile Data (Away mode) ----

fun Core.setAwayMode(enabled: Boolean) {
    app.g7link.android.ui.Preferences.setAwayModeEnabled(context, enabled)
    _state.update { it.copy(awayMode = enabled) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        runCatching { node?.setAwayMode(enabled) }
    }
}

internal fun Core.updateLocalSendMulticast(
    enabled: Boolean,
    interactive: Boolean = context.getSystemService(android.os.PowerManager::class.java)?.isInteractive != false,
) {
    val shouldHold = enabled && interactive && isRunning
    localsendMulticast?.runCatching { if (shouldHold) { if (!isHeld) acquire() } else if (isHeld) release() }
}

suspend fun Core.relaySnapshot(): RelaySnapshot? = withContext(Dispatchers.IO) {
    runCatching { node?.relaySnapshot() }.getOrNull()
}

suspend fun Core.editRelay(url: String, action: RelayEdit): RelayEditResult = withContext(Dispatchers.IO) {
    runCatching { node?.editRelay(url, action) }.getOrNull() ?: RelayEditResult.FAILED
}

suspend fun Core.checkRelays(): List<RelayProbe> = try {
    node?.checkRelays().orEmpty()
} catch (e: CancellationException) {
    throw e
} catch (e: IllegalStateException) {
    // The node can be closed while the settings dialog is open.
    emptyList()
}

// ---- A PC's address (Tailscale) ----

/**
 * Saves where [pcId] can be reached ("" clears it); null if it couldn't be saved.
 * A name is looked up before this returns (a few seconds at most); leaving the
 * screen meanwhile doesn't cut the save short.
 */
suspend fun Core.setPeerAddress(pcId: String, text: String): PeerAddressResult? =
    withContext(Dispatchers.IO + NonCancellable) {
        runCatching { node?.setPeerAddress(pcId, text) }.getOrNull()
    }

/** The address saved for [pcId], or null when none is (or it can't be read). */
suspend fun Core.peerAddress(pcId: String): String? = withContext(Dispatchers.IO) {
    runCatching { node?.peerAddress(pcId) }.getOrNull()
}

/** How [pcId] is reached away from home, from what the phone knows. */
suspend fun Core.awayReach(pcId: String): AwayReach? = withContext(Dispatchers.IO) {
    runCatching { node?.awayReach(pcId, Tailnet.isUp(context)) }.getOrNull()
}

/** The times [pcId] was offline lately, newest first; null when they can't be read. */
suspend fun Core.recentDrops(pcId: String): List<LinkDrop>? = withContext(Dispatchers.IO) {
    runCatching { node?.recentDrops(pcId) }.getOrNull()
}

fun Core.setLocalSendEnabled(enabled: Boolean) {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        try {
            currentNode.setLocalsendEnabled(enabled)
        } catch (e: G7LinkException) {
            _messages.tryEmit(describe(e))
        }
        updateLocalSendMulticast(enabled)
        syncLocalSendState()
    }
}

fun Core.refreshLocalSend() {
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        runCatching { currentNode.refreshLocalsend() }
        syncLocalSendState()
    }
}

internal fun Core.syncLocalSendState() {
    val currentNode = node ?: return
    val enabled = runCatching { currentNode.localsendEnabled() }.getOrDefault(false)
    val peers = if (enabled) {
        runCatching { currentNode.localsendPeers() }.getOrDefault(emptyList())
    } else {
        emptyList()
    }
    updateLocalSendMulticast(enabled)
    _state.update { it.copy(localsendEnabled = enabled, localsendPeers = peers) }
}

/**
 * The screen lit up: look for a paired PC that's offline at once. The phone
 * hears the PCs around it only while the screen is on, and a glance is
 * shorter than the wait for the next search.
 */
fun Core.lookIfOffline() {
    if (_state.value.devices.none { !it.online }) return
    scope.launch { runCatching { node?.lookForDevices() } }
}

/**
 * The phone was unlocked: redial a paired PC that's offline now instead
 * of at its next retry, which can be up to two minutes off.
 */
fun Core.reconnectIfOffline() {
    if (_state.value.devices.none { !it.online }) return
    scope.launch { runCatching { node?.networkChanged() } }
}

/**
 * Triggers an immediate network/presence reconnect (e.g. when woken by
 * CompanionDeviceService on BLE proximity beacon appearance).
 */
fun Core.reconnectNow() {
    start()
    scope.launch {
        node?.networkChanged()
        if (!Elevated.running) Elevated.start()
    }
}

// ---- Phone storage (file manager on PC) ----

/** Stops reconnecting to a paired PC by itself ("Stop reconnecting"), or starts again. */
fun Core.setReconnect(pcId: String, on: Boolean) {
    _state.update { it.reduce(Event.ReconnectChanged(pcId, on)) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        runCatching { currentNode.setReconnect(pcId, on) }
            .onFailure { error ->
                Log.w(TAG, "set reconnect failed", error)
                _state.update { it.reduce(Event.ReconnectChanged(pcId, !on)) }
                if (error is G7LinkException) _messages.tryEmit(describe(error))
            }
    }
}

/** Reconnects to PCs that aren't connected and syncs connected ones. */
fun Core.refresh() {
    refreshNotificationAccess()
    command { it.refresh() }
}
