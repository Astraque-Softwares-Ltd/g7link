// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.util.Log
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.mirror.AppWindows
import app.g7link.android.storage.PhoneStorage
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Lets [pcId] ask for this phone's microphone, or not (on by default). Turning it off
 * also ends a stream to that PC, and the core tells the PC.
 */
fun Core.setMicEnabled(pcId: String, enabled: Boolean) {
    _state.update { it.withMicEnabled(pcId, enabled) }
    if (!enabled) app.g7link.android.mic.MicRequests.dismiss(context, pcId)
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        saveToggle(
            currentNode,
            pcId,
            app.g7link.android.mic.MicService.TOGGLE_NAME,
            enabled,
            CoreState::withMicEnabled,
        )
    }
}

/**
 * Lets this phone play its media on [pcId] over Bluetooth, or keeps it on the phone (off by
 * default). The core tells the PC, which keeps the same.
 */
fun Core.setBtMedia(pcId: String, on: Boolean) {
    _state.update { it.withBtMedia(pcId, on) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        saveToggle(currentNode, pcId, BT_MEDIA_TOGGLE, on, CoreState::withBtMedia)
    }
}

/**
 * Lets agents on [pcId] use the apps this phone's user is building, or not (on by default;
 * each thread asks first). Turning it off closes the ones they have open.
 */
fun Core.setAgentApps(pcId: String, on: Boolean) {
    _state.update { it.withAgentApps(pcId, on) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        saveToggle(currentNode, pcId, AGENT_APPS_TOGGLE, on, CoreState::withAgentApps)
        if (!on) AppWindows.stopAgents(pcId)
    }
}

/**
 * Saves [pcId]'s switch [toggle], which already shows [on]. One that can't be saved goes
 * back to what it was ([show]) and says why, so the screen never shows what isn't so.
 */
internal fun Core.saveToggle(
    node: G7LinkNode,
    pcId: String,
    toggle: String,
    on: Boolean,
    show: (CoreState, String, Boolean) -> CoreState,
) {
    val error = runCatching { node.setDeviceToggle(pcId, toggle, on) }.exceptionOrNull() ?: return
    Log.w(TAG, "can't change the $toggle toggle", error)
    _state.update { show(it, pcId, !on) }
    if (error is G7LinkException) _messages.tryEmit(describe(error))
}

/**
 * Which PCs may browse this phone's storage, which may not ask for its microphone, which
 * it may play its media on over Bluetooth, and whose agents may not use its apps.
 */
internal class PerPcToggles(
    val storageAllowed: Set<String>,
    val micOff: Set<String>,
    val btMediaOn: Set<String>,
    val bleLinkOn: Set<String>,
    val agentAppsOff: Set<String>,
)

internal fun Core.perPcToggles(node: G7LinkNode, ids: List<String>): PerPcToggles {
    val storage = mutableSetOf<String>()
    val micOff = mutableSetOf<String>()
    val btMediaOn = mutableSetOf<String>()
    val bleLinkOn = mutableSetOf<String>()
    val agentAppsOff = mutableSetOf<String>()
    for (id in ids) {
        val toggles = runCatching { node.deviceToggles(id) }.getOrNull() ?: continue
        if (toggles.any { it.name == PhoneStorage.TOGGLE_NAME && it.enabled }) storage += id
        if (toggles.any { it.name == app.g7link.android.mic.MicService.TOGGLE_NAME && !it.enabled }) micOff += id
        if (toggles.any { it.name == BT_MEDIA_TOGGLE && it.enabled }) btMediaOn += id
        if (toggles.any { it.name == BLE_LINK_TOGGLE && it.enabled }) bleLinkOn += id
        if (toggles.any { it.name == AGENT_APPS_TOGGLE && !it.enabled }) agentAppsOff += id
    }
    return PerPcToggles(storage, micOff, btMediaOn, bleLinkOn, agentAppsOff)
}

/** Turns phone storage access in the PC's file manager on or off for `pcId` (off by default). */
fun Core.setStorageEnabled(pcId: String, enabled: Boolean) {
    _state.update { it.withStorageEnabled(pcId, enabled) }
    scope.launch(Dispatchers.IO) {
        startJob?.join()
        val currentNode = node ?: return@launch
        saveToggle(currentNode, pcId, PhoneStorage.TOGGLE_NAME, enabled, CoreState::withStorageEnabled)
        enqueueNotificationOp {
            it.updatePower(powerLevel(), capabilities(_state.value.notificationAccess))
        }
    }
}
