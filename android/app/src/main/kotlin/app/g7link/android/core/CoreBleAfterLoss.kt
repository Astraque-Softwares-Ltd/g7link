// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.os.SystemClock
import android.util.Log
import app.g7link.android.ble.LinkFailure
import app.g7link.android.ble.PcBleLink
import app.g7link.android.core.Core.Companion.TAG
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** One look for a PC's connect window: [afterMs] after the one before, for up to [forMs]. */
internal data class LossLook(val afterMs: Long, val forMs: Long)

/**
 * The looks after a session ended. The first meets the window a PC opens when it loses a phone;
 * the others the ones it opens while it has no internet, which it may notice later (§4.1).
 */
internal val LOSS_LOOKS = listOf(
    LossLook(afterMs = 0L, forMs = 45_000L),
    LossLook(afterMs = 20_000L, forMs = 25_000L),
    LossLook(afterMs = 40_000L, forMs = 25_000L),
)

/**
 * The session with [pcId] ended. If the two share no network anymore, Bluetooth is how the PC can
 * still ask for this phone's hotspot, so where both allow it this phone looks for the PC and links
 * with it. It looks itself: the background scan ([app.g7link.android.companion.PcBeaconScan]) is
 * made to save power and mostly misses a window that's open for less than a minute.
 */
internal fun Core.linkAfterLoss(pcId: String) {
    val runs = runScope ?: return
    if (!bleLossBackoff(pcId).due(SystemClock.elapsedRealtime())) return
    bleLossLooks.remove(pcId)?.cancel()
    val job = runs.launch(Dispatchers.IO) {
        var failure: LinkFailure? = LinkFailure.NotSeen
        for (look in LOSS_LOOKS) {
            delay(look.afterMs)
            val current = node ?: return@launch
            if (_state.value.device(pcId)?.online != false || !current.bleUsable(pcId)) return@launch
            if (!PcBleLink.canConnect(context) || !PcBleLink.bluetoothOn(context)) return@launch
            // The touchpad is looking for it already.
            if (bleSetups[pcId]?.isActive == true) continue
            failure = stayAwake(context, "ble-look", look.forMs + BLE_LINK_FINISH_MS).use {
                linkNow(current, pcId, look.forMs)
            }
            if (failure == null) break
            Log.i(TAG, "a PC is out of reach, over Bluetooth too: $failure")
        }
        if (failure == null) bleLossBackoff(pcId).reset() else bleLossBackoff(pcId).failed(SystemClock.elapsedRealtime())
    }
    bleLossLooks[pcId] = job
    job.invokeOnCompletion { bleLossLooks.remove(pcId, job) }
}

/** The session with [pcId] is back: nothing to look for. A link that's up is the PC's to end. */
internal fun Core.stopLinkingAfterLoss(pcId: String) {
    bleLossLooks.remove(pcId)?.cancel()
}

private fun Core.bleLossBackoff(pcId: String): BleBackoff = bleLossBackoffs.computeIfAbsent(pcId) { BleBackoff() }
