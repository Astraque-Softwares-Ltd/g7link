// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.webcam.WebcamRequest
import app.g7link.core.ClipboardHistoryEntry
import app.g7link.core.DiscoveredDevice
import app.g7link.core.Event
import app.g7link.core.Feature
import app.g7link.core.FfiQueueItem
import app.g7link.core.FfiQueueKind
import app.g7link.core.FfiQueueStatus
import app.g7link.core.BleUseState
import app.g7link.core.Link
import app.g7link.core.LocalSendPeer
import app.g7link.core.PairedDevice
import app.g7link.core.PairingFailure
import app.g7link.core.PcClipKind
import app.g7link.core.PowerLevel
import app.g7link.core.RemotePath
import app.g7link.core.RemoteRoute
import app.g7link.core.RouteState
import app.g7link.core.TextFieldState
import app.g7link.core.TimelineEntry
import app.g7link.core.Transfer
import app.g7link.core.WhyOffline

/**
 * What a PC last said its clipboard got (`clip.changed`): [preview] is the
 * text's first line when that PC sends this phone what it copies, and [at]
 * when it arrived (ms since the Unix epoch).
 */
@androidx.compose.runtime.Immutable
data class PcClipNotice(val kind: PcClipKind, val preview: String?, val at: Long)

/** An item in the persistent outbound Send Queue as rendered by the UI. */
@androidx.compose.runtime.Immutable
data class QueueItemUi(
    val id: String,
    val peerId: String,
    val peerName: String,
    val kind: FfiQueueKind,
    val title: String,
    val detail: String,
    val totalBytes: Long,
    val bytesDone: Long = 0L,
    val filesTotal: Int = 0,
    val filesDone: Int = 0,
    val createdAtMs: Long,
    val expiresAtMs: Long,
    val attempts: Int,
    val status: FfiQueueStatus,
    val error: String?,
    val activeTransferId: String? = null,
)

internal fun FfiQueueKind.isFileBacked(): Boolean = when (this) {
    FfiQueueKind.FILES,
    FfiQueueKind.FOLDER,
    FfiQueueKind.HANDOFF_DOCUMENT,
    FfiQueueKind.RECORDING,
    -> true
    FfiQueueKind.CLIPBOARD,
    FfiQueueKind.CLIPBOARD_IMAGE,
    FfiQueueKind.LINK,
    FfiQueueKind.TASK_NOTIFY,
    FfiQueueKind.CAMERA_REQUEST,
    -> false
}

/** Normalizes multi-line queue titles to a single clean line for display. */
fun formatQueueItemTitle(title: String, fallback: String, maxChars: Int = 44): String {
    val singleLine = title
        .replace("\r\n", " ")
        .replace('\n', ' ')
        .replace('\r', ' ')
        .replace(Regex("\\s+"), " ")
        .trim()
    if (singleLine.isEmpty()) {
        return fallback
    }
    return if (singleLine.length > maxChars && maxChars > 3) {
        singleLine.take(maxChars - 3).trimEnd() + "..."
    } else {
        singleLine
    }
}

internal fun FfiQueueItem.toUi(): QueueItemUi = QueueItemUi(
    id = id,
    peerId = deviceId,
    peerName = deviceName,
    kind = kind,
    title = title,
    detail = detail,
    totalBytes = bytesTotal.toLong().coerceAtLeast(0L),
    bytesDone = bytesDone.toLong().coerceAtLeast(0L),
    filesTotal = filesTotal.toInt().coerceAtLeast(0),
    filesDone = filesDone.toInt().coerceAtLeast(0),
    createdAtMs = createdAt * 1000L,
    expiresAtMs = expiresAt * 1000L,
    attempts = attempts.toInt(),
    status = status,
    error = when (val s = status) {
        is FfiQueueStatus.Failed -> s.error
        is FfiQueueStatus.Expired -> s.error
        else -> null
    },
    activeTransferId = if (kind.isFileBacked()) id else null,
)

/** Whether the core is running. */
sealed interface CoreStatus {
    data object Starting : CoreStatus
    data class Ready(val deviceId: String) : CoreStatus
    data class Failed(val message: String) : CoreStatus
}

/** The pairing screen's state. */
sealed interface PairingState {
    data object Idle : PairingState
    /** Joining a PC from a scanned QR code. */
    data object Joining : PairingState
    /** Dialing a nearby PC that is in pairing mode. */
    data class Connecting(val peer: String) : PairingState
    /** Both screens show this code; the user confirms it matches. */
    data class Comparing(val peer: String, val code: String) : PairingState
    /** This user confirmed; waiting for the other device. */
    data class Confirmed(val peer: String, val code: String) : PairingState
    data class Paired(val name: String) : PairingState
    data class Failed(val failure: PairingFailure) : PairingState
}

/** Wake-on-LAN progress for an offline PC. */
enum class WakeState {
    Idle,
    /** Magic packets sent; waiting up to ~60 s for the PC to connect. */
    Waking,
    /** ~60 s passed without the PC connecting; show what to check. */
    TimedOut,
}

/** How far bringing up Bluetooth for the touchpad got ([Core.useBluetooth]). */
enum class BleSetup {
    /** Asking the PC to keep a link. */
    Starting,

    /** The PC asks its user; waiting for the answer. */
    Asking,

    /** The PC opened its connect window: finding it and connecting. */
    Connecting,

    /** A link is up. */
    Linked,

    /** Not allowed yet, and nothing was asked: the PC's switch is off. */
    NotAllowed,

    /** The PC's user said Not now. */
    Declined,

    /** The PC has no Bluetooth it can link with (or it's off there). */
    Unavailable,

    /** Another phone holds the PC's one link. */
    Busy,

    /** The PC's window was open (or the PC didn't say), and its tag was never seen. */
    OutOfRange,

    /** The PC was found, but the link didn't come up (connecting, its service or the handshake failed). */
    CouldntConnect,

    /** The PC opened its windows for this phone lately: it opens one again in a few minutes. */
    Later,

    /** No network and no link: there's nothing to ask the PC over. */
    NoPath,

    /** Asking the PC went wrong (it didn't answer in time, say). */
    Failed,
}

/** Where a `ble.use` answer other than "open" leaves the bring-up; [asked] when the PC could ask its user. */
internal fun bleSetupAfter(state: BleUseState, asked: Boolean): BleSetup = when (state) {
    BleUseState.LINKED -> BleSetup.Linked
    BleUseState.OPEN -> BleSetup.Connecting
    // Still asking: the PC's user left its prompt for a minute.
    BleUseState.ASKING -> BleSetup.NotAllowed
    BleUseState.OFF -> if (asked) BleSetup.Declined else BleSetup.NotAllowed
    BleUseState.UNAVAILABLE -> BleSetup.Unavailable
    BleUseState.BUSY -> BleSetup.Busy
}

/** A paired device as the UI shows it. */
@androidx.compose.runtime.Immutable
data class Device(
    val id: String,
    val name: String,
    val kind: app.g7link.core.DeviceKind,
    val model: String?,
    /** "linux" for a Linux PC, as its `DeviceInfo` says. */
    val os: String = "",
    /** The PC's own words for its system, "Ubuntu 26.04.1 LTS (7.0.0-44-generic)", cut short on receipt. */
    val osVersion: String = "",
    /** A Linux PC's distribution, a listed token ("ubuntu"); null for another PC or one without a mark. */
    val distro: String? = null,
    val accent: UInt? = null,
    val pairedAt: Long,
    val link: Link,
    val canWake: Boolean = false,
    val wakeState: WakeState = WakeState.Idle,
    /** Whether this phone reconnects to it by itself; off after "Stop reconnecting". */
    val reconnect: Boolean = true,
    val battery: app.g7link.core.Battery? = null,
    val power: PowerLevel = PowerLevel.NOT_APPLICABLE,
    val features: List<Feature> = emptyList(),
    val deckLayout: app.g7link.core.DeckLayout? = null,
    val deckState: app.g7link.core.DeckState? = null,
    /** Whether this PC is allowed to browse this phone's storage in its file manager (off by default). */
    val storageEnabled: Boolean = false,
    /** Whether this PC may ask for this phone's microphone (on by default). */
    val micEnabled: Boolean = true,
    /** Whether agents on this PC may use the apps this phone's user is building (on by default; each thread asks). */
    val agentApps: Boolean = true,
    /** Whether this phone may play its media on this PC over Bluetooth (off by default; the PC keeps the same). */
    val btMedia: Boolean = false,
    /** Whether this phone and this PC may use Bluetooth when they share no network (off by default). */
    val bleLink: Boolean = false,
    /** A Bluetooth link with this PC is up. */
    val bleLinked: Boolean = false,
    /** The touchpad's way to this PC, as picked on this phone (Auto until picked). */
    val route: RemoteRoute = RemoteRoute.AUTO,
    /** The path the touchpad's input takes now; null when neither is up. */
    val activePath: RemotePath? = null,
    /** The picked route's path is down and input takes the other. */
    val fallback: Boolean = false,
    /** Round trips over the network and over the Bluetooth link, in ms, once measured. */
    val sessionRttMs: UInt? = null,
    val bleRttMs: UInt? = null,
    /** The PC takes the touchpad over Bluetooth by choice (`ble.remote`): its connection can be picked. */
    val bleRemote: Boolean = false,
    /** How bringing up Bluetooth for the touchpad last went; null when it hasn't run. */
    val bleSetup: BleSetup? = null,
    /** It tried to connect with an older G7 Link: it needs an update first. Cleared once it connects. */
    val needsUpdate: Boolean = false,
    /** Why it's offline, as the core last judged it; null while it's connected or no reason is known. */
    val why: WhyOffline? = null,
) {
    /** A paired phone or tablet rather than a PC. */
    val isAndroid: Boolean
        get() = kind == app.g7link.core.DeviceKind.PHONE || kind == app.g7link.core.DeviceKind.TABLET

    val online: Boolean get() = link is Link.Online

    /** The touchpad and keyboard reach this PC: over the network, or the Bluetooth link. */
    val inputReachable: Boolean get() = online || bleLinked

    /** Whether a feature works with this device now (the capability matrix). */
    fun has(feature: String): Boolean =
        features.any { it.id == feature && it.status is app.g7link.core.FeatureStatus.Available }

    /** Whether a feature works at all now, fully or in a limited form (e.g. send by tap only). */
    fun usable(feature: String): Boolean =
        features.any {
            it.id == feature &&
                (it.status is app.g7link.core.FeatureStatus.Available || it.status is app.g7link.core.FeatureStatus.Partial)
        }

    /**
     * The PC runs the agent host (`agent.host`). Whether this phone may use it is
     * the PC's to say (its `agents` switch), so the entry shows before that.
     */
    val offersAgents: Boolean
        get() = features.any { it.id == AGENTS_FEATURE && it.status !is app.g7link.core.FeatureStatus.Unsupported }
}

/** The output a PC's deck state lists while it plays its sound on this phone. */
const val PHONE_SPEAKER_OUTPUT = "g7link:phone_speaker"

/** The device toggle that lets this phone play its media on a PC over Bluetooth. */
const val BT_MEDIA_TOGGLE = "bt_media"
const val BLE_LINK_TOGGLE = "ble_link"

/** Agents on a PC use the apps this phone's user is building (`AGENT_APPS_TOGGLE` in the core). */
const val AGENT_APPS_TOGGLE = "agent_apps"

/** The capability matrix's row for a PC's coding agents (`agent.host` there, `agent.remote` here). */
const val AGENTS_FEATURE = "input.agents"

private val deviceOrder: Comparator<Device> =
    compareByDescending<Device> { it.online }.thenBy { it.pairedAt }

/** Everything the UI renders, folded from core events. */
@androidx.compose.runtime.Immutable
data class CoreState(
    val status: CoreStatus = CoreStatus.Starting,
    /** Paired devices, online first then in pairing order. */
    val devices: List<Device> = emptyList(),
    val discovered: List<DiscoveredDevice> = emptyList(),
    val pairing: PairingState = PairingState.Idle,
    /** ID of the device making this phone ring, or null. */
    val ringingPeer: String? = null,
    val ringingDevices: Set<String> = emptySet(),
    /** PCs where what has the focus takes text: the remote's keyboard opens for them. */
    val pcTextFocus: Set<String> = emptySet(),
    /** The field that has the focus on each PC whose typing box is open, by PC. */
    val pcTextState: Map<String, TextFieldState> = emptyMap(),
    /** What each connected PC's clipboard last got, by PC: the remote offers to paste it. */
    val pcClip: Map<String, PcClipNotice> = emptyMap(),
    /** Whether the user let G7 Link read notifications (to mirror them). */
    val notificationAccess: Boolean = false,
    /** Whether Android lets G7 Link reach the local network (Android 17). */
    val localNetwork: Boolean = true,
    /** Whether the Elevated helper runs (wireless debugging). */
    val elevated: Boolean = false,
    /** Whether the user turned on control from the PC (the accessibility service). */
    val inputAccess: Boolean = false,
    /** Whether a paired PC tried to inject mouse/keyboard input while input access is off. */
    val remoteInputRequested: Boolean = false,
    /** Whether the user let G7 Link read and send texts (for PCs). */
    val smsAccess: Boolean = false,
    /** Whether the user let G7 Link follow and answer calls (to show them on PCs). */
    val callAccess: Boolean = false,
    /** Whether the user let G7 Link read contacts (for PCs). */
    val contactsAccess: Boolean = false,
    /** Whether the user let G7 Link see the phone's photos (to show them on PCs). */
    val photoAccess: Boolean = false,
    /** Whether Android 14+ "Select photos and videos" partial access is active. */
    val photoPartialAccess: Boolean = false,
    /** Whether Android lets G7 Link run unrestricted in the background. */
    val backgroundUnrestricted: Boolean = true,
    /** Whether Companion Device Manager association is active for waking when a PC BLE beacon is nearby. */
    val companionAssociated: Boolean = false,
    /** Whether the user allowed Do Not Disturb / silent mode control from a PC. */
    val dndAccess: Boolean = false,
    /** Whether the user allowed screen brightness changes from a PC. */
    val writeSettingsAccess: Boolean = false,
    /** Whether Android "All files access" (`MANAGE_EXTERNAL_STORAGE`) is granted. */
    val storageAllFilesAccess: Boolean = false,
    /** Names of folders picked with the Storage Access Framework (when All files access is off). */
    val storageSafFolders: List<String> = emptyList(),
    /** ID of a paired PC that asked to browse this phone's storage while `storage` is off. */
    val storageRequestedFrom: String? = null,
    /** Pending request from a paired PC asking to use this phone's camera as a webcam. */
    val webcamRequest: WebcamRequest? = null,
    /** ID of a paired PC asking for this phone's microphone, until the user answers. */
    val micRequestFrom: String? = null,
    /** File transfers, newest first (running ones and the latest finished). */
    val transfers: List<Transfer> = emptyList(),
    /** Persistent outbound send queue items waiting to send, sending, failed, or expired. */
    val sendQueue: List<QueueItemUi> = emptyList(),
    /** Whether the encrypted local clipboard history is enabled. */
    val clipboardHistoryEnabled: Boolean = true,
    /** The last 50 clips exchanged with paired PCs (pinned first, then newest first). */
    val clipboardHistory: List<ClipboardHistoryEntry> = emptyList(),
    /** Recent timeline entries (first page, newest first). */
    val timeline: List<TimelineEntry> = emptyList(),
    /** Total matching entries in the local timeline. */
    val timelineTotal: UInt = 0u,
    /** Whether more timeline pages exist beyond `timeline`. */
    val timelineHasMore: Boolean = false,
    /** Timeline auto-purge retention in days (`0` = keep up to the entry cap regardless of age). */
    val timelineRetentionDays: UInt = 90u,
    /** Number of received-file transfer records kept in local history. */
    val receivedFileRecords: Int = 0,
    /** Number of temporary Continuity Camera / clipboard image files in the phone's cache. */
    val cachedPhotoFiles: Int = 0,
    /** Number of temporary MMS staging files in the phone's cache. */
    val cachedMmsFiles: Int = 0,
    /** Whether LocalSend LAN interop is enabled (off by default). */
    val localsendEnabled: Boolean = false,
    /** Whether staying connected over mobile data (LTE/5G) or relay when away from Wi-Fi is enabled. */
    val awayMode: Boolean = false,
    /** Nearby LocalSend devices discovered on the LAN. */
    val localsendPeers: List<LocalSendPeer> = emptyList(),
    /** IDs of paired PCs currently typing on this phone without mirroring. */
    val keyboardFromPc: Set<String> = emptySet(),
    /** Vibrant seed color (`0xRRGGBB`) extracted from currently playing phone or PC media artwork. */
    val activeMediaColor: UInt? = null,
) {
    fun device(id: String): Device? = devices.firstOrNull { it.id == id }

    /**
     * Whether a connected PC has "Phone as speaker" on: its deck state lists
     * this phone as an output. The PC stops sending audio during silence, so
     * this stays true across pauses where no frames arrive.
     */
    val pcSpeakerRelayOn: Boolean
        get() = devices.any { d ->
            d.online && d.deckState?.outputDevices?.any { it.id == PHONE_SPEAKER_OUTPUT } == true
        }

    fun nameOf(id: String): String? =
        device(id)?.name
            ?: discovered.firstOrNull { it.id == id }?.name
            ?: localsendPeers.firstOrNull { it.id == id }?.alias

    fun withDevices(
        paired: List<PairedDevice>,
        storageAllowed: Set<String> = emptySet(),
        micOff: Set<String> = emptySet(),
        btMediaOn: Set<String> = emptySet(),
        bleLinkOn: Set<String> = emptySet(),
        agentAppsOff: Set<String> = emptySet(),
    ): CoreState {
        val prevById = devices.associateBy { it.id }
        return copy(
            devices = paired.map { p ->
                val prev = prevById[p.id]
                p.toDevice().copy(
                    deckLayout = prev?.deckLayout,
                    deckState = prev?.deckState,
                    storageEnabled = if (p.id in storageAllowed) true else prev?.storageEnabled ?: false,
                    micEnabled = p.id !in micOff,
                    btMedia = p.id in btMediaOn,
                    bleLink = p.id in bleLinkOn,
                    agentApps = p.id !in agentAppsOff,
                    route = prev?.route ?: RemoteRoute.AUTO,
                )
            }.sortedWith(deviceOrder),
        )
    }

    /** The touchpad's [routes] as this phone keeps them, and what the core says of each ([states]). */
    fun withRoutes(routes: Map<String, RemoteRoute>, states: Map<String, RouteState>): CoreState {
        val routed = routes.entries.fold(this) { state, (id, route) -> state.withRoute(id, route) }
        return states.entries.fold(routed) { state, (id, routeState) -> state.withRouteState(id, routeState) }
    }

    fun withRoute(id: String, route: RemoteRoute): CoreState = update(id) { it.copy(route = route) }

    /** What the core says of [id]'s touchpad paths. The route is this phone's own ([withRoute]). */
    fun withRouteState(id: String, state: RouteState): CoreState = update(id) {
        it.copy(
            activePath = state.active,
            fallback = state.fallback,
            sessionRttMs = state.sessionRttMs,
            bleRttMs = state.bleRttMs,
            bleRemote = state.bleRemote,
            bleLinked = state.bleLinked,
        )
    }

    fun withBleSetup(id: String, setup: BleSetup?): CoreState = update(id) { it.copy(bleSetup = setup) }

    fun withWakeState(id: String, state: WakeState): CoreState =
        update(id) { it.copy(wakeState = state) }

    fun withMicEnabled(id: String, enabled: Boolean): CoreState =
        update(id) { it.copy(micEnabled = enabled) }.copy(
            micRequestFrom = if (!enabled && micRequestFrom == id) null else micRequestFrom,
        )

    fun withBtMedia(id: String, on: Boolean): CoreState = update(id) { it.copy(btMedia = on) }

    fun withBleLink(id: String, on: Boolean): CoreState = update(id) { it.copy(bleLink = on) }

    fun withAgentApps(id: String, on: Boolean): CoreState = update(id) { it.copy(agentApps = on) }

    fun withStorageEnabled(id: String, enabled: Boolean): CoreState =
        update(id) { it.copy(storageEnabled = enabled) }.copy(
            storageRequestedFrom = if (enabled && storageRequestedFrom == id) null else storageRequestedFrom,
        )

    val ringingFrom: String? get() = ringingPeer?.let { nameOf(it).orEmpty() }

    fun withDevicesOffline(): CoreState = copy(
        ringingPeer = null,
        ringingDevices = emptySet(),
        devices = devices.map { d ->
            // With the core stopped, no path is up and no Bluetooth link either.
            val stopped = d.copy(
                bleLinked = false,
                activePath = null,
                fallback = false,
                sessionRttMs = null,
                bleRttMs = null,
                bleSetup = null,
                // Nothing judges it anymore.
                why = null,
            )
            if (d.online) stopped.copy(link = Link.Offline(System.currentTimeMillis() / 1000L), wakeState = WakeState.Idle) else stopped
        }.sortedWith(deviceOrder),
        keyboardFromPc = emptySet(),
        pcClip = emptyMap(),
        micRequestFrom = null,
    )

    /** Folds one core event into the state. */
    fun reduce(event: Event): CoreState = when (event) {
        is Event.DeviceAdded -> {
            val device = event.device.toDevice()
            copy(devices = (devices.filterNot { it.id == device.id } + device).sortedWith(deviceOrder))
        }
        is Event.DeviceRemoved -> copy(
            devices = devices.filterNot { it.id == event.id },
            sendQueue = sendQueue.filterNot { it.peerId == event.id },
            ringingPeer = ringingPeer?.takeUnless { it == event.id },
            ringingDevices = ringingDevices - event.id,
            pcTextFocus = pcTextFocus - event.id,
            pcTextState = pcTextState - event.id,
            pcClip = pcClip - event.id,
            storageRequestedFrom = if (storageRequestedFrom == event.id) null else storageRequestedFrom,
            webcamRequest = if (webcamRequest?.pcId == event.id) null else webcamRequest,
            micRequestFrom = if (micRequestFrom == event.id) null else micRequestFrom,
            keyboardFromPc = keyboardFromPc - event.id,
        )
        is Event.LinkChanged -> {
            val prev = device(event.id)
            if (prev == null) {
                this
            } else {
                val oldLink = prev.link
                val newLink = event.link
                if (oldLink is Link.Online && newLink is Link.Online &&
                    oldLink.relayed == newLink.relayed &&
                    oldLink.usb == newLink.usb &&
                    oldLink.tailnet == newLink.tailnet &&
                    (oldLink.rttMs >= 1u) == (newLink.rttMs >= 1u) &&
                    kotlin.math.abs(oldLink.rttMs.toInt() - newLink.rttMs.toInt()) < 3 &&
                    prev.wakeState == WakeState.Idle
                ) {
                    this
                } else {
                    val onlineChanged = (oldLink is Link.Online) != (newLink is Link.Online)
                    update(event.id) {
                        it.copy(
                            link = newLink,
                            wakeState = if (newLink is Link.Online) WakeState.Idle else it.wakeState,
                            needsUpdate = it.needsUpdate && newLink !is Link.Online,
                            why = it.why.takeUnless { newLink is Link.Online },
                            // With a network back there's something to ask the PC over again.
                            bleSetup = it.bleSetup.takeUnless { setup -> newLink is Link.Online && setup == BleSetup.NoPath },
                        )
                    }.let { updated ->
                        updated.copy(
                            devices = if (onlineChanged) updated.devices.sortedWith(deviceOrder) else updated.devices,
                            keyboardFromPc = if (newLink is Link.Offline) updated.keyboardFromPc - event.id else updated.keyboardFromPc,
                            pcTextFocus = if (newLink is Link.Offline) updated.pcTextFocus - event.id else updated.pcTextFocus,
                            pcTextState = if (newLink is Link.Offline) updated.pcTextState - event.id else updated.pcTextState,
                            pcClip = if (newLink is Link.Offline) updated.pcClip - event.id else updated.pcClip,
                            // A PC that went away can't take the microphone it asked for.
                            micRequestFrom = updated.micRequestFrom.takeUnless { newLink is Link.Offline && it == event.id },
                        )
                    }
                }
            }
        }
        is Event.PeerInfoChanged -> update(event.id) {
            it.copy(
                name = event.info.name,
                kind = event.info.kind,
                model = event.info.model,
                os = event.info.os,
                osVersion = event.info.osVersion,
                distro = event.info.distro,
                accent = event.info.accent ?: it.accent,
            )
        }
        is Event.PeerPowerChanged -> update(event.id) { it.copy(power = event.power) }
        is Event.WakeInfoChanged -> update(event.id) {
            it.copy(
                canWake = event.canWake,
                wakeState = if (!event.canWake) WakeState.Idle else it.wakeState,
            )
        }
        is Event.ReconnectChanged -> update(event.id) { it.copy(reconnect = event.on) }
        // Changed on the PC; the core already keeps it.
        is Event.DeviceToggleChanged -> if (event.toggle == BT_MEDIA_TOGGLE) withBtMedia(event.id, event.on) else this
        is Event.Battery -> update(event.id) { it.copy(battery = event.battery) }
        // A PC whose Bluetooth came back says so here: it's worth asking again.
        is Event.Capabilities -> update(event.id) {
            it.copy(features = event.features, bleSetup = it.bleSetup.takeUnless { setup -> setup == BleSetup.Unavailable })
        }
        is Event.DeckLayout -> update(event.id) { it.copy(deckLayout = event.layout) }
        is Event.DeckState -> update(event.id) { it.copy(deckState = event.state) }
        is Event.Ring -> copy(ringingPeer = if (event.on) event.id else ringingPeer?.takeUnless { it == event.id })
        is Event.RemoteRing -> copy(ringingDevices = if (event.on) ringingDevices + event.id else ringingDevices - event.id)
        is Event.PcTextFocus -> copy(pcTextFocus = if (event.editable) pcTextFocus + event.id else pcTextFocus - event.id)
        is Event.PcTextState -> copy(pcTextState = pcTextState + (event.id to event.state))
        is Event.PcClip -> copy(
            pcClip = pcClip + (event.id to PcClipNotice(event.kind, event.preview, System.currentTimeMillis())),
        )
        is Event.Discovered -> copy(discovered = discovered.filterNot { it.id == event.device.id } + event.device)
        is Event.DiscoveryExpired -> copy(discovered = discovered.filterNot { it.id == event.id })
        is Event.PairingCode -> copy(pairing = PairingState.Comparing(event.peer, event.code))
        is Event.Paired -> copy(pairing = PairingState.Paired(event.device.info.name))
        // Failures of attempts the UI isn't showing (a stranger's wrong code)
        // don't open the pairing screen.
        is Event.PairingFailed ->
            if (pairing == PairingState.Idle) this else copy(pairing = PairingState.Failed(event.failure))
        // PCs don't send notifications; nothing for the phone to show.
        is Event.NotificationsReset, is Event.NotificationPosted, is Event.NotificationRemoved -> this
        // The updater and Elevated act on these (Core); nothing shows.
        is Event.UpdateHint, is Event.ElevatedRetry -> this
        // Shown on its card while it's offline (a connected one already speaks this version).
        is Event.PeerNeedsUpdate -> update(event.id) { if (it.online) it else it.copy(needsUpdate = true) }
        is Event.WhyOffline -> update(event.id) { if (it.online) it else it.copy(why = event.why) }
        // Android shows its own "copied" confirmation; Core refreshes clipboardHistory/timeline/LocalSend/sendQueue on change.
        is Event.ClipboardReceived,
        is Event.ClipboardHistoryChanged,
        is Event.TimelineChanged,
        is Event.LocalSendChanged,
        is Event.QueueChanged,
        is Event.QueueDroppedOnUnpair,
        -> this
        // The beacon scan and the Bluetooth link follow these (Core); nothing shows.
        is Event.BleKeysChanged, is Event.BleOutbound -> this
        is Event.BleLinkChanged -> update(event.id) { it.copy(bleLinked = event.up) }
        is Event.RemoteRouteChanged -> withRouteState(event.id, event.state)
        is Event.Transfer -> copy(
            transfers = withTransfer(event.transfer),
            sendQueue = withTransferQueueProgress(event.transfer),
        )
        // Shown in Android's media controls (see media/PcMedia).
        is Event.MediaChanged -> this
        is Event.StorageRequested -> copy(storageRequestedFrom = event.id)
        is Event.RemoteInputRequested -> copy(remoteInputRequested = !inputAccess && !elevated)
        // PCs only: phones announce their own photos, calls, contacts, texts, toggles, storage, screen and webcam.
        // Live PC audio frames are played directly by PcSpeakerPlayer in Core.
        is Event.PhotoAdded,
        is Event.PhotosChanged,
        is Event.CallChanged,
        is Event.CallLogChanged,
        is Event.ContactsChanged,
        is Event.SmsChanged,
        is Event.PhoneToggles,
        is Event.Mirroring,
        is Event.StorageChanged,
        is Event.Webcam,
        is Event.PcAudioFrame,
        is Event.PcMirrorConfig,
        is Event.PcMirrorFrame,
        is Event.PcMirrorEnded,
        // The Screen tab shows it (Core.pcMirrorSignals).
        is Event.PcMirrorNotice,
        // Screenshots and recordings of a PC: kept by Core.pcCapture.
        is Event.PcCapturePrompt,
        is Event.PcCaptureRecordEnded,
        // A PC asking its user about a folder this phone asked to add: heard by the browse page (Core.agentFolderPrompts).
        is Event.AgentFolderPrompt,
        -> this
        // A PC's agent threads: kept by Core.agents (AgentsModel), apart from this state so streaming text doesn't redraw Home.
        is Event.AgentCatalog,
        is Event.AgentThreadChanged,
        is Event.AgentThreadRemoved,
        is Event.AgentDelta,
        is Event.AgentItemChanged,
        is Event.AgentDone,
        is Event.AgentAsk,
        is Event.AgentAsked,
        is Event.AgentSessionChanged,
        is Event.AgentSessionRemoved,
        is Event.AgentSessionItem,
        is Event.AgentQuestion,
        is Event.AgentQuestioned,
        is Event.AgentDraftChanged,
        is Event.AgentTurn,
        is Event.AgentCut,
        is Event.AgentImport,
        is Event.AgentOutbox,
        // What a PC says of itself (§V4.4): kept by Core.agentPresence, for holding notifications.
        is Event.AgentPresence,
        // A thread handed over from a PC (§V8.5): opened or offered by Core, never kept here.
        is Event.AgentHandoff,
        // A PC switching what this phone shows beside it (§V9.1): followed by the thread screen in front, never kept here.
        is Event.AgentBeside,
        // A thread's folder and its source-control jobs (§SC6.1): kept by Core.agents with the threads.
        is Event.AgentGit,
        is Event.AgentGitJob,
        // A run of a folder's script and its last lines (phase 6 §X5.2): kept by Core.agents, never saved.
        is Event.AgentScriptRun,
        -> this
    }

    private fun withTransfer(transfer: Transfer): List<Transfer> {
        val updated = if (transfers.any { it.id == transfer.id }) {
            transfers.map { if (it.id == transfer.id) transfer else it }
        } else {
            listOf(transfer) + transfers
        }
        val finished = updated.filter { it.isFinished() }.take(MAX_FINISHED_TRANSFERS).toSet()
        return updated.filter { !it.isFinished() || it in finished }
    }

    private fun withTransferQueueProgress(transfer: Transfer): List<QueueItemUi> {
        if (transfer.direction != app.g7link.core.TransferDirection.OUTGOING || sendQueue.isEmpty()) {
            return sendQueue
        }
        var changed = false
        val updated = sendQueue.map { item ->
            val targetId = item.activeTransferId ?: item.id
            if (targetId == transfer.id && item.kind.isFileBacked()) {
                val nextTotal = if (transfer.total > 0uL) {
                    transfer.total.toLong().coerceAtLeast(0L)
                } else {
                    item.totalBytes
                }
                val nextDone = transfer.done.toLong().coerceIn(0L, nextTotal.coerceAtLeast(0L))
                if (nextDone != item.bytesDone || nextTotal != item.totalBytes || item.activeTransferId != transfer.id) {
                    changed = true
                    item.copy(
                        totalBytes = nextTotal,
                        bytesDone = nextDone,
                        activeTransferId = transfer.id,
                    )
                } else {
                    item
                }
            } else {
                item
            }
        }
        return if (changed) updated else sendQueue
    }

    private fun update(id: String, change: (Device) -> Device): CoreState {
        var changed = false
        val next = devices.map {
            if (it.id == id) {
                val u = change(it)
                if (u != it) changed = true
                u
            } else {
                it
            }
        }
        return if (changed) copy(devices = next) else this
    }
}

internal fun Event.affectsCoreState(): Boolean = when (this) {
    is Event.BleKeysChanged,
    is Event.BleOutbound,
    is Event.UpdateHint,
    is Event.ElevatedRetry,
    is Event.NotificationsReset,
    is Event.NotificationPosted,
    is Event.NotificationRemoved,
    is Event.ClipboardReceived,
    is Event.ClipboardHistoryChanged,
    is Event.TimelineChanged,
    is Event.LocalSendChanged,
    is Event.QueueChanged,
    is Event.QueueDroppedOnUnpair,
    is Event.MediaChanged,
    is Event.PhotoAdded,
    is Event.PhotosChanged,
    is Event.CallChanged,
    is Event.CallLogChanged,
    is Event.ContactsChanged,
    is Event.SmsChanged,
    is Event.PhoneToggles,
    is Event.Mirroring,
    is Event.StorageChanged,
    is Event.Webcam,
    is Event.PcAudioFrame,
    is Event.PcMirrorConfig,
    is Event.PcMirrorFrame,
    is Event.PcMirrorEnded,
    is Event.PcMirrorNotice,
    is Event.PcCapturePrompt,
    is Event.PcCaptureRecordEnded,
    is Event.AgentFolderPrompt,
    is Event.AgentCatalog,
    is Event.AgentThreadChanged,
    is Event.AgentThreadRemoved,
    is Event.AgentDelta,
    is Event.AgentItemChanged,
    is Event.AgentDone,
    is Event.AgentAsk,
    is Event.AgentAsked,
    is Event.AgentSessionChanged,
    is Event.AgentSessionRemoved,
    is Event.AgentSessionItem,
    is Event.AgentQuestion,
    is Event.AgentQuestioned,
    is Event.AgentDraftChanged,
    is Event.AgentTurn,
    is Event.AgentCut,
    is Event.AgentImport,
    is Event.AgentOutbox,
    is Event.AgentPresence,
    is Event.AgentHandoff,
    is Event.AgentBeside,
    is Event.AgentGit,
    is Event.AgentGitJob,
    is Event.AgentScriptRun,
    -> false
    else -> true
}

/** Finished transfers kept on Home. */
const val MAX_FINISHED_TRANSFERS = 5

fun Transfer.isFinished(): Boolean =
    status !is app.g7link.core.TransferStatus.Requested &&
        status !is app.g7link.core.TransferStatus.Running &&
        status !is app.g7link.core.TransferStatus.Waiting &&
        status !is app.g7link.core.TransferStatus.Paused

internal fun PairedDevice.toDevice() = Device(
    id = id,
    name = info.name,
    kind = info.kind,
    model = info.model,
    os = info.os,
    osVersion = info.osVersion,
    distro = info.distro,
    accent = info.accent,
    pairedAt = pairedAt,
    link = link,
    canWake = canWake,
    reconnect = reconnect,
)
