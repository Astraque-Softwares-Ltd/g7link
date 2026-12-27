// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.content.Context
import android.graphics.Bitmap
import android.net.wifi.WifiManager
import android.util.Log
import android.util.LruCache
import app.g7link.android.audio.PcSpeakerPlayer
import app.g7link.android.clipboard.PhoneClipboard
import app.g7link.android.links.LinkNotifications
import app.g7link.android.media.PcMedia
import app.g7link.android.media.PhoneMedia
import app.g7link.android.R
import app.g7link.android.notifications.PcNotificationPoster
import app.g7link.android.calls.PhoneCalls
import app.g7link.android.companion.PcCompanion
import app.g7link.android.contacts.PhoneContacts
import app.g7link.android.elevated.Elevated
import app.g7link.android.mirror.AppWindows
import app.g7link.android.mirror.MirrorRequests
import app.g7link.android.photos.RecentPhotos
import app.g7link.android.recorder.RecordingsStore
import app.g7link.android.service.ConnectionService
import app.g7link.android.service.PcAutoStart
import app.g7link.android.sms.PhoneSms
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.mic.MicService
import app.g7link.android.mirror.MirrorService
import app.g7link.android.toggles.PhoneToggles
import app.g7link.android.webcam.WebcamRequests
import app.g7link.android.webcam.WebcamService
import app.g7link.core.FfiQueueStatus
import app.g7link.core.Event
import app.g7link.core.EventListener
import app.g7link.core.Link
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.core.TransferStatus
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.agents.AgentsState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * The app's single connection to `g7link-core`. Owns the node, folds
 * its events into [state], feeds it the phone's battery and network
 * changes, and runs commands for the UI.
 */
@androidx.compose.runtime.Stable
class Core(context: Context, internal val scope: CoroutineScope) : EventListener {
    internal val context = context.applicationContext.also { PhoneClipboard.init(it) }
    internal val ringer = Ringer(this.context)
    private val pcNotificationPoster = PcNotificationPoster(this.context)
    internal val pcSpeakerPlayer = PcSpeakerPlayer()
    /** What plays on this phone, for PCs (needs notification access). */
    internal val phoneMedia = PhoneMedia(this.context) { players ->
        syncActiveMediaColor()
        enqueueNotificationOp { it.mediaChanged(players) }
    }
    internal val platform = PhonePlatform(
        this.context,
        ringer,
        phoneMedia,
        onLink = { pc, url -> LinkNotifications.show(this.context, _state.value.nameOf(pc).orEmpty(), url) },
        onMic = { pc ->
            // Asked on Home too, so it's seen with notifications off or while the app is open.
            _state.update { it.copy(micRequestFrom = pc) }
            app.g7link.android.mic.MicRequests.show(this.context, pc, _state.value.nameOf(pc).orEmpty())
            PcAutoStart.tryStart(this.context, PcAutoStart.Kind.MIC, pc)
            true
        },
        onMicStop = { pc -> clearMicRequest(pc) },
        onWatch = { pc, player, title, file ->
            app.g7link.android.media.WatchOffers.show(
                this.context,
                pc,
                _state.value.nameOf(pc).orEmpty(),
                player,
                title,
                file,
            )
        },
        onTask = { pc, task ->
            app.g7link.android.notifications.TaskNotifications.show(
                this.context,
                pc,
                _state.value.nameOf(pc).orEmpty(),
                task,
            )
        },
        calls = { calls },
        contacts = { contacts },
        sms = { sms },
        toggles = { toggles },
        storage = { storage },
        onMirror = { pc, request ->
            MirrorRequests.show(this.context, request, _state.value.nameOf(pc).orEmpty())
        },
        onWebcam = { pc, request ->
            val session = WebcamService.session.value
            if (session.active && session.pcId == pc && WebcamService.hasPermission(this.context)) {
                WebcamService.start(this.context, pc, request.height, request.fps, request.camera)
                true
            } else {
                _state.update { it.copy(webcamRequest = request) }
                WebcamRequests.show(this.context, request, _state.value.nameOf(pc).orEmpty())
                PcAutoStart.tryStart(this.context, PcAutoStart.Kind.WEBCAM, pc)
                true
            }
        },
        appWindows = AppWindows(
            this.context,
            scope,
            open = { pc -> mirrorOpen(pc) },
            nameOf = { pc -> _state.value.nameOf(pc).orEmpty() },
            agentStopped = { pc, session -> node?.mirrorAgentStopped(pc, session) },
        ),
        nameOf = { pc -> _state.value.nameOf(pc).orEmpty() },
        onKeyboardFromPc = { pc, on -> setKeyboardFromPc(pc, on) },
        onLockedInput = { pc, session ->
            scope.launch(Dispatchers.IO) { runCatching { node?.mirrorLocked(pc, session) } }
        },
    )
    internal val storage = PhoneStorage(this.context) { path ->
        enqueueNotificationOp { it.storageChanged(path) }
    }
    internal val toggles = PhoneToggles(
        this.context,
        onChanged = { state ->
            enqueueNotificationOp { node ->
                runCatching { node.togglesChanged(state) }.onFailure { Log.i(TAG, "toggles weren't reported", it) }
            }
        },
        onCapabilitiesChanged = { refreshNotificationAccess() },
    )
    internal val sms = PhoneSms(this.context) {
        enqueueNotificationOp { it.smsChanged(null) }
    }
    internal val calls = PhoneCalls(
        this.context,
        onChange = { call ->
            enqueueNotificationOp { node ->
                runCatching { node.callChanged(call) }.onFailure { Log.i(TAG, "a call wasn't reported", it) }
            }
        },
        onLogChanged = {
            enqueueNotificationOp { it.callLogChanged() }
        },
    )
    internal val contacts = PhoneContacts(this.context) {
        enqueueNotificationOp { it.contactsChanged() }
    }
    internal val photos = RecentPhotos(
        this.context,
        onPhoto = { photo ->
            enqueueNotificationOp { node ->
                runCatching { node.photoTaken(photo) }.onFailure { Log.i(TAG, "a new photo wasn't announced", it) }
            }
        },
        onChanged = {
            enqueueNotificationOp { it.photosChanged() }
        },
    )

    /** What plays on the PCs, in Android's media controls. */
    val pcMedia = PcMedia(
        context = this.context,
        scope = scope,
        onSeedColorChanged = { syncActiveMediaColor() },
        setPcAudio = { pc, volume, muted -> setPcAudio(pc, volume, muted) },
        node = { startJob?.join(); node },
    ) { pc, player, action, position ->
        command { it.mediaCommand(pc, player, action, position) }
    }.also { it.volumeKeys(app.g7link.android.ui.Preferences.isVolumeKeysControlPcEnabled(this.context)) }

    private fun syncActiveMediaColor() {
        val nextColor = phoneMedia.activeSeedColor ?: pcMedia.activeSeedColor
        if (_state.value.activeMediaColor != nextColor) {
            _state.update { if (it.activeMediaColor != nextColor) it.copy(activeMediaColor = nextColor) else it }
        }
        accent.updateMediaColor(nextColor)
    }
    /**
     * Notification changes, in order: a removal must never overtake the post
     * it removes. Runs once the node is up.
     */
    internal val notificationOps = Channel<suspend (G7LinkNode) -> Unit>(Channel.UNLIMITED)

    /**
     * Remote input for PCs, sent one after another: a button's release must
     * never overtake its press (or the PC's button would stay down), nor a
     * laser update its "off".
     */
    internal val remoteOps = Channel<suspend (G7LinkNode) -> Unit>(Channel.UNLIMITED)

    /**
     * Pointer moves and smooth scrolls (QUIC datagrams), never queued behind
     * [remoteOps]' replies. Each kind keeps at most one op here, summing
     * deltas until it runs.
     */
    internal val pointerOps = Channel<suspend (G7LinkNode) -> Unit>(Channel.UNLIMITED)

    internal val opsLock = Any()
    @Volatile internal var isRunning = false

    internal fun enqueueNotificationOp(op: suspend (G7LinkNode) -> Unit) {
        synchronized(opsLock) {
            if (isRunning && node != null) {
                notificationOps.trySend(op)
            }
        }
    }

    internal fun enqueueRemoteOp(op: suspend (G7LinkNode) -> Unit) {
        synchronized(opsLock) {
            if (isRunning && node != null) {
                remoteOps.trySend(op)
            }
        }
    }

    internal fun enqueuePointerOp(op: suspend (G7LinkNode) -> Unit): Boolean =
        synchronized(opsLock) {
            isRunning && node != null && pointerOps.trySend(op).isSuccess
        }

    internal val _state = MutableStateFlow(CoreState())
    internal val _messages = MutableSharedFlow<String>(extraBufferCapacity = 8)

    /** Screenshots and recordings of a PC's screen, taken from this phone. */
    val pcCapture = PcCapture(
        this.context,
        scope,
        node = {
            startJob?.join()
            node
        },
        nameOf = { pcId -> _state.value.nameOf(pcId)?.ifBlank { null } ?: this.context.getString(R.string.your_pc) },
        say = { message -> _messages.tryEmit(message) },
    )
    internal val _queuedNotices = MutableSharedFlow<OfflineQueuedNotice>(extraBufferCapacity = 8)
    internal val _clipSuggestions = MutableSharedFlow<ClipSuggestionNotice>(extraBufferCapacity = 4)
    @Volatile internal var node: G7LinkNode? = null
    @Volatile internal var startJob: Job? = null
    @Volatile internal var runJob: Job? = null
    @Volatile internal var runScope: CoroutineScope? = null
    @Volatile private var networkChange: Job? = null
    internal val lifecycleMutex = Mutex()
    internal val startGuard = StartGuard()
    @Volatile internal var activeStartSeq = 0
    internal val wakeTimers = java.util.concurrent.ConcurrentHashMap<String, Job>()

    @Volatile internal var interactive = false
    internal val interactiveLock = Any()

    @Volatile private var lastBattery: app.g7link.core.Battery? = null
    @Volatile private var lastSignal: SignalSnapshot = SignalSnapshot()
    @Volatile internal var lastReportedBattery: app.g7link.core.Battery? = null

    private fun pushBatteryAndSignal() {
        val base = lastBattery ?: return
        val sig = lastSignal
        val merged = base.copy(
            cellBars = sig.cellBars,
            cellType = sig.cellType,
            wifiBars = sig.wifiBars,
        )
        if (merged != lastReportedBattery) {
            lastReportedBattery = merged
            node?.let { scope.launch { it.updateBattery(merged) } }
        }
    }

    internal val battery = BatteryMonitor(this.context) { battery ->
        lastBattery = battery
        pushBatteryAndSignal()
    }
    internal val signal = SignalMonitor(this.context) { snapshot ->
        val hadWifi = lastSignal.wifiBars != null
        val hasWifi = snapshot.wifiBars != null
        lastSignal = snapshot
        pushBatteryAndSignal()
        if (hadWifi != hasWifi) {
            val reachable = hasWifi || _state.value.awayMode || Tailnet.isUp(this.context)
            scope.launch {
                sendLocalNet()
                if (reachable) runCatching { node?.networkChanged() }
            }
        }
    }
    internal val accent = AccentMonitor(this.context) { seed ->
        node?.let { scope.launch { runCatching { it.updateAccent(seed) } } }
    }
    /** Starts the paired PCs' beacon scan again when Bluetooth comes back on. */
    internal var beaconAdapterWatch: AutoCloseable? = null
    internal val network = NetworkMonitor(this.context) {
        // Network callbacks come in bursts; tell the core once they settle.
        networkChange?.cancel()
        networkChange = scope.launch {
            delay(150)
            sendLocalNet()
            if (lastSignal.wifiBars != null || _state.value.awayMode || Tailnet.isUp(this@Core.context)) {
                node?.networkChanged()
            }
            // A new Wi-Fi network turns wireless debugging off; Elevated turns it back on
            // (on a trusted network), or pauses on one that isn't.
            if (lastSignal.wifiBars != null) Elevated.onNetworkChanged()
        }
    }

    private val localNetLock = Any()
    /** The network the core was last told of, and the node that was told; guarded by [localNetLock]. */
    private var sentLocalNet: Pair<G7LinkNode, LocalNetSnapshot>? = null

    /**
     * Tells the core which network this phone is on, so it can say why a PC is offline: only while one is
     * (it's read again when one goes offline), and only when it changed. Asks the system: not on the main thread.
     */
    internal fun sendLocalNet() {
        // Before Ready the paired PCs aren't in the state yet, and a reason for one would be lost.
        val state = _state.value
        if (state.status !is CoreStatus.Ready || state.devices.none { !it.online }) return
        synchronized(localNetLock) {
            val target = node ?: return
            val net = LocalNetState.read(context) ?: return
            val sent = sentLocalNet
            if (sent != null && sent.first === target && sent.second == net) return
            runCatching { target.setLocalNet(net.kind, net.subnets, net.tailnet, net.allowed) }
                .onSuccess { sentLocalNet = target to net }
                .onFailure { Log.w(TAG, "the core wasn't told of this phone's network", it) }
        }
    }

    // Android drops multicast (local discovery) unless a lock is held. The
    // connection service holds one while paired; this one covers pairing.
    internal val pairingMulticast: WifiManager.MulticastLock? by lazy {
        this.context.getSystemService(WifiManager::class.java)
            ?.createMulticastLock("g7link-pairing")
            ?.apply { setReferenceCounted(false) }
    }

    // Holds a multicast lock while LocalSend LAN interop (UDP 224.0.0.167:53317) is enabled.
    internal val localsendMulticast: WifiManager.MulticastLock? by lazy {
        this.context.getSystemService(WifiManager::class.java)
            ?.createMulticastLock("g7link-localsend")
            ?.apply { setReferenceCounted(false) }
    }

    val state: StateFlow<CoreState> = _state.asStateFlow()

    /** True while a user-facing stream or transfer is active. */
    val busy: StateFlow<Boolean> = combine(
        _state.map { s ->
            s.transfers.any { !it.isFinished() } ||
                s.sendQueue.any { it.status is FfiQueueStatus.Sending || it.status is FfiQueueStatus.Waiting }
        }.distinctUntilChanged(),
        MirrorService.session.map { it.active }.distinctUntilChanged(),
        WebcamService.session.map { it.active || it.connecting }.distinctUntilChanged(),
        MicService.streaming.map { it != null }.distinctUntilChanged(),
        // Phone as speaker: frames arriving, or the PC still has it on
        // (frames stop while the PC is silent, for example a paused song).
        combine(pcSpeakerPlayer.playing, _state.map { it.pcSpeakerRelayOn }) { playing, relayOn ->
            playing || relayOn
        }.distinctUntilChanged(),
    ) { hasTransfers: Boolean, isMirroring: Boolean, isWebcam: Boolean, isMic: Boolean, isSpeaker: Boolean ->
        hasTransfers || isMirroring || isWebcam || isMic || isSpeaker
    }.stateIn(scope, SharingStarted.Eagerly, false)

    /** Short messages for the user (a command failed). */
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    /** Undoable notices emitted when an outbound action is queued for an offline PC. */
    val queuedNotices: SharedFlow<OfflineQueuedNotice> = _queuedNotices.asSharedFlow()

    /** Context action suggestions for newly received clipboard text. */
    val clipSuggestions: SharedFlow<ClipSuggestionNotice> = _clipSuggestions.asSharedFlow()

    data class OfflineQueuedNotice(
        val message: String,
        val queueId: String?,
        val peerId: String?,
    )

    data class ClipSuggestionNotice(
        val message: String,
        val actionLabel: String,
        val suggestion: app.g7link.core.ClipSuggestion,
    )

    data class PcMirrorConfigState(
        val pcId: String,
        val codec: String,
        val width: Int,
        val height: Int,
    )

    /**
     * A packet of a PC's screen: [seq] numbers it from 0 after each config, [timeUs]
     * is the PC's clock when its frame was captured, and [arrivedNs] the phone's
     * (`System.nanoTime`) when it arrived here.
     */
    data class PcMirrorPacket(
        val pcId: String,
        val seq: Long,
        val keyframe: Boolean,
        val timeUs: Long,
        val data: ByteArray,
        val arrivedNs: Long = System.nanoTime(),
    )

    /** What a PC answered when asked to share its screen. */
    enum class PcMirrorStartResult { Started, Denied, Unsupported, Offline }

    /** What a PC's screen stream says besides pictures: it ended, or a notice (`mirror.notice`). */
    sealed interface PcMirrorSignal {
        val pcId: String

        data class Ended(override val pcId: String) : PcMirrorSignal

        data class Notice(override val pcId: String, val notice: app.g7link.core.PcMirrorNoticeKind) : PcMirrorSignal
    }

    private val _pcMirrorSignals = MutableSharedFlow<PcMirrorSignal>(extraBufferCapacity = 8)
    val pcMirrorSignals: SharedFlow<PcMirrorSignal> = _pcMirrorSignals.asSharedFlow()

    internal val _pcMirrorConfig = MutableStateFlow<PcMirrorConfigState?>(null)
    val pcMirrorConfig: StateFlow<PcMirrorConfigState?> = _pcMirrorConfig.asStateFlow()

    @Volatile internal var lastPcMirrorKeyframe: PcMirrorPacket? = null

    fun latestPcMirrorKeyframe(pcId: String): PcMirrorPacket? =
        lastPcMirrorKeyframe?.takeIf { it.pcId == pcId }

    private val _pcMirrorPackets = MutableSharedFlow<PcMirrorPacket>(
        extraBufferCapacity = 32,
        onBufferOverflow = kotlinx.coroutines.channels.BufferOverflow.DROP_OLDEST,
    )
    val pcMirrorPackets: SharedFlow<PcMirrorPacket> = _pcMirrorPackets.asSharedFlow()

    @Volatile internal var lastSensitiveAccess = false
    internal val refreshAccessRunning = java.util.concurrent.atomic.AtomicBoolean(false)
    internal val refreshAccessPending = java.util.concurrent.atomic.AtomicBoolean(false)
    private val lastTransferUiEmitMs = java.util.concurrent.ConcurrentHashMap<String, Long>()

    /** Voice recordings stored on this phone and their delivery status to PCs. */
    val recordings = RecordingsStore(this.context)

    override fun onEvent(event: Event) {
        if (event is Event.Transfer) {
            val transfer = event.transfer
            val isRunningProgress = transfer.status is TransferStatus.Running &&
                transfer.done > 0uL &&
                (transfer.total == 0uL || transfer.done < transfer.total)
            if (isRunningProgress) {
                val now = android.os.SystemClock.elapsedRealtime()
                val prev = lastTransferUiEmitMs[transfer.id] ?: 0L
                val wasRunning = _state.value.transfers.firstOrNull { it.id == transfer.id }?.status is TransferStatus.Running
                if (wasRunning && now - prev < 100L) {
                    return
                }
                lastTransferUiEmitMs[transfer.id] = now
            } else {
                lastTransferUiEmitMs.remove(transfer.id)
            }
        }
        AgentsModel.pcOf(event)?.let { pcId ->
            onAgentEvent(pcId, event)
            return
        }
        val removedName = if (event is Event.DeviceRemoved) _state.value.nameOf(event.id) else null
        // Said once until the PC connects again: it keeps trying, and the core says so once a minute.
        val newlyNeedsUpdate = event is Event.PeerNeedsUpdate &&
            _state.value.device(event.id)?.let { !it.online && !it.needsUpdate } == true
        // A link that's up says so again whenever its round trip changes.
        val newlyOnline = event is Event.LinkChanged && event.link is Link.Online &&
            _state.value.device(event.id)?.online != true
        val newlyOffline = event is Event.LinkChanged && event.link !is Link.Online &&
            _state.value.device(event.id)?.online == true
        if (event.affectsCoreState()) {
            _state.update { it.reduce(event) }
        }
        when (event) {
            is Event.Transfer -> onTransfer(event.transfer)
            is Event.MediaChanged -> {
                val pcName = _state.value.nameOf(event.id).orEmpty()
                pcMedia.update(event.id, pcName, event.players)
            }
            is Event.NotificationPosted -> scope.launch(Dispatchers.Default) {
                val (peer, name) = peerOf(event.id)
                pcNotificationPoster.post(event.id, event.notification, peer, name)
            }
            is Event.NotificationRemoved -> scope.launch(Dispatchers.Default) {
                pcNotificationPoster.cancel(event.id, event.key)
            }
            is Event.NotificationsReset -> scope.launch(Dispatchers.Default) {
                val (peer, name) = peerOf(event.id)
                pcNotificationPoster.reset(event.id, event.items, peer, name)
            }
            is Event.PcAudioFrame -> pcSpeakerPlayer.playFrame(
                event.sampleRate.toInt(),
                event.channels.toInt(),
                event.seq.toInt(),
                event.tsMs.toLong(),
                event.pcm,
                event.device,
            )
            is Event.PcMirrorConfig -> {
                _pcMirrorConfig.value = PcMirrorConfigState(
                    pcId = event.id,
                    codec = event.codec,
                    width = event.width.toInt(),
                    height = event.height.toInt(),
                )
            }
            is Event.PcMirrorFrame -> {
                val pkt = PcMirrorPacket(
                    pcId = event.id,
                    seq = event.seq.toLong(),
                    keyframe = event.keyframe,
                    timeUs = event.timeUs.toLong(),
                    data = event.data,
                )
                if (pkt.keyframe) {
                    lastPcMirrorKeyframe = pkt
                }
                _pcMirrorPackets.tryEmit(pkt)
            }
            is Event.PcMirrorEnded -> {
                if (_pcMirrorConfig.value?.pcId == event.id) {
                    _pcMirrorConfig.value = null
                }
                if (lastPcMirrorKeyframe?.pcId == event.id) {
                    lastPcMirrorKeyframe = null
                }
                _pcMirrorSignals.tryEmit(PcMirrorSignal.Ended(event.id))
            }
            // GNOME asks someone at the PC to allow sharing, or the player's window is gone.
            is Event.PcMirrorNotice -> _pcMirrorSignals.tryEmit(PcMirrorSignal.Notice(event.id, event.notice))
            is Event.PcCapturePrompt -> pcCapture.onPrompt(event.id)
            // Someone at the PC is asked about a folder this phone asked to add: the browse page in front says so.
            is Event.AgentFolderPrompt -> _agentFolderPrompts.tryEmit(app.g7link.android.ui.agents.FolderPrompt(event.id, event.place))
            is Event.PcCaptureRecordEnded -> pcCapture.onRecordingEnded(event.id, event.name)
            // A PC that's gone isn't playing for this phone anymore; it
            // sends what plays when it's back.
            is Event.LinkChanged -> {
                // The network may have changed while it was connected, when nobody asked.
                if (newlyOffline) {
                    scope.launch(Dispatchers.IO) { sendLocalNet() }
                    linkAfterLoss(event.id)
                }
                if (newlyOnline) stopLinkingAfterLoss(event.id)
                if (event.link is Link.Offline) {
                    scope.launch(Dispatchers.Default) {
                        pcMedia.update(event.id, "", emptyList())
                    }
                    pcSpeakerPlayer.stopForPc(event.id)
                    pcCapture.onOffline(event.id)
                    agentsGone(event.id)
                    if (_pcMirrorConfig.value?.pcId == event.id) {
                        _pcMirrorConfig.value = null
                    }
                    if (lastPcMirrorKeyframe?.pcId == event.id) {
                        lastPcMirrorKeyframe = null
                    }
                } else if (event.link is Link.Online) {
                    wakeTimers.remove(event.id)?.cancel()
                    retryWaitingRecordings(event.id)
                    // Plugged into a PC with USB debugging allowed: it can start Elevated.
                    if (newlyOnline && !Elevated.running) scope.launch(Dispatchers.IO) { Elevated.startOverUsb() }
                    scope.launch(Dispatchers.Default) {
                        accent.syncNow()
                    }
                }
            }
            // Its user pressed Try again there.
            is Event.ElevatedRetry -> if (!Elevated.running) scope.launch(Dispatchers.IO) { Elevated.startOverUsb() }
            is Event.DeviceAdded -> ConnectionService.start(context)
            // A PC heard of a new build: the updater checks the feed if it's for this phone.
            is Event.UpdateHint -> (context.applicationContext as? app.g7link.android.G7LinkApplication)
                ?.updater?.onHint(event.channel, event.version)
            // A paired PC has an older G7 Link: its card says so too, until it connects.
            is Event.PeerNeedsUpdate -> if (newlyNeedsUpdate) {
                val name = _state.value.nameOf(event.id).orEmpty().ifEmpty { context.getString(R.string.your_pc) }
                _messages.tryEmit(context.getString(R.string.link_needs_update, name))
            }
            is Event.DeviceRemoved -> {
                wakeTimers.remove(event.id)?.cancel()
                // Paired again later, it asks again until chosen again.
                PcAutoStart.set(context, event.id, false)
                app.g7link.android.ui.Preferences.removeRemoteRoute(context, event.id)
                app.g7link.android.ui.Preferences.removeAgentChoice(context, event.id)
                agentsUnpaired(event.id)
                agentSessionsConsent.forget(event.id)
                forgetBle(event.id)
                scope.launch(Dispatchers.Default) {
                    pcMedia.update(event.id, "", emptyList())
                    pcNotificationPoster.cancelAll(event.id)
                }
                pcSpeakerPlayer.stopForPc(event.id)
                pcCapture.onOffline(event.id)
                agentsGone(event.id)
                if (_pcMirrorConfig.value?.pcId == event.id) {
                    _pcMirrorConfig.value = null
                }
                if (lastPcMirrorKeyframe?.pcId == event.id) {
                    lastPcMirrorKeyframe = null
                }
                val noDevicesRemaining = _state.value.devices.isEmpty()
                PcCompanion.disassociateForRemovedPc(context, event.id, removedName, noDevicesRemaining)
                if (noDevicesRemaining) ConnectionService.stop(context)
            }
            is Event.Paired -> ConnectionService.start(context)
            is Event.ClipboardReceived -> scope.launch(Dispatchers.IO) { onClipboardReceived(event.id) }
            is Event.ClipboardHistoryChanged -> scope.launch(Dispatchers.IO) {
                refreshClipboardHistory()
                refreshTimeline()
            }
            is Event.TimelineChanged -> scope.launch(Dispatchers.IO) { refreshTimeline() }
            is Event.LocalSendChanged -> scope.launch(Dispatchers.IO) { syncLocalSendState() }
            is Event.QueueChanged -> refreshSendQueue()
            is Event.BleKeysChanged -> node?.let { current -> scope.launch(Dispatchers.IO) { syncBeaconKeys(current) } }
            is Event.BleOutbound -> app.g7link.android.ble.PcBleLink.outbound(event.endpoint)
            is Event.QueueDroppedOnUnpair -> {
                if (event.droppedCount > 0u) {
                    val name = event.deviceName.ifBlank { context.getString(R.string.your_pc) }
                    _messages.tryEmit(
                        context.getString(
                            R.string.send_queue_dropped_unpair,
                            event.droppedCount.toInt(),
                            name,
                        ),
                    )
                }
                refreshSendQueue()
            }
            else -> {}
        }
    }

    // ---- Send Queue ----

    internal val refreshQueueRunning = java.util.concurrent.atomic.AtomicBoolean(false)
    internal val refreshQueuePending = java.util.concurrent.atomic.AtomicBoolean(false)

    // ---- Clipboard ----

    @Volatile internal var lastAutoSentClip: Pair<String, String?>? = null
    @Volatile internal var lastAutoSentAtMs: Long = 0L

    /** What a clipboard send came to; [message] is what to tell the user. */
    sealed interface ClipSend {
        val message: String

        /** On these PCs' clipboards now (any others it went to queued it). */
        data class Sent(val pcIds: List<String>, override val message: String) : ClipSend

        /** Waiting in the send queue until the PC is back. */
        data class Queued(override val message: String) : ClipSend

        data class Failed(override val message: String) : ClipSend
    }

    // ---- The touchpad's connection: Auto, the network or Bluetooth ----

    /** Each PC's Bluetooth bring-up for the touchpad ([setUpBluetooth]). */
    internal val bleSetups = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** The Remote screen's hold on each PC's link, renewed while it shows ([remoteShown]). */
    internal val bleHolds = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** When each PC was last asked to keep a link. */
    internal val bleHoldAsked = java.util.concurrent.ConcurrentHashMap<String, Long>()

    /** How often background renewals look for each PC's window, after tries that came to nothing. */
    internal val bleBackoffs = java.util.concurrent.ConcurrentHashMap<String, BleBackoff>()

    /** PCs that keep a link for this phone until it lets go (or their lease ends). */
    internal val bleHeld: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** PCs that said yes to Bluetooth since the core started: with no network, their window can still be found. */
    internal val bleAllowedBy: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /** The looks for each PC over Bluetooth after its session ended ([linkAfterLoss]). */
    internal val bleLossLooks = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** How soon each PC is looked for again after another loss, when the looks came to nothing. */
    internal val bleLossBackoffs = java.util.concurrent.ConcurrentHashMap<String, BleBackoff>()

    /** Tells the core whether each PC's touchpad shows, newest only. */
    internal val remoteActive = LatestValueSender<String, Boolean>(
        scope = scope,
        onError = { Log.w(TAG, "the touchpad's state didn't reach the core", it) },
    ) send@{ id, on ->
        startJob?.join()
        val current = node ?: return@send
        current.setRemoteActive(id, on)
    }

    /** One at a time, so a quick open and close can't land out of order. */
    internal val discoveryPace = Dispatchers.IO.limitedParallelism(1)

    internal val pendingMoves = DeltaCoalescer(limit = MAX_MOVE_DELTA)
    internal val pendingScrolls = DeltaCoalescer(limit = MAX_SCROLL_DELTA)

    /**
     * PCs whose caret or focus this phone just moved (a click, a key such as
     * an arrow, Enter or a paste): in a field it can't read, what the typing
     * box holds may no longer match.
     */
    val pcCaretMoved: SharedFlow<String> get() = _pcCaretMoved
    internal val _pcCaretMoved = MutableSharedFlow<String>(extraBufferCapacity = 8)

    /** App icons from the PCs, by "pcId/key": a key names one icon, so a changed icon has a new key. */
    internal val pcAppIcons = LruCache<String, Bitmap>(PcAppIcons.IN_MEMORY)

    // ---- Agents (docs/protocol/agents.md) ----

    internal val _agents = MutableStateFlow<Map<String, AgentsState>>(emptyMap())

    /**
     * Each PC's agent threads and the sessions started on it outside G7, by PC,
     * in memory only. Kept apart from [state] so streaming text redraws only
     * the thread on screen.
     */
    val agents: StateFlow<Map<String, AgentsState>> = _agents.asStateFlow()

    /** The thread whose screen is in front (PC, thread): its notifications wait. */
    @Volatile internal var agentForeground: Pair<String, String>? = null

    /** The followed session whose view is in front (PC, session). */
    @Volatile internal var agentSessionForeground: Pair<String, String>? = null

    /** Threads this phone started, opened or replied to ("pc/thread"): their working notification shows. */
    internal val agentFollowed: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    internal val _agentKeptSessions = MutableStateFlow<Set<String>>(emptySet())

    /**
     * Sessions the user keeps in the status bar ("pc/session"), in memory only:
     * a Live Update while they work, until Stop following, until they end or go,
     * or until the PC goes away.
     */
    val agentKeptSessions: StateFlow<Set<String>> = _agentKeptSessions.asStateFlow()

    /** The thread each PC should send this phone's text for; absent for none. */
    internal val agentWatchWanted = java.util.concurrent.ConcurrentHashMap<String, String>()
    internal val agentWatchLock = Mutex()
    internal val agentRereads = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** The session each PC should send this phone's items for; absent for none. */
    internal val agentSessionWatchWanted = java.util.concurrent.ConcurrentHashMap<String, String>()
    internal val agentSessionWatchLock = Mutex()

    /** Whether a sessions request may go out unasked (it would make the PC prompt otherwise). */
    internal val agentSessionsConsent = app.g7link.android.ui.agents.SessionsConsent(
        object : app.g7link.android.ui.agents.SessionsConsent.Store {
            override fun allowedBefore(pcId: String): Boolean = app.g7link.android.ui.Preferences.agentSessionsAllowed(context, pcId)

            override fun setAllowedBefore(pcId: String, allowed: Boolean) =
                app.g7link.android.ui.Preferences.setAgentSessionsAllowed(context, pcId, allowed)
        },
    )

    /**
     * What each PC last said of itself (contract §V4.4): someone at it, locked,
     * in Do Not Disturb, and which of this phone's threads are on its screen.
     * For one thing only: holding a notification for a thread you're reading on
     * the PC, and the "open on <PC>" line. Stale after its `untilMs`.
     */
    internal val _agentPresence = MutableStateFlow<Map<String, app.g7link.android.ui.agents.PcPresence>>(emptyMap())
    val agentPresence: StateFlow<Map<String, app.g7link.android.ui.agents.PcPresence>> = _agentPresence.asStateFlow()

    /** Per PC: lets go of held notices when its presence lapses without a word. */
    internal val agentPresenceLapses = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** The thread or session screen in front (PC, thread, session), said to its PC every 30 s while it shows. */
    internal var agentViewingNow: Triple<String, String?, String?>? = null
    internal var agentViewingBeat: Job? = null
    internal val agentViewingLock = Any()

    /**
     * What a thread screen shows beside its PC (contract §V9.1), by
     * "pc/thread": said with the view; none is the thread itself.
     */
    internal val agentBesidePanes = java.util.concurrent.ConcurrentHashMap<String, app.g7link.core.AgentPane>()

    /** A PC switching what this phone shows beside it (`Event.AgentBeside`): the thread screen in front follows it. */
    internal val _agentBesideAsks = MutableSharedFlow<app.g7link.android.ui.agents.BesideAsk>(
        extraBufferCapacity = 4,
        onBufferOverflow = kotlinx.coroutines.channels.BufferOverflow.DROP_OLDEST,
    )
    val agentBesideAsks: SharedFlow<app.g7link.android.ui.agents.BesideAsk> = _agentBesideAsks.asSharedFlow()

    /** A PC asking its user about a folder this phone asked to add (`Event.AgentFolderPrompt`): the browse page waiting on it says "Approve on <PC>". */
    private val _agentFolderPrompts = MutableSharedFlow<app.g7link.android.ui.agents.FolderPrompt>(
        extraBufferCapacity = 4,
        onBufferOverflow = kotlinx.coroutines.channels.BufferOverflow.DROP_OLDEST,
    )
    val agentFolderPrompts: SharedFlow<app.g7link.android.ui.agents.FolderPrompt> = _agentFolderPrompts.asSharedFlow()

    /** Reading a PC's threads and sessions after its catalog arrives, once at a time per PC. */
    internal val agentRefreshes = java.util.concurrent.ConcurrentHashMap<String, Job>()
    internal val agentSessionRefreshes = java.util.concurrent.ConcurrentHashMap<String, Job>()

    // ---- Agents: history, undo, saved threads and held messages (contract §U7, §U8) ----

    /** Reading a thread's turns and their first files, once at a time per thread ("pc/thread"). */
    internal val agentTurnReads = java.util.concurrent.ConcurrentHashMap<String, Job>()

    /** A short message at the bottom of the app's screen. */
    fun say(message: String) {
        _messages.tryEmit(message)
    }

    // ---- Deck (phone -> PC) ----

    enum class DeckPressResult { Ok, Denied, Offline, NotFound, Failed }

    /** What a PC's audio should become; newer fields replace older ones. */
    internal data class PcAudioRequest(val relay: UByte?, val volume: UByte?, val muted: Boolean?) {
        fun then(newer: PcAudioRequest) = PcAudioRequest(
            relay = newer.relay ?: relay,
            volume = newer.volume ?: volume,
            muted = newer.muted ?: muted,
        )
    }

    /** Sends each PC only its latest audio settings: a dragged slider never queues up requests. */
    internal val audioSender = LatestValueSender<String, PcAudioRequest>(
        scope = scope,
        merge = PcAudioRequest::then,
        onError = { Log.w(TAG, "PC audio not set", it) },
    ) send@{ id, request ->
        val node = node ?: return@send
        if (request.relay != null) sendPcAudio(node, id, request.relay, null)
        if (request.volume != null || request.muted != null) sendPcAudio(node, id, request.volume, request.muted)
    }

    /** Runs a command on the node, turning errors into a message for [say]. */
    internal fun command(say: (String) -> Unit = { _messages.tryEmit(it) }, block: suspend (G7LinkNode) -> Unit) {
        scope.launch {
            startJob?.join()
            val node = node ?: return@launch
            try {
                block(node)
            } catch (e: G7LinkException) {
                say(describe(e))
            }
        }
    }

    internal fun describe(e: G7LinkException): String = when (e) {
        is G7LinkException.Offline -> context.getString(R.string.error_not_connected)
        is G7LinkException.NotPaired -> context.getString(R.string.error_not_paired)
        is G7LinkException.Timeout -> context.getString(R.string.error_timed_out)
        is G7LinkException.Unsupported -> context.getString(R.string.error_unsupported)
        // Too much in flight on the PC: worth trying again shortly.
        is G7LinkException.Busy -> context.getString(R.string.error_busy)
        is G7LinkException.QueueFull -> e.reason.ifBlank { context.getString(R.string.send_queue_full) }
        else -> context.getString(R.string.error_generic)
    }

    enum class RemoteAccess { Allowed, Denied, Offline, Unsupported }

    internal companion object {
        const val TAG = "G7Link"
        /** The protocol's bounds on one pointer move and one scroll (`remote::MAX_MOVE_DELTA`, `MAX_SCROLL_DELTA`). */
        const val MAX_MOVE_DELTA = 4000f
        const val MAX_SCROLL_DELTA = 200f
    }
}
