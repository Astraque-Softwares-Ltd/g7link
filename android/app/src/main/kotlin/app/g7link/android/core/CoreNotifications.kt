// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.service.notification.NotificationListenerService
import app.g7link.android.notifications.NotificationListener
import app.g7link.android.calls.PhoneCalls
import app.g7link.android.companion.PcCompanion
import app.g7link.android.contacts.PhoneContacts
import app.g7link.android.elevated.Elevated
import app.g7link.android.mirror.InputService
import app.g7link.android.photos.RecentPhotos
import app.g7link.android.service.ConnectionService
import app.g7link.android.sms.PhoneSms
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.toggles.PhoneToggles
import app.g7link.core.Notification
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

// ---- Notifications (from NotificationListener) ----

/**
 * The notification listener connected (with what's showing now) or lost
 * access. What this phone offers PCs follows.
 */
fun Core.notificationAccessChanged(granted: Boolean, showing: List<Notification>) {
    _state.update { it.copy(notificationAccess = granted) }
    if (granted && _state.value.devices.isNotEmpty()) ConnectionService.start(context)
    runScope?.launch(Dispatchers.Main) { if (granted) phoneMedia.start() else phoneMedia.stop() }
    enqueueNotificationOp { node ->
        node.updatePower(powerLevel(), capabilities(granted))
        node.notificationsReset(showing)
    }
}

fun Core.notificationPosted(notification: Notification) {
    enqueueNotificationOp { it.notificationPosted(notification) }
}

fun Core.notificationRemoved(key: String) {
    enqueueNotificationOp { it.notificationRemoved(key) }
}

fun Core.notificationsRefreshed(showing: List<Notification>) {
    enqueueNotificationOp { it.notificationsReset(showing) }
}

/**
 * Re-checks notification access and background restrictions (the user
 * may have changed them in Settings) and asks Android to reconnect the listener if it's allowed
 * but not running. Coalesces rapid concurrent calls into at most one follow-up pass.
 */
fun Core.refreshNotificationAccess() {
    refreshAccessPending.set(true)
    if (!refreshAccessRunning.compareAndSet(false, true)) return
    scope.launch(Dispatchers.IO) {
        try {
            while (refreshAccessPending.compareAndSet(true, false)) {
                val granted = NotificationListener.hasAccess(context)
                val sensitive = granted && NotificationListener.canReadSensitive(context)
                val becameSensitive = sensitive && !lastSensitiveAccess
                lastSensitiveAccess = sensitive
                val unrestricted = BackgroundAccess.isUnrestricted(context)
                val companionAssociated = PcCompanion.isAssociated(context)
                if (companionAssociated) {
                    PcCompanion.startObservingPresence(context)
                }
                // The Nearby devices permission may have just been given or taken.
                app.g7link.android.companion.PcBeaconScan.sync(context)
                val photoAccess = RecentPhotos.hasAccess(context)
                val photoPartialAccess = RecentPhotos.hasPartialAccess(context)
                val callAccess = PhoneCalls.hasAll(context)
                val contactsAccess = PhoneContacts.canRead(context)
                val smsAccess = PhoneSms.hasAll(context)
                val inputEnabled = InputService.enabled(context)
                val elevated = Elevated.running
                val inputAccess = InputService.running || elevated || inputEnabled
                val dndAccess = PhoneToggles.hasDndAccess(context)
                val writeSettingsAccess = PhoneToggles.hasWriteSettings(context)
                val storageAllFilesAccess = PhoneStorage.hasAllFilesAccess(context)
                val storageSafFolders = PhoneStorage.safFolders(context).map { it.name }
                if (!storageAllFilesAccess) storage.stopWatching()
                val localNetwork = LocalNetwork.granted(context)
                sendLocalNet()
                if (localNetwork && !_state.value.localNetwork) {
                    // Just allowed: reach the PCs now rather than at the next retry.
                    scope.launch { node?.networkChanged() }
                }
                val prevPhotos = _state.value.photoAccess
                val currentNode = node
                val pcToggles = currentNode?.let { perPcToggles(it, _state.value.devices.map { d -> d.id }) }
                _state.update {
                    it.copy(
                        notificationAccess = granted,
                        backgroundUnrestricted = unrestricted,
                        companionAssociated = companionAssociated,
                        photoAccess = photoAccess,
                        photoPartialAccess = photoPartialAccess,
                        callAccess = callAccess,
                        contactsAccess = contactsAccess,
                        smsAccess = smsAccess,
                        inputAccess = inputAccess,
                        elevated = elevated,
                        remoteInputRequested = if (inputAccess) false else it.remoteInputRequested,
                        dndAccess = dndAccess,
                        writeSettingsAccess = writeSettingsAccess,
                        storageAllFilesAccess = storageAllFilesAccess,
                        storageSafFolders = storageSafFolders,
                        localNetwork = localNetwork,
                        devices = if (pcToggles != null) {
                            it.devices.map { d ->
                                d.copy(
                                    storageEnabled = d.id in pcToggles.storageAllowed,
                                    micEnabled = d.id !in pcToggles.micOff,
                                    btMedia = d.id in pcToggles.btMediaOn,
                                    bleLink = d.id in pcToggles.bleLinkOn,
                                    agentApps = d.id !in pcToggles.agentAppsOff,
                                )
                            }
                        } else {
                            it.devices
                        },
                    )
                }
                if (granted && NotificationListener.instance == null) {
                    NotificationListenerService.requestRebind(NotificationListener.component(context))
                } else if (becameSensitive) {
                    NotificationListener.instance?.refreshActive()
                }
                val currentScope = runScope
                if (node != null && currentScope != null) {
                    currentScope.launch(Dispatchers.Main) {
                        if (granted) phoneMedia.start() else phoneMedia.stop()
                        if (_state.value.devices.any { it.online }) toggles.start() else toggles.stop()
                        if (photoAccess) photos.start() else photos.stop()
                        if (PhoneCalls.canFollow(context) || PhoneCalls.canReadLog(context)) calls.start() else calls.stop()
                        if (contactsAccess) contacts.start() else contacts.stop()
                        if (PhoneSms.canRead(context)) sms.start() else sms.stop()
                    }
                    enqueueNotificationOp {
                        it.updatePower(powerLevel(), capabilities(_state.value.notificationAccess))
                        if (photoAccess && (!prevPhotos || photoPartialAccess)) it.photosChanged()
                    }
                }
            }
        } finally {
            refreshAccessRunning.set(false)
            if (refreshAccessPending.get()) {
                refreshNotificationAccess()
            }
        }
    }
}

/** Dismisses a paired phone's or tablet's notification there (dismissed here). */
fun Core.dismissPeerNotification(id: String, key: String) {
    command { it.dismissPeerNotification(id, key) }
}
