// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.os.SystemClock
import android.util.Log
import app.g7link.android.ble.LinkFailure
import app.g7link.android.ble.PcBleLink
import app.g7link.android.companion.PcCompanion
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.core.BleUseReply
import app.g7link.core.BleUseState
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.core.RemoteRoute
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** How long a Bluetooth connect waits for the core to start. */
private const val BLE_START_WAIT_MS = 10_000L
/** A PC asking its user is asked again this often, for this long (§2.3). */
private const val BLE_ASK_POLL_MS = 1_500L
private const val BLE_ASK_WAIT_MS = 60_000L
/** How long the PC's window is looked for once it's open; with no network, its own window lasts 45 s. */
private const val BLE_CONNECT_WAIT_MS = 25_000L
private const val BLE_NO_NETWORK_SCAN_MS = 45_000L
private const val BLE_LINK_ATTEMPTS = 3
/** Time for the PC to hear this phone's new capabilities before it's asked again. */
private const val BLE_CAPABILITIES_SETTLE_MS = 1_000L
private const val BLE_LINK_POLL_MS = 250L
/** The touchpad's hold: asked again this often while it shows, and kept this long after it's left (§6.3). */
private const val BLE_HOLD_RENEW_MS = 20_000L
private const val BLE_HOLD_LINGER_MS = 30_000L
private const val BLE_HOLD_TICK_MS = 1_000L
/** A renewal that finds the window open and no link looks for it this long. */
private const val BLE_HOLD_LINK_MS = 12_000L
/** An attempt that found the PC is waited for this long past the look, at most: its own limit is 20 s. */
internal const val BLE_LINK_FINISH_MS = 21_000L

/**
 * The PC [pcId], whose beacon asked for it from [address], gets a Bluetooth
 * link once the core is up, if the user lets this phone use Bluetooth with
 * it. [done] runs when that's settled.
 */
fun Core.connectOverBluetooth(pcId: String, address: String, done: () -> Unit) {
    start()
    scope.launch {
        try {
            withTimeoutOrNull(BLE_START_WAIT_MS) { state.first { it.status is CoreStatus.Ready } }
            val current = node ?: return@launch
            if (!app.g7link.android.ble.PcBleLink.canConnect(context)) return@launch
            app.g7link.android.ble.PcBleLink.connect(context, current, pcId, address)
        } finally {
            done()
        }
    }
}

/**
 * Lets this phone and [pcId] use Bluetooth when they share no network: ring,
 * the hotspot and small copied text (off by default). Turning it on needs
 * the Nearby devices permission, asked for by the switch.
 */
fun Core.setBleLink(pcId: String, on: Boolean) {
    _state.update { it.withBleLink(pcId, on) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        applyBleLink(currentNode, pcId, on)
    }
}

/** Sets this phone's Bluetooth toggle for [pcId] in the core, and tells the PCs what this phone offers now. */
private suspend fun Core.applyBleLink(node: G7LinkNode, pcId: String, on: Boolean) {
    saveToggle(node, pcId, BLE_LINK_TOGGLE, on, CoreState::withBleLink)
    node.updatePower(powerLevel(), capabilities(_state.value.notificationAccess))
}

/**
 * The touchpad's way to [pcId] (§2.3). Kept on this phone, and given to the
 * core between input ops so no gesture is split across paths. Network lets
 * the Bluetooth hold go; Auto brings Bluetooth up quietly where it's allowed
 * and the network isn't enough.
 */
fun Core.setRemoteRoute(pcId: String, route: RemoteRoute) {
    app.g7link.android.ui.Preferences.setRemoteRoute(context, pcId, route)
    _state.update { it.withRoute(pcId, route) }
    enqueueRemoteOp { node ->
        runCatching { node.setRemoteRoute(pcId, route) }
            .onFailure { Log.w(TAG, "the touchpad's route didn't reach the core", it) }
        runCatching { node.remoteRouteState(pcId) }.getOrNull()?.let { routeState ->
            _state.update { it.withRouteState(pcId, routeState) }
        }
    }
    when (route) {
        RemoteRoute.NETWORK -> {
            bleSetups.remove(pcId)?.cancel()
            releaseBleHold(pcId)
        }
        RemoteRoute.AUTO -> if (mayHoldBle(pcId)) setUpBluetooth(pcId, ask = false)
        RemoteRoute.BLUETOOTH -> Unit
    }
}

/**
 * Brings up Bluetooth with [pcId] for the touchpad ([useBluetooth]), shown in
 * [Device.bleSetup] as it goes. Another call starts it over.
 */
fun Core.setUpBluetooth(pcId: String, ask: Boolean) {
    val runs = runScope ?: return
    bleSetups.remove(pcId)?.cancel()
    bleBackoff(pcId).reset()
    val job = runs.launch(Dispatchers.IO) {
        useBluetooth(pcId, ask).collect { step -> _state.update { it.withBleSetup(pcId, step) } }
    }
    bleSetups[pcId] = job
    job.invokeOnCompletion { bleSetups.remove(pcId, job) }
}

/**
 * Bluetooth with [pcId] for the touchpad, step by step (§2.3, steps 4 to 6).
 * With [ask] the user asked for it: this phone's switch for that PC goes on
 * (picking Bluetooth is the consent) and the PC may ask its user. Without, only
 * what's allowed already is used and nobody is asked; while the network does,
 * Auto leaves Bluetooth for later (null: nothing to show). Nothing happens without
 * the Nearby devices permission and Bluetooth on: the sheet sees to those first.
 */
fun Core.useBluetooth(pcId: String, ask: Boolean): Flow<BleSetup?> = flow {
    startJob?.join()
    val current = node
    if (current == null) {
        emit(BleSetup.NoPath)
        return@flow
    }
    if (!PcBleLink.canConnect(context) || !PcBleLink.bluetoothOn(context)) return@flow
    if (ask) {
        _state.update { it.withBleLink(pcId, true) }
        applyBleLink(current, pcId, true)
    } else if (_state.value.device(pcId)?.bleLink != true) {
        return@flow
    }
    val device = _state.value.device(pcId) ?: return@flow
    emit(BleSetup.Starting)
    if (!device.online && !device.bleLinked) {
        // Nothing to ask over. A PC that said yes opens a window by itself when its session ends.
        if (pcId in bleAllowedBy) {
            emit(BleSetup.Connecting)
            emit(afterLinkTry(pcId, linkNow(current, pcId, BLE_NO_NETWORK_SCAN_MS)))
        } else {
            emit(BleSetup.NoPath)
        }
        return@flow
    }
    val askedAt = SystemClock.elapsedRealtime()
    var reply = if (ask) bleUseOnce(current, pcId, ask = true) else bleUseRenew(current, pcId, look = true)
    if (ask && reply.getOrNull()?.state == BleUseState.UNAVAILABLE) {
        // The PC may not have heard yet that this phone offers Bluetooth now.
        delay(BLE_CAPABILITIES_SETTLE_MS)
        reply = bleUseOnce(current, pcId, ask)
    }
    while (reply.getOrNull()?.state == BleUseState.ASKING && SystemClock.elapsedRealtime() - askedAt < BLE_ASK_WAIT_MS) {
        emit(BleSetup.Asking)
        delay(BLE_ASK_POLL_MS)
        reply = bleUseOnce(current, pcId, ask = false)
    }
    val answer = reply.getOrNull()
    when {
        answer == null -> emit(bleSetupAfterError(reply.exceptionOrNull()))
        answer.state != BleUseState.OPEN -> emit(bleSetupAfter(answer.state, asked = ask))
        // Open while a link is already up counts as linked.
        PcBleLink.linkedTo(pcId) -> emit(BleSetup.Linked)
        answer.notNeeded -> emit(null)
        // The PC opened its windows for this phone lately: nothing to look for until it can again.
        !answer.windowOpen -> emit(BleSetup.Later)
        else -> {
            emit(BleSetup.Connecting)
            emit(afterLinkTry(pcId, linkNow(current, pcId, BLE_CONNECT_WAIT_MS)))
        }
    }
}

/** Where a `ble.use` that went wrong leaves the bring-up. */
private fun Core.bleSetupAfterError(error: Throwable?): BleSetup = when (error) {
    is G7LinkException.Offline -> BleSetup.NoPath
    // An older PC: it doesn't know ble.use.
    is G7LinkException.Unsupported -> BleSetup.Unavailable
    else -> BleSetup.Failed
}

/** One `ble.use { on: true }` to [pcId], and what it says about the PC. */
private suspend fun Core.bleUseOnce(node: G7LinkNode, pcId: String, ask: Boolean): Result<BleUseAnswer> =
    bleUseAnswered(pcId) { node.bleUseReply(pcId, true, ask) }

/**
 * As [bleUseOnce], for a touchpad that shows and nobody asking: the PC opens a
 * window only when this phone can [look] for it now, and the core leaves that too
 * while the route is Auto and the network answers well. Advertising and scanning
 * take airtime from Wi-Fi, on both ends.
 */
private suspend fun Core.bleUseRenew(node: G7LinkNode, pcId: String, look: Boolean): Result<BleUseAnswer> =
    bleUseAnswered(pcId) { node.bleUseRenew(pcId, look) }

private suspend fun Core.bleUseAnswered(pcId: String, use: suspend () -> BleUseReply): Result<BleUseAnswer> {
    val answer = try {
        use().let { BleUseAnswer(it.state, it.windowSecs?.toInt(), it.retrySecs?.toInt()) }
    } catch (e: CancellationException) {
        throw e
    } catch (e: G7LinkException) {
        Log.i(TAG, "a PC didn't answer about Bluetooth: ${e.javaClass.simpleName}")
        return Result.failure(e)
    }
    bleHoldAsked[pcId] = SystemClock.elapsedRealtime()
    when (answer.state) {
        BleUseState.OPEN, BleUseState.LINKED -> {
            bleHeld += pcId
            bleAllowedBy += pcId
        }
        BleUseState.OFF -> bleAllowedBy -= pcId
        else -> Unit
    }
    return Result.success(answer)
}

/** How a try at linking ended: [failure] null once a link is up. */
private class LinkTry(val failure: LinkFailure?)

/**
 * Looks for [pcId]'s connect window for up to [scanMs] and links with it: null once
 * a link is up, or why none came. An attempt that found the PC is waited for to its
 * end (it has its own limit); one that ends early gets a fresh scan, a few times.
 */
internal suspend fun Core.linkNow(node: G7LinkNode, pcId: String, scanMs: Long): LinkFailure? {
    val tried = withTimeoutOrNull(scanMs + BLE_LINK_FINISH_MS) {
        val scanUntil = SystemClock.elapsedRealtime() + scanMs
        var attempts = 0
        var failure: LinkFailure = LinkFailure.NotSeen
        while (!PcBleLink.linkedTo(pcId)) {
            if (!PcBleLink.active(pcId)) {
                // The PC was seen and the attempt ended: that says more than a scan that comes up empty later.
                if (attempts > 0) failure = PcBleLink.lastOutcome(pcId)?.failure ?: failure
                val left = scanUntil - SystemClock.elapsedRealtime()
                if (attempts == BLE_LINK_ATTEMPTS || left <= 0) return@withTimeoutOrNull LinkTry(failure)
                attempts++
                val device = PcCompanion.findPcToConnect(context, pcId, left)
                    ?: return@withTimeoutOrNull LinkTry(failure)
                if (!PcBleLink.connect(context, node, pcId, device, urgent = true)) {
                    return@withTimeoutOrNull LinkTry(LinkFailure.Connect(-1))
                }
            }
            delay(BLE_LINK_POLL_MS)
        }
        LinkTry(null)
    }
    return if (tried == null) LinkFailure.TimedOut else tried.failure
}

/** Where a try at linking with [pcId] leaves the bring-up; counted for the background looks' back-off. */
private fun Core.afterLinkTry(pcId: String, failure: LinkFailure?): BleSetup {
    val backoff = bleBackoff(pcId)
    if (failure == null) {
        backoff.reset()
    } else {
        val wait = backoff.failed(SystemClock.elapsedRealtime())
        Log.i(TAG, "no Bluetooth link with a PC: $failure; background looks wait ${wait / 1000} s")
    }
    return bleSetupAfterLink(failure)
}

private fun Core.bleBackoff(pcId: String): BleBackoff = bleBackoffs.computeIfAbsent(pcId) { BleBackoff() }

/**
 * The Remote screen for [pcId] shows ([shown]) or went to the background.
 * While it shows the core measures the touchpad's paths more often, and the
 * Bluetooth hold is renewed; in the background the hold lasts a little longer
 * (§6.3), for a glance at another app.
 */
fun Core.remoteShown(pcId: String, shown: Boolean) {
    remoteActive.offer(pcId, shown)
    keepBleHold(pcId, lingerMs = if (shown) null else BLE_HOLD_LINGER_MS)
}

/** The Remote screen for [pcId] closed: the hold goes now. */
fun Core.remoteClosed(pcId: String) {
    remoteActive.offer(pcId, false)
    bleHolds.remove(pcId)?.cancel()
    releaseBleHold(pcId)
}

/** Renews [pcId]'s hold while it's wanted, for [lingerMs] more or until cancelled, then lets it go. */
private fun Core.keepBleHold(pcId: String, lingerMs: Long?) {
    val runs = runScope ?: return
    bleHolds.remove(pcId)?.cancel()
    val until = lingerMs?.let { SystemClock.elapsedRealtime() + it }
    val job = runs.launch(Dispatchers.IO) {
        while (until == null || SystemClock.elapsedRealtime() < until) {
            val current = node
            if (current != null && mayHoldBle(pcId)) {
                val asked = bleHoldAsked[pcId]
                if (asked == null || SystemClock.elapsedRealtime() - asked >= BLE_HOLD_RENEW_MS) renewBleHold(current, pcId)
            } else {
                releaseBleHold(pcId)
            }
            delay(BLE_HOLD_TICK_MS)
        }
        releaseBleHold(pcId)
    }
    bleHolds[pcId] = job
    job.invokeOnCompletion { bleHolds.remove(pcId, job) }
}

/**
 * Whether the touchpad keeps a Bluetooth link with [pcId] now: Auto or
 * Bluetooth (never while on Network), set up on this phone, and a way to ask.
 */
private fun Core.mayHoldBle(pcId: String): Boolean {
    val device = _state.value.device(pcId) ?: return false
    return device.bleRemote && device.bleLink && device.route != RemoteRoute.NETWORK &&
        (device.online || device.bleLinked) &&
        PcBleLink.canConnect(context) && PcBleLink.bluetoothOn(context)
}

/**
 * Renews [pcId]'s hold. When the PC has its window open and no link is up, looks
 * for it a short while, less often after tries that came to nothing; in between
 * the PC is told there's no need for one. Only a bring-up the user started shows
 * progress: a renewal changes the row once it knows how it went, and leaves it as
 * it was when it doesn't look.
 */
private suspend fun Core.renewBleHold(node: G7LinkNode, pcId: String) {
    // A bring-up under way asks for itself.
    if (bleSetups[pcId]?.isActive == true) return
    val look = bleBackoff(pcId).due(SystemClock.elapsedRealtime())
    val answer = bleUseRenew(node, pcId, look).getOrNull() ?: return
    val step = when {
        answer.state != BleUseState.OPEN -> bleSetupAfter(answer.state, asked = false)
        PcBleLink.linkedTo(pcId) -> BleSetup.Linked.also { bleBackoff(pcId).reset() }
        // One under way (the PC's beacon asked for it) is looked at by the next renewal.
        PcBleLink.active(pcId) -> return
        // No window now: nothing to look for until the PC can open one again, or the network lets up.
        !answer.windowOpen || !look -> return
        else -> afterLinkTry(pcId, linkNow(node, pcId, BLE_HOLD_LINK_MS))
    }
    _state.update { it.withBleSetup(pcId, step) }
}

/** Lets [pcId]'s hold go (`ble.use { on: false }`), when this phone has one. */
private fun Core.releaseBleHold(pcId: String) {
    bleHoldAsked.remove(pcId)
    // The next hold looks for the PC from the start.
    bleBackoffs.remove(pcId)
    if (!bleHeld.remove(pcId)) return
    val current = node ?: return
    scope.launch(Dispatchers.IO) {
        try {
            current.bleUse(pcId, false, false)
        } catch (e: G7LinkException) {
            Log.i(TAG, "a PC wasn't told to let its Bluetooth link go: ${e.javaClass.simpleName}")
        }
    }
}

/** Drops what the touchpad kept about [pcId]'s Bluetooth: it was unpaired. */
internal fun Core.forgetBle(pcId: String) {
    bleSetups.remove(pcId)?.cancel()
    bleHolds.remove(pcId)?.cancel()
    bleLossLooks.remove(pcId)?.cancel()
    bleLossBackoffs.remove(pcId)
    bleHoldAsked.remove(pcId)
    bleBackoffs.remove(pcId)
    bleHeld.remove(pcId)
    bleAllowedBy.remove(pcId)
}
