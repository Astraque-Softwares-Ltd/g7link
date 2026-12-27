// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import app.g7link.android.BuildConfig
import app.g7link.android.ble.PcBleLink
import app.g7link.android.calls.CallCompanion
import app.g7link.android.calls.PhoneCalls
import app.g7link.android.companion.PcCompanion
import app.g7link.android.contacts.PhoneContacts
import app.g7link.android.core.Core.Companion.TAG
import app.g7link.android.elevated.Elevated
import app.g7link.android.media.PcMedia
import app.g7link.android.mirror.InputService
import app.g7link.android.notifications.AgentNoticeSettings
import app.g7link.android.notifications.AgentNotifications
import app.g7link.android.notifications.NotificationListener
import app.g7link.android.photos.RecentPhotos
import app.g7link.android.service.ConnectionService
import app.g7link.android.sms.PhoneSms
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.toggles.PhoneToggles
import app.g7link.android.webcam.WebcamService
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.core.NodeOptions
import app.g7link.core.PowerLevel
import app.g7link.core.initLogging
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** Offered while notification access is granted (docs/protocol/capabilities.md). */
private val NOTIFICATION_CAPABILITIES = listOf("notify.mirror", "notify.reply", "notify.live")
/** Sharing this phone's players, which also needs notification access. */
private val MEDIA_CAPABILITIES = listOf("media.control")
/** Accepting the PC's clipboard, and sending this one when asked. */
private val CLIPBOARD_CAPABILITIES = listOf("clip.write", "clip.share", "mirror.capture", "mirror.view")
/** With access to the phone's photos. */
private val PHOTO_CAPABILITIES = listOf("photos.read")

/**
 * Starts the node (once). Safe to call repeatedly, from any thread: the
 * app calls it twice as it opens, and two calls at once used to start
 * two nodes with one identity, which kept taking the PC from each other.
 */
fun Core.start() {
    val token = startGuard.beginStart()
    scope.launch(Dispatchers.IO) {
        // Camera photos for an agent that a previous run never sent, and pictures shared to one.
        app.g7link.android.ui.agents.AgentImageIntake.sweepCamera(context)
        app.g7link.android.ui.agents.AgentShareTargets.sweep(context)
        // Limit alarms don't outlive a restart of the phone (contract §V5).
        runCatching { app.g7link.android.notifications.AgentLimitAlarm.rearm(context) }
        lifecycleMutex.withLock {
            if (startGuard.isCancelled(token) || node != null || startJob?.isActive == true) return@withLock
            activeStartSeq = token.startSeq
            val currentRun = Job()
            runJob = currentRun
            val currentRunScope = CoroutineScope(scope.coroutineContext + currentRun)
            runScope = currentRunScope
            val job = currentRunScope.launch(Dispatchers.IO) {
        initLogging(if (BuildConfig.DEBUG) "debug,iroh=info,swarm_discovery=error" else "info,iroh=warn,swarm_discovery=error")
        val initialAwayMode = app.g7link.android.ui.Preferences.isAwayModeEnabled(context)
        val options = NodeOptions(
            dataDir = context.noBackupFilesDir.resolve("core").absolutePath,
            device = deviceInfo(context),
            appVersion = BuildConfig.VERSION_NAME,
            power = PowerLevel.BASIC,
            awayMode = initialAwayMode,
            downloadsDir = context.cacheDir.resolve("received").absolutePath,
            usbPort = 53319u.toUShort(),
        )
        val started = try {
            G7LinkNode.start(options, platform, KeystoreKeyProtector(), this@start)
        } catch (e: G7LinkException) {
            Log.e(TAG, "core failed to start", e)
            _state.update { it.copy(status = CoreStatus.Failed(e.message ?: e.javaClass.simpleName)) }
            return@launch
        }
        if (!currentRun.isActive || startGuard.isCancelled(token)) {
            shutdownAndCloseNode(started)
            return@launch
        }
        synchronized(opsLock) {
            node = started
            isRunning = true
        }
        applyInteractive(started)
        val paired = runCatching { started.pairedDevices() }
        val devices = paired.getOrDefault(emptyList())
        val pcToggles = perPcToggles(started, devices.map { it.id })
        // The touchpad's routes live here; the core gets them at each start.
        if (paired.isSuccess) {
            app.g7link.android.ui.Preferences.keepRemoteRoutes(context, devices.map { it.id })
            app.g7link.android.ui.Preferences.keepAgentChoices(context, devices.map { it.id })
            AgentNoticeSettings.keepPcs(context, devices.map { it.id })
        }
        val routes = devices.associate { it.id to app.g7link.android.ui.Preferences.remoteRoute(context, it.id) }
        routes.forEach { (id, route) -> runCatching { started.setRemoteRoute(id, route) } }
        val routeStates = devices
            .mapNotNull { d -> runCatching { started.remoteRouteState(d.id) }.getOrNull()?.let { d.id to it } }
            .toMap()
        val clipHistEnabled = runCatching { started.clipboardHistoryEnabled() }.getOrDefault(true)
        val clipHist = if (clipHistEnabled) {
            runCatching { started.clipboardHistory(null) }.getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val retention = runCatching { started.timelineRetention() }.getOrNull()
        val tlPage = runCatching { started.timelinePage(null, null, null, 0u, 100u) }.getOrNull()
        val lsEnabled = runCatching { started.localsendEnabled() }.getOrDefault(false)
        val lsPeers = if (lsEnabled) {
            runCatching { started.localsendPeers() }.getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val initialQueue = runCatching { started.sendQueue(null).map { it.toUi() } }.getOrDefault(emptyList())
        updateLocalSendMulticast(lsEnabled)
        pruneOldTempCaches()
        _state.update {
            it.withDevices(
                devices,
                pcToggles.storageAllowed,
                pcToggles.micOff,
                pcToggles.btMediaOn,
                pcToggles.bleLinkOn,
                pcToggles.agentAppsOff,
            ).withRoutes(routes, routeStates).copy(
                sendQueue = initialQueue,
                clipboardHistoryEnabled = clipHistEnabled,
                clipboardHistory = clipHist,
                timeline = tlPage?.items ?: emptyList(),
                timelineTotal = tlPage?.total ?: 0u,
                timelineHasMore = tlPage?.hasMore ?: false,
                timelineRetentionDays = retention?.maxDays ?: 90u,
                localsendEnabled = lsEnabled,
                awayMode = initialAwayMode,
                localsendPeers = lsPeers,
            )
        }
        if (devices.isNotEmpty()) ConnectionService.start(context)
        val companionAssociated = PcCompanion.isAssociated(context)
        if (companionAssociated && devices.isNotEmpty()) {
            PcCompanion.startObservingPresence(context)
        }
        _state.update {
            it.copy(status = CoreStatus.Ready(started.deviceId()))
        }
        sendLocalNet()
        NotificationListener.instance?.refreshActive()
        refreshDataRetention()
        app.g7link.android.clipboard.DirectShareTargets.sync(context, _state.value.devices)
        app.g7link.android.widget.PcWidgetProvider.refreshAll(context, _state.value)
        currentRunScope.launch(Dispatchers.IO) {
            // A rename in Android's settings reaches the PCs right away,
            // not at the next start (#87).
            callbackFlow {
                val observer = object : android.database.ContentObserver(null) {
                    override fun onChange(selfChange: Boolean) {
                        trySend(Unit)
                    }
                }
                context.contentResolver.registerContentObserver(
                    android.provider.Settings.Global.getUriFor(android.provider.Settings.Global.DEVICE_NAME),
                    false,
                    observer,
                )
                awaitClose { context.contentResolver.unregisterContentObserver(observer) }
            }.collect {
                runCatching { started.updateDeviceInfo(deviceInfo(context, _state.value.activeMediaColor)) }
                    .onFailure { Log.w(TAG, "can't send the new device name", it) }
            }
        }
        currentRunScope.launch(Dispatchers.IO) {
            _state
                .map { s ->
                    s.devices.map { d -> listOf(d.id, d.name, d.online, d.canWake, d.wakeState) }
                }
                .distinctUntilChanged()
                .collect {
                    val s = _state.value
                    app.g7link.android.clipboard.DirectShareTargets.sync(context, s.devices)
                    app.g7link.android.widget.PcWidgetProvider.refreshAll(context, s)
                }
        }
        currentRunScope.launch(Dispatchers.Default) {
            // The volume buttons reach a PC whose volume this phone may set.
            _state
                .map { s ->
                    s.devices
                        .filter { it.online && it.has("media.pc_audio") }
                        .mapNotNull { d -> d.deckState?.let { d.id to PcMedia.PcLevel(it.volume.toInt(), it.muted) } }
                        .toMap()
                }
                .distinctUntilChanged()
                .collect { pcMedia.levels(it) }
        }
        currentRunScope.launch(Dispatchers.IO) {
            var first = true
            _state
                .map { s ->
                    s.devices.map { d -> listOf(d.id, d.online, d.deckState?.volume, d.deckState?.muted) }
                }
                .distinctUntilChanged()
                .collect {
                    if (!first) delay(120L)
                    first = false
                    app.g7link.android.widget.PcWidgetProvider.refreshAll(context, _state.value)
                }
        }
        val initialInputEnabled = InputService.running || InputService.enabled(context)
        val initialElevated = Elevated.running
        val initialInputAccess = InputService.running || initialElevated || initialInputEnabled
        _state.update {
            it.copy(
                companionAssociated = companionAssociated,
                photoAccess = RecentPhotos.hasAccess(context),
                photoPartialAccess = RecentPhotos.hasPartialAccess(context),
                callAccess = PhoneCalls.hasAll(context),
                contactsAccess = PhoneContacts.canRead(context),
                smsAccess = PhoneSms.hasAll(context),
                inputAccess = initialInputAccess,
                elevated = initialElevated,
                dndAccess = PhoneToggles.hasDndAccess(context),
                writeSettingsAccess = PhoneToggles.hasWriteSettings(context),
                storageAllFilesAccess = PhoneStorage.hasAllFilesAccess(context),
                storageSafFolders = PhoneStorage.safFolders(context).map { f -> f.name },
            )
        }
        started.updatePower(powerLevel(), capabilities(NotificationListener.hasAccess(context)))
        syncBeaconKeys(started)
        // Elevated, when set up and wireless debugging is on.
        currentRunScope.launch { Elevated.start() }
        currentRunScope.launch(Dispatchers.Main) {
            // Allow first Compose frame to draw before registering BroadcastReceivers and ContentObservers on Main.
            delay(48L)
            battery.start()
            accent.start()
            network.start()
            beaconAdapterWatch?.close()
            beaconAdapterWatch = app.g7link.android.companion.PcBeaconScan.followAdapter(context)
            if (NotificationListener.hasAccess(context)) phoneMedia.start()
            if (PhoneCalls.canFollow(context) || PhoneCalls.canReadLog(context)) calls.start()
            if (PhoneContacts.canRead(context)) contacts.start()
            if (PhoneSms.canRead(context)) sms.start()
            _state
                .map { s -> s.devices.any { it.online } to s.photoAccess }
                .distinctUntilChanged()
                .collect { (anyOnline, hasPhotoAccess) ->
                    if (anyOnline) {
                        signal.start()
                        toggles.start()
                        if (hasPhotoAccess) photos.start() else photos.stop()
                    } else {
                        signal.stop()
                        toggles.stop()
                        photos.stop()
                    }
                }
        }
        currentRunScope.launch {
            for (op in notificationOps) {
                runCatching { op(started) }.onFailure { Log.w(TAG, "notification update failed", it) }
            }
        }
        currentRunScope.launch {
            for (op in remoteOps) {
                runCatching { op(started) }.onFailure { Log.w(TAG, "remote input failed", it) }
            }
        }
        currentRunScope.launch {
            for (op in pointerOps) {
                runCatching { op(started) }.onFailure { Log.w(TAG, "pointer input failed", it) }
            }
        }
    }
    startJob = job
}
}
}

/**
 * Shuts down the active node and all per-run collectors, monitors, and loops.
 * Sets status back to [CoreStatus.Starting] and clears node references.
 * Non-blocking and safe to call from any thread.
 */
fun Core.stop() {
    val stopSeq = startGuard.recordStop()
    scope.launch(Dispatchers.IO) {
        lifecycleMutex.withLock {
            if (activeStartSeq > stopSeq) return@withLock
            val activeJob = startJob
            val activeRun = runJob
            if (activeJob == null && node == null && activeRun == null) return@withLock

            activeRun?.cancelAndJoin()
            activeJob?.cancelAndJoin()

            val activeNode = node
            synchronized(opsLock) {
                isRunning = false
                node = null
                // Drain any pending operations so they don't replay on the next run.
                while (notificationOps.tryReceive().isSuccess) {}
                while (remoteOps.tryReceive().isSuccess) {}
                while (pointerOps.tryReceive().isSuccess) {}
                pendingMoves.clear()
                pendingScrolls.clear()
            }
            startJob = null
            runJob = null
            runScope = null

            activeNode?.let { shutdownAndCloseNode(it) }
            _state.value.devices.forEach { pcMedia.update(it.id, "", emptyList()) }
            runCatching { Elevated.stop() }

            app.g7link.android.ble.PcBleLink.closeAll()
            withContext(Dispatchers.Main) {
                beaconAdapterWatch?.close()
                beaconAdapterWatch = null
                battery.stop()
                accent.stop()
                network.stop()
                calls.stop()
                contacts.stop()
                sms.stop()
                signal.stop()
                toggles.stop()
                photos.stop()
                phoneMedia.stop()
                pcSpeakerPlayer.stop()
                ringer.stopRinging()
            }

            lastReportedBattery = null
            pairingMulticast?.runCatching { if (isHeld) release() }
            localsendMulticast?.runCatching { if (isHeld) release() }
            wakeTimers.values.forEach { it.cancel() }
            wakeTimers.clear()
            // Their jobs ended with the run.
            bleSetups.clear()
            bleHolds.clear()
            bleLossLooks.clear()
            bleLossBackoffs.clear()
            bleHoldAsked.clear()
            bleHeld.clear()
            bleAllowedBy.clear()
            // Agent threads are kept in memory only; their notifications go with the run.
            _agents.value.keys.forEach { AgentNotifications.cancelPc(context, it) }
            // The tile and widget keep the last rows, as not reachable (contract §V8.3).
            app.g7link.android.agents.AgentsSurfaceStore.allOffline(context)
            _agents.value = emptyMap()
            _agentPresence.value = emptyMap()
            agentPresenceLapses.values.forEach { it.cancel() }
            agentPresenceLapses.clear()
            agentViewingStop()
            agentWatchWanted.clear()
            agentForeground = null
            agentSessionWatchWanted.clear()
            agentSessionForeground = null
            _agentKeptSessions.value = emptySet()

            _state.update { it.withDevicesOffline().copy(status = CoreStatus.Starting) }
            app.g7link.android.widget.PcWidgetProvider.refreshAll(context, _state.value)
        }
    }
}

private suspend fun Core.shutdownAndCloseNode(node: G7LinkNode) {
    try {
        node.shutdown()
    } finally {
        runCatching { node.close() }
    }
}

/**
 * Whether the user has the app open: the core checks its links every 5 s
 * then instead of every 15 s, and right away when it opens.
 */
fun Core.setInteractive(on: Boolean) {
    interactive = on
    val current = node ?: return
    scope.launch { applyInteractive(current) }
}

/** Hands the node the latest value, so calls that run out of order can't leave an older one. */
private fun Core.applyInteractive(target: G7LinkNode) {
    synchronized(interactiveLock) {
        runCatching { target.setInteractive(interactive) }
    }
}

internal fun Core.onScreenInteractiveChanged(interactive: Boolean) {
    updateLocalSendMulticast(_state.value.localsendEnabled, interactive)
}

/**
 * Keeps the paired PCs' beacon keys where the background scan's receiver
 * finds them, and the scan running while there's a PC to look for.
 */
internal fun Core.syncBeaconKeys(node: G7LinkNode) {
    val keys = runCatching { node.bleBeaconKeys() }.getOrNull() ?: return
    app.g7link.android.companion.BeaconKeys.replace(context, keys.associate { it.id to it.key })
    app.g7link.android.companion.PcBeaconScan.sync(context)
}

/** What this phone offers PCs (docs/protocol/capabilities.md). */
internal fun Core.capabilities(notificationAccess: Boolean): List<String> =
    CLIPBOARD_CAPABILITIES +
        // Recognises a paired PC's rotating Bluetooth beacon.
        (if (app.g7link.android.companion.PcBeaconScan.canScan(context)) listOf("ble.beacon2") else emptyList()) +
        // Opens a Bluetooth link to a PC when there's no shared network, and carries the touchpad over it by choice.
        (if (PcBleLink.canConnect(context)) listOf("ble.link", "ble.remote") else emptyList()) +
        // Play on phone: shows a PC's playback, streamed from the PC.
        listOf("media.watch") +
        // Shows a paired phone's or tablet's notifications.
        listOf("notify.show") +
        // Follows and answers a PC's coding-agent threads (docs/protocol/agents.md),
        // and shows the sessions started on it outside G7 when the PC allows (§3).
        listOf("agent.remote", "agent.follow") +
        // Phone as microphone: asks for the permission when a PC first wants it.
        (if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_MICROPHONE)) listOf("mic.stream") else emptyList()) +
        toggles.capabilities() +
        (if (notificationAccess) NOTIFICATION_CAPABILITIES + MEDIA_CAPABILITIES else emptyList()) +
        (if (notificationAccess && NotificationListener.canReadSensitive(context)) listOf("notify.sensitive") else emptyList()) +
        (if (_state.value.photoAccess) PHOTO_CAPABILITIES else emptyList()) +
        (if (PhoneCalls.canFollow(context)) listOf("call.state") else emptyList()) +
        (if (PhoneCalls.canControl(context)) listOf("call.control") else emptyList()) +
        (if (PhoneCalls.canControl(context) && CallCompanion.allowed(context)) listOf("call.incall") else emptyList()) +
        (if (PhoneCalls.canReadLog(context)) listOf("call.log") else emptyList()) +
        (if (PhoneCalls.canDial(context)) listOf("call.dial") else emptyList()) +
        (if (PhoneCalls.canListSims(context)) listOf("call.sims") else emptyList()) +
        (if (PhoneContacts.canRead(context)) listOf("contacts.read") else emptyList()) +
        (if (PhoneSms.canRead(context)) listOf("sms.read") else emptyList()) +
        (if (PhoneSms.canSend(context)) listOf("sms.send") else emptyList()) +
        PhoneStorage.capabilities(context) +
        (if (WebcamService.hasPermission(context)) listOf("webcam.stream") else emptyList()) +
        (if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) listOf("camera.capture") else emptyList()) +
        (if (InputService.running || Elevated.running) listOf("mirror.input") else emptyList()) +
        (if (Elevated.running) listOf("clip.read.auto") else emptyList()) +
        // Apps in windows of their own run on displays the Elevated helper makes.
        (if (Elevated.running && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) listOf("mirror.virtual_display") else emptyList()) +
        // Asked for when a PC wants the sound, or streamed via Elevated helper.
        (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q || Elevated.running) listOf("mirror.audio.playback") else emptyList()) +
        // The same sound on its own, without the screen.
        (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q || Elevated.running) listOf("mirror.sound") else emptyList()) +
        (if (app.g7link.android.mirror.ScreenEncoder.supportsHevcDecoder()) listOf("mirror.decode.hevc") else emptyList())

/**
 * Elevated while the wireless debugging helper runs, Assist when the
 * user turned on control from the PC (docs/PLAN.md §4.6).
 */
internal fun Core.powerLevel(): PowerLevel = when {
    Elevated.running -> PowerLevel.ELEVATED
    InputService.running -> PowerLevel.ASSIST
    else -> PowerLevel.BASIC
}
