// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.net.Uri
import android.text.format.DateUtils
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.G7LinkApplication
import app.g7link.android.R
import app.g7link.android.clipboard.SendActivity
import app.g7link.android.core.CoreState
import app.g7link.android.core.PcFolder
import app.g7link.android.core.LocalNetwork
import app.g7link.android.core.WakeState
import app.g7link.android.mirror.InputService
import app.g7link.android.mirror.MirrorSession
import app.g7link.android.recorder.RecorderSession
import androidx.compose.ui.draw.clip
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.ui.agents.AgentsHomeSection
import app.g7link.android.ui.guide.GuideHighlightTarget
import app.g7link.android.ui.player.LocalMiniPlayerInset
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.update.AppUpdater
import app.g7link.android.update.UpdateCard
import app.g7link.android.webcam.WebcamSession
import android.content.Intent
import androidx.compose.runtime.LaunchedEffect
import app.g7link.core.TimelineEntry
import app.g7link.core.TimelinePage
import app.g7link.core.TimelineKind
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.core.PcCaptureState
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.G7SectionLabel
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.ui.walkthrough.AccessRows
import app.g7link.android.ui.walkthrough.rememberAccessItems
import app.g7link.android.ui.theme.g7Expand
import app.g7link.android.ui.theme.g7Collapse
import app.g7link.android.ui.theme.g7Item
import app.g7link.android.ui.theme.g7ItemMotion
import app.g7link.android.ui.theme.G7Chevron

/**
 * Home: the paired PC's name and connection, then rows to send to it, control
 * it, and use this phone with it. Anything waiting on you comes first.
 */
@Composable
fun HomeScreen(
    state: CoreState,
    onRing: (id: String, on: Boolean) -> Unit,
    onStopRinging: () -> Unit,
    onPairNew: () -> Unit,
    onRefresh: () -> Unit,
    onPower: (pcId: String, sleep: Boolean, onDone: (Boolean) -> Unit) -> Unit,
    onWake: (pcId: String) -> Unit,
    onSetReconnect: (pcId: String, on: Boolean) -> Unit,
    onRemote: (pcId: String) -> Unit,
    onDeck: (pcId: String) -> Unit,
    onDesk: (pcId: String) -> Unit = {},
    onAgents: (pcId: String) -> Unit = {},
    onAgentThread: (pcId: String, threadId: String) -> Unit = { _, _ -> },
    onAgentSession: (pcId: String, sessionId: String) -> Unit = { _, _ -> },
    onRecord: (pcId: String) -> Unit,
    onWebcam: (pcId: String) -> Unit = {},
    updater: AppUpdater,
    onSendFiles: (pcId: String, uris: List<Uri>) -> Unit,
    onSendFolder: (pcId: String, tree: Uri) -> Unit,
    onAccessChanged: () -> Unit,
    /** Goes to Connect over mobile data in Settings. */
    onShowAwaySwitch: () -> Unit,
    onCancelTransfer: (id: String) -> Unit,
    onPauseTransfer: (id: String) -> Unit = {},
    onResumeTransfer: (id: String) -> Unit = {},
    onAcceptTransfer: (id: String) -> Unit = {},
    onCancelQueueItem: (id: String) -> Unit = {},
    onCancelAllQueueItems: () -> Unit = {},
    onRetryQueueItem: (id: String) -> Unit = {},
    onClearFinishedQueueItems: () -> Unit = {},
    onRefreshLocalSend: () -> Unit = {},
    onAllowStorage: (pcId: String) -> Unit = {},
    onDismissStorageRequest: () -> Unit = {},
    onAcceptWebcamRequest: (app.g7link.android.webcam.WebcamRequest) -> Unit = {},
    onDismissWebcamRequest: () -> Unit = {},
    onDeclineMicRequest: (pcId: String) -> Unit = {},
    onStartMic: (pcId: String) -> Unit = {},
    onStopMic: () -> Unit = {},
    onCopyClipboardHistory: (id: String) -> Unit = {},
    onPinClipboardHistory: (id: String, pinned: Boolean) -> Unit = { _, _ -> },
    onDeleteClipboardHistory: (id: String) -> Unit = {},
    onClearClipboardHistory: () -> Unit = {},
    loadClipboardHistoryImage: suspend (id: String) -> ByteArray? = { null },
    queryTimelinePage: suspend (kind: TimelineKind?, deviceId: String?, search: String?, offset: UInt) -> TimelinePage? = { _, _, _, _ -> null },
    onDeleteTimelineEntry: (id: Long) -> Unit = {},
    onClearTimeline: () -> Unit = {},
    onResendTimelineEntry: (entry: TimelineEntry) -> Unit = {},
    onSetPcAudio: (pcId: String, volume: Int?, muted: Boolean?) -> Unit = { _, _, _ -> },
    onSetBtMedia: (pcId: String, on: Boolean) -> Unit = { _, _ -> },
    onStopKeyboardFromPc: (pcId: String) -> Unit = {},
    onListPcFiles: (pcId: String, path: String, onResult: (PcFolder) -> Unit) -> Unit = { _, _, onResult ->
        onResult(PcFolder(emptyList()))
    },
    onDownloadPcFile: (pcId: String, remotePath: String, fileName: String, onSaved: (Uri?) -> Unit) -> Unit = { _, _, _, onSaved ->
        onSaved(null)
    },
    onOpenLink: (pcId: String, url: String) -> Unit = { _, _ -> },
    /** Screenshots and recordings of each PC's screen under way. */
    pcCapture: Map<String, PcCaptureState> = emptyMap(),
    onPcScreenshot: (pcId: String) -> Unit = {},
    onPcRecord: (pcId: String) -> Unit = {},
    mirrorSession: MirrorSession = MirrorSession(),
    webcamSession: WebcamSession = WebcamSession(),
    recorderSession: RecorderSession = RecorderSession(),
    /** The PC this phone's microphone streams to, if any. */
    micStreamingTo: String? = null,
    onStopMirror: () -> Unit = {},
    onOpenWebcam: (pcId: String) -> Unit = {},
    onStopWebcam: () -> Unit = {},
    onOpenRecorder: (pcId: String) -> Unit = {},
    onStopRecorder: () -> Unit = {},
    showWhatsNewGuideBanner: Boolean = false,
    onDismissWhatsNewGuide: () -> Unit = {},
    backgroundServiceEnabled: Boolean = true,
    onTurnOnBackgroundService: () -> Unit = {},
    onOpenFeaturesGuide: () -> Unit = {},
    onOpenWalkthrough: () -> Unit = {},
    highlightTarget: GuideHighlightTarget? = null,
    onHighlightConsumed: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    var showClipboardHistory by remember { mutableStateOf(false) }
    var showTimeline by remember { mutableStateOf(false) }
    var browseFilesPcId by remember { mutableStateOf<String?>(null) }
    var linkPcId by remember { mutableStateOf<String?>(null) }
    /** PCs with a lock (false) or sleep (true) on its way, until the PC answers. */
    val powering = remember { mutableStateMapOf<String, Boolean>() }
    val power: (String, Boolean) -> Unit = { pcId, sleep ->
        if (pcId !in powering) {
            powering[pcId] = sleep
            onPower(pcId, sleep) { powering.remove(pcId) }
        }
    }
    var pulsingTarget by remember { mutableStateOf<GuideHighlightTarget?>(null) }
    var accessOpen by rememberSaveable { mutableStateOf(false) }
    var selectedPcId by rememberSaveable { mutableStateOf<String?>(null) }
    // Keep a screen of rows composed on each side, so scrolling back does not rebuild them.
    @OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
    val listState = androidx.compose.foundation.lazy.rememberLazyListState(
        cacheWindow = androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f),
    )
    val shownItems = remember { ShownItems() }
    val tints = g7Tints()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val core = remember(context) { (context.applicationContext as? G7LinkApplication)?.core }

    val pcs = state.devices.filter { !it.isAndroid }
    val peers = state.devices.filter { it.isAndroid }
    val pc = pcs.firstOrNull { it.id == selectedPcId } ?: pcs.firstOrNull { it.online } ?: pcs.firstOrNull()
    val currentPcId by rememberUpdatedState(pc?.id)
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        val id = currentPcId
        if (id != null && uris.isNotEmpty()) onSendFiles(id, uris)
    }
    val pickFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        val id = currentPcId
        if (id != null && tree != null) onSendFolder(id, tree)
    }
    val ringing = pc != null && pc.id in state.ringingDevices

    // Storage is optional and has its own row in Settings, so it doesn't count here.
    val accessItems = rememberAccessItems(state, onAccessChanged).filter { it.id != "storage" }
    val missingAccess = accessItems.filterNot { it.granted }
    val missingCount = missingAccess.size + if (state.elevated) 0 else 1

    val reducedMotion = LocalReducedMotion.current
    LaunchedEffect(highlightTarget) {
        val target = highlightTarget ?: return@LaunchedEffect
        pulsingTarget = target
        onHighlightConsumed()
        when (target) {
            GuideHighlightTarget.HOME_CLIPBOARD_HISTORY ->
                if (state.clipboardHistory.isEmpty() && state.clipboardHistoryEnabled) showClipboardHistory = true
            GuideHighlightTarget.HOME_TIMELINE -> if (state.timeline.isEmpty()) showTimeline = true
            GuideHighlightTarget.HOME_SETUP_PERMISSIONS -> accessOpen = true
            else -> Unit
        }
        // Not in this effect: taking the target changes its key, which would end the jump before it scrolls.
        scope.launch {
            delay(60)
            homeJumpIndex(target, shownItems.keys)?.let { index ->
                runCatching { if (reducedMotion) listState.scrollToItem(index) else listState.animateScrollToItem(index) }
            }
            delay(2200)
            if (pulsingTarget == target) pulsingTarget = null
        }
    }

    // The mini player sits over the end of the list while something plays on a PC.
    val miniPlayerInset = LocalMiniPlayerInset.current
    NotedLazyColumn(
        shown = shownItems,
        state = listState,
        modifier = modifier,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(
            start = 10.dp,
            top = 8.dp,
            end = 10.dp,
            bottom = 16.dp + miniPlayerInset,
        ),
    ) {
        g7Item(key = HomeKeys.HEADER, contentType = "header") {
            HomeHeader(
                pc = pc,
                pcs = pcs,
                highlighted = pulsingTarget == GuideHighlightTarget.HOME_PAIR_PC,
                onSelectPc = { selectedPcId = it },
                onPairNew = onPairNew,
                onRefresh = onRefresh,
                onSetReconnect = onSetReconnect,
                awayMode = state.awayMode,
                onShowAwaySwitch = onShowAwaySwitch,
            )
        }
        if (pc != null && !pc.online && pc.wakeState == WakeState.Waking) {
            g7Item(key = "waking", contentType = "notice") {
                if (LocalReducedMotion.current) {
                    LinearProgressIndicator(progress = { 0.5f }, modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp))
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp))
                }
            }
        }
        if (showWhatsNewGuideBanner) {
            g7Item(key = "whats_new_guide_banner", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.home_whats_new_guide),
                    icon = G7Icons.guide,
                    tint = tints.lavender,
                    actionLabel = stringResource(R.string.clip_action_open),
                    onAction = {
                        onDismissWhatsNewGuide()
                        onOpenFeaturesGuide()
                    },
                    onDismiss = onDismissWhatsNewGuide,
                )
            }
        }
        state.ringingFrom?.let { from ->
            g7Item(key = "ringing_banner", contentType = "notice") {
                NoticeRow(
                    title = if (from.isEmpty()) {
                        stringResource(R.string.ringing_title_unknown)
                    } else {
                        stringResource(R.string.ringing_title, from)
                    },
                    icon = G7Icons.ring,
                    tint = tints.red,
                    actionLabel = stringResource(R.string.action_stop_ringing),
                    onAction = onStopRinging,
                )
            }
        }
        if (mirrorSession.active) {
            g7Item(key = "mirror_active_banner", contentType = "notice") {
                val pcName = mirrorSession.pcId?.let { state.nameOf(it) } ?: stringResource(R.string.your_pc)
                val controlReady = state.inputAccess || state.elevated
                NoticeRow(
                    title = stringResource(
                        if (mirrorSession.soundOnly) R.string.mirror_sharing_sound else R.string.mirror_sharing,
                        pcName,
                    ),
                    text = when {
                        mirrorSession.soundOnly -> stringResource(R.string.mirror_banner_subtitle_sound)
                        controlReady -> stringResource(R.string.mirror_banner_subtitle_control_on)
                        mirrorSession.audio -> stringResource(R.string.mirror_banner_subtitle_audio)
                        else -> stringResource(R.string.mirror_banner_subtitle)
                    },
                    icon = G7Icons.screen,
                    tint = tints.pink,
                    actionLabel = stringResource(R.string.action_stop),
                    onAction = onStopMirror,
                    // Nothing to control without the screen.
                    secondaryLabel = if (!controlReady && !mirrorSession.soundOnly) {
                        stringResource(R.string.mirror_allow_pc_control)
                    } else {
                        null
                    },
                    onSecondary = { runCatching { context.startActivity(InputService.settingsIntent()) } },
                )
            }
        }
        if (webcamSession.active) {
            g7Item(key = "webcam_active_banner", contentType = "notice") {
                val pcName = webcamSession.pcId?.let { state.nameOf(it) } ?: stringResource(R.string.your_pc)
                val cameraLabel = stringResource(
                    if (webcamSession.camera == "front") R.string.webcam_camera_front else R.string.webcam_camera_back,
                )
                NoticeRow(
                    title = stringResource(R.string.webcam_notification_streaming, pcName),
                    text = stringResource(
                        R.string.webcam_notification_detail,
                        webcamSession.width,
                        webcamSession.height,
                        cameraLabel,
                    ),
                    icon = G7Icons.camera,
                    tint = tints.coral,
                    actionLabel = stringResource(R.string.webcam_stop),
                    onAction = onStopWebcam,
                    secondaryLabel = webcamSession.pcId?.let { stringResource(R.string.action_open_controls) },
                    onSecondary = { webcamSession.pcId?.let(onOpenWebcam) },
                )
            }
        }
        if (recorderSession.active) {
            g7Item(key = "recorder_active_banner", contentType = "notice") {
                val pcName = recorderSession.pcId?.let { state.nameOf(it) } ?: stringResource(R.string.your_pc)
                NoticeRow(
                    title = stringResource(
                        if (recorderSession.paused) {
                            R.string.recorder_notification_paused
                        } else {
                            R.string.recorder_notification_recording
                        },
                        pcName,
                    ),
                    text = DateUtils.formatElapsedTime(recorderSession.elapsedMs / 1000L),
                    icon = G7Icons.mic,
                    tint = tints.red,
                    actionLabel = stringResource(R.string.action_stop),
                    onAction = onStopRecorder,
                    secondaryLabel = recorderSession.pcId?.let { stringResource(R.string.timeline_action_open) },
                    onSecondary = { recorderSession.pcId?.let(onOpenRecorder) },
                )
            }
        }
        micStreamingTo?.let { pcId ->
            g7Item(key = "mic_active_banner", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.mic_notification_title, state.nameOf(pcId) ?: stringResource(R.string.your_pc)),
                    icon = G7Icons.mic,
                    tint = tints.pink,
                    actionLabel = stringResource(R.string.action_stop),
                    onAction = onStopMic,
                )
            }
        }
        state.keyboardFromPc.forEach { pcId ->
            g7Item(key = "keyboard_$pcId", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.keyboard_from_pc_banner, state.nameOf(pcId) ?: stringResource(R.string.your_pc)),
                    icon = G7Icons.keyboard,
                    tint = tints.pink,
                    actionLabel = stringResource(R.string.keyboard_stop),
                    onAction = { onStopKeyboardFromPc(pcId) },
                )
            }
        }
        state.webcamRequest?.let { req ->
            g7Item(key = "webcam_request", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.webcam_request_title, state.nameOf(req.pcId) ?: stringResource(R.string.your_pc)),
                    icon = G7Icons.camera,
                    tint = tints.coral,
                    actionLabel = stringResource(R.string.webcam_start),
                    onAction = { onAcceptWebcamRequest(req) },
                    secondaryLabel = stringResource(R.string.action_not_now),
                    onSecondary = onDismissWebcamRequest,
                )
            }
        }
        state.micRequestFrom?.takeIf { it != micStreamingTo }?.let { pcId ->
            g7Item(key = "mic_request", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.mic_request_title, state.nameOf(pcId) ?: stringResource(R.string.your_pc)),
                    icon = G7Icons.mic,
                    tint = tints.pink,
                    actionLabel = stringResource(R.string.mic_request_start),
                    // Asks for the microphone permission if needed, then starts.
                    onAction = { onStartMic(pcId) },
                    secondaryLabel = stringResource(R.string.action_not_now),
                    onSecondary = { onDeclineMicRequest(pcId) },
                )
            }
        }
        state.storageRequestedFrom?.let { pcId ->
            g7Item(key = "storage_request", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.storage_request_title, state.nameOf(pcId) ?: stringResource(R.string.your_pc)),
                    icon = G7Icons.folder,
                    tint = tints.amber,
                    actionLabel = stringResource(R.string.action_allow),
                    onAction = {
                        onAllowStorage(pcId)
                        if (!state.storageAllFilesAccess && state.storageSafFolders.isEmpty()) {
                            runCatching {
                                context.startActivity(app.g7link.android.storage.PhoneStorage.allFilesAccessIntent(context))
                            }
                        }
                    },
                    secondaryLabel = stringResource(R.string.action_not_now),
                    onSecondary = onDismissStorageRequest,
                )
            }
        }
        g7Item(key = "update_card", contentType = "update") { UpdateCard(updater) }
        if (!backgroundServiceEnabled) {
            g7Item(key = "background_connection_off", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.home_background_off_title),
                    icon = G7Icons.bolt,
                    tint = tints.amber,
                    actionLabel = stringResource(R.string.action_turn_on),
                    onAction = onTurnOnBackgroundService,
                )
            }
        }
        if (!state.localNetwork) {
            g7Item(key = "local_network_setup", contentType = "notice") {
                val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
                    onAccessChanged()
                    if (!granted) openAppDetailsSettings(context)
                }
                NoticeRow(
                    title = stringResource(R.string.local_network_title),
                    icon = G7Icons.wifi,
                    tint = tints.blue,
                    actionLabel = stringResource(R.string.action_allow),
                    onAction = { ask.launch(LocalNetwork.PERMISSION) },
                )
            }
        }
        if (state.remoteInputRequested && !state.inputAccess && !state.elevated) {
            g7Item(key = "remote_input_requested", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.remote_input_requested_title),
                    icon = G7Icons.pointer,
                    tint = tints.pink,
                    actionLabel = stringResource(R.string.action_allow),
                    onAction = { runCatching { context.startActivity(InputService.settingsIntent()) } },
                )
            }
        }
        if (pc != null && !pc.online && pc.wakeState == WakeState.TimedOut) {
            g7Item(key = "wake_timeout", contentType = "notice") {
                NoticeRow(
                    title = stringResource(R.string.wake_timeout_title, pc.name),
                    text = stringResource(R.string.wake_timeout_text, pc.name),
                    icon = G7Icons.power,
                    tint = tints.red,
                    actionLabel = stringResource(R.string.action_wake_pc),
                    onAction = { onWake(pc.id) },
                )
            }
        }

        if (pc == null) {
            g7Item(key = HomeKeys.NO_PC, contentType = "group") {
                Column(Modifier.padding(top = 8.dp)) {
                    G7Row(
                        label = stringResource(R.string.action_pair_with_pc),
                        icon = G7Icons.plus,
                        tint = tints.lavender,
                        highlighted = pulsingTarget == GuideHighlightTarget.HOME_PAIR_PC ||
                            pulsingTarget == GuideHighlightTarget.HOME_PC_CARD,
                        onClick = onPairNew,
                    )
                    G7Row(
                        label = stringResource(R.string.guide_open_walkthrough),
                        icon = G7Icons.info,
                        tint = tints.muted,
                        onClick = onOpenWalkthrough,
                    )
                }
            }
        } else {
            val online = pc.online
            // The PC's agents first, as one row: what matters most there now; the rest is a tap away.
            if (pc.offersAgents && core != null) {
                g7Item(key = "pc_agents", contentType = "agents") {
                    AgentsHomeSection(
                        pc = pc,
                        core = core,
                        onOpenAgents = { onAgents(pc.id) },
                        // On a plate, as wide as the tiles under it.
                        modifier = Modifier
                            .padding(start = 2.dp, top = 8.dp, end = 2.dp)
                            .clip(androidx.compose.foundation.shape.RoundedCornerShape(10.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainer),
                    )
                }
            }
            g7Item(key = HomeKeys.PC_SEND, contentType = "group") {
                val pulsing = pulsingTarget == GuideHighlightTarget.HOME_PC_CARD
                val filesLabel = stringResource(R.string.home_files)
                val folderLabel = stringResource(R.string.home_folder)
                val clipboardLabel = stringResource(R.string.home_tile_clipboard)
                val linkLabel = stringResource(R.string.home_link)
                Column {
                    G7SectionLabel(stringResource(R.string.home_send_to, pc.name))
                    HomeTileGrid(
                        listOf(
                            HomeTileSpec(
                                id = "files",
                                label = filesLabel,
                                icon = G7Icons.upload,
                                tint = tints.amber,
                                enabled = !online || pc.has("files.send"),
                                highlighted = pulsing,
                                onClick = { pickFiles.launch(arrayOf("*/*")) },
                            ),
                            HomeTileSpec(
                                id = "folder",
                                label = folderLabel,
                                icon = G7Icons.folder,
                                tint = tints.amber,
                                enabled = !online || pc.has("files.send"),
                                onClick = { pickFolder.launch(null) },
                            ),
                            HomeTileSpec(
                                id = "clipboard",
                                label = clipboardLabel,
                                icon = G7Icons.clipboard,
                                tint = tints.lavender,
                                // Offline, the clip waits in the send queue.
                                enabled = !online || pc.usable("clipboard.auto_phone_to_pc"),
                                onClick = { context.startActivity(SendActivity.sendClipboardIntent(context, pc.id, preview = true)) },
                            ),
                            HomeTileSpec(
                                id = "link",
                                label = linkLabel,
                                icon = G7Icons.link,
                                tint = tints.blue,
                                enabled = !online || pc.has("device.links_to_pc"),
                                onClick = { linkPcId = pc.id },
                            ),
                        ),
                    )
                }
            }
            g7Item(key = HomeKeys.PC_CONTROL, contentType = "group") {
                Column {
                    G7SectionLabel(stringResource(R.string.home_control, pc.name))
                    if (!online && !pc.reconnect) {
                        G7Row(
                            label = stringResource(R.string.action_reconnect),
                            icon = G7Icons.refresh,
                            tint = tints.teal,
                            onClick = { onSetReconnect(pc.id, true) },
                        )
                    } else if (!online && pc.canWake && pc.wakeState != WakeState.Waking) {
                        G7Row(
                            label = stringResource(R.string.action_wake_pc),
                            icon = G7Icons.power,
                            tint = tints.red,
                            onClick = { onWake(pc.id) },
                        )
                    }
                    val capture = pcCapture[pc.id] ?: PcCaptureState()
                    val canCapture = pc.has("device.pc_capture")
                    // Each tile keeps its name: what's under way shows as a spinner, the accent or a time.
                    val screenshotTileLabel = stringResource(R.string.pc_capture_screenshot)
                    val record = if (canCapture) recordTileText(capture) else null
                    val inFlight = powering[pc.id]
                    val trackpadLabel = stringResource(R.string.home_tile_trackpad)
                    val deckLabel = stringResource(R.string.action_deck_pc)
                    val pcFilesLabel = stringResource(R.string.home_tile_pc_files)
                    val ringLabel = stringResource(R.string.action_ring_device)
                    val lockLabel = stringResource(R.string.home_lock)
                    val sleepLabel = stringResource(R.string.action_sleep_pc)
                    HomeTileGrid(
                        buildList {
                            add(
                                HomeTileSpec(
                                    id = "trackpad",
                                    label = trackpadLabel,
                                    icon = G7Icons.pointer,
                                    tint = tints.teal,
                                    enabled = online,
                                    onClick = { onRemote(pc.id) },
                                ),
                            )
                            add(
                                HomeTileSpec(
                                    id = "deck",
                                    label = deckLabel,
                                    icon = G7Icons.deck,
                                    tint = tints.green,
                                    enabled = online,
                                    onClick = { onDeck(pc.id) },
                                ),
                            )
                            add(
                                HomeTileSpec(
                                    id = "pc_files",
                                    label = pcFilesLabel,
                                    icon = G7Icons.folder,
                                    tint = tints.amber,
                                    enabled = online,
                                    onClick = { browseFilesPcId = pc.id },
                                ),
                            )
                            if (record != null) {
                                add(
                                    HomeTileSpec(
                                        id = "screenshot",
                                        label = screenshotTileLabel,
                                        icon = G7Icons.screenshot,
                                        tint = tints.blue,
                                        enabled = online,
                                        busy = capture.shooting,
                                        onClick = { onPcScreenshot(pc.id) },
                                    ),
                                )
                                add(
                                    HomeTileSpec(
                                        id = "record",
                                        label = record.label,
                                        icon = G7Icons.video,
                                        tint = tints.red,
                                        enabled = online,
                                        active = capture.recordingSince != null,
                                        busy = capture.recordingBusy,
                                        toggle = true,
                                        description = record.description,
                                        onClick = { onPcRecord(pc.id) },
                                    ),
                                )
                            }
                            add(
                                HomeTileSpec(
                                    id = "ring",
                                    label = ringLabel,
                                    icon = G7Icons.bell,
                                    tint = tints.blue,
                                    enabled = online,
                                    active = ringing,
                                    toggle = true,
                                    onClick = { onRing(pc.id, !ringing) },
                                ),
                            )
                            if (pc.has("device.pc_actions")) {
                                add(
                                    HomeTileSpec(
                                        id = "lock",
                                        label = lockLabel,
                                        icon = G7Icons.lock,
                                        tint = tints.teal,
                                        enabled = online,
                                        busy = inFlight == false,
                                        onClick = { power(pc.id, false) },
                                    ),
                                )
                                add(
                                    HomeTileSpec(
                                        id = "sleep",
                                        label = sleepLabel,
                                        icon = G7Icons.moon,
                                        tint = tints.red,
                                        enabled = online,
                                        busy = inFlight == true,
                                        onClick = { power(pc.id, true) },
                                    ),
                                )
                            }
                        },
                    )
                    // The PC shows its screen-sharing dialog for a screenshot or a recording.
                    AnimatedVisibility(
                        visible = online && capture.approve && (capture.shooting || capture.recordingBusy),
                        enter = g7Expand(),
                        exit = g7Collapse(),
                    ) {
                        Text(
                            stringResource(R.string.pc_capture_approve),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 8.dp),
                        )
                    }
                    val deckState = pc.deckState
                    if (online && deckState != null) {
                        HomeSoundCard(
                            pcId = pc.id,
                            pcName = pc.name,
                            deckState = deckState,
                            onSetPcAudio = { volume, muted -> onSetPcAudio(pc.id, volume, muted) },
                            highlighted = pulsingTarget == GuideHighlightTarget.HOME_PC_AUDIO,
                            btMedia = pc.btMedia,
                            onSetBtMedia = { on -> onSetBtMedia(pc.id, on) },
                            modifier = Modifier.padding(top = 8.dp),
                        )
                    }
                }
            }
            g7Item(key = "pc_phone", contentType = "group") {
                val micOn = micStreamingTo == pc.id
                val webcamLabel = stringResource(R.string.action_webcam_pc)
                val voiceNoteLabel = stringResource(R.string.home_voice_note)
                val deskLabel = stringResource(R.string.home_desk_mode)
                val micLabel = stringResource(R.string.home_tile_microphone)
                Column {
                    G7SectionLabel(stringResource(R.string.home_this_phone))
                    HomeTileGrid(
                        buildList {
                            add(
                                HomeTileSpec(
                                    id = "webcam",
                                    label = webcamLabel,
                                    icon = G7Icons.camera,
                                    tint = tints.coral,
                                    enabled = online,
                                    active = webcamSession.active,
                                    onClick = { onWebcam(pc.id) },
                                ),
                            )
                            add(
                                HomeTileSpec(
                                    id = "voice_note",
                                    label = voiceNoteLabel,
                                    icon = G7Icons.mic,
                                    tint = tints.red,
                                    enabled = online,
                                    active = recorderSession.active,
                                    onClick = { onRecord(pc.id) },
                                ),
                            )
                            add(
                                HomeTileSpec(
                                    id = "desk",
                                    label = deskLabel,
                                    icon = G7Icons.clock,
                                    tint = tints.lavender,
                                    enabled = online,
                                    onClick = { onDesk(pc.id) },
                                ),
                            )
                            if (online && (micOn || pc.has("media.phone_mic"))) {
                                // The phone as the PC's microphone, a switch.
                                add(
                                    HomeTileSpec(
                                        id = "microphone",
                                        label = micLabel,
                                        icon = G7Icons.mic,
                                        tint = tints.pink,
                                        active = micOn,
                                        toggle = true,
                                        onClick = { if (micOn) onStopMic() else onStartMic(pc.id) },
                                    ),
                                )
                            }
                        },
                    )
                }
            }
        }

        if (state.devices.isNotEmpty() && missingCount > 0) {
            g7Item(key = HomeKeys.SETUP, contentType = "group") {
                Column {
                    G7Row(
                        label = stringResource(R.string.home_access),
                        icon = G7Icons.shield,
                        tint = tints.amber,
                        note = missingCount.toString(),
                        highlighted = pulsingTarget == GuideHighlightTarget.HOME_SETUP_PERMISSIONS,
                        onClick = { accessOpen = !accessOpen },
                    ) {
                        G7Chevron(accessOpen)
                    }
                    AnimatedVisibility(visible = accessOpen, enter = g7Expand(), exit = g7Collapse()) {
                        Column {
                            AccessRows(missingAccess)
                            if (!state.elevated) {
                                val elevated by app.g7link.android.elevated.Elevated.state.collectAsStateWithLifecycle()
                                G7Row(
                                    label = stringResource(R.string.home_background_clipboard_title),
                                    icon = G7Icons.bolt,
                                    tint = tints.amber,
                                ) {
                                    // What it needs now: trusting this network, another try, or setting up.
                                    when (val e = elevated) {
                                        is app.g7link.android.elevated.Elevated.State.Paused -> G7RowAction(
                                            label = stringResource(R.string.elevated_trust_network),
                                            onClick = { app.g7link.android.elevated.Elevated.trustCurrentNetwork() },
                                        )
                                        app.g7link.android.elevated.Elevated.State.Waiting,
                                        app.g7link.android.elevated.Elevated.State.Starting,
                                        -> G7RowAction(
                                            label = stringResource(R.string.elevated_try_again),
                                            enabled = e != app.g7link.android.elevated.Elevated.State.Starting,
                                            onClick = { scope.launch { app.g7link.android.elevated.Elevated.start() } },
                                        )
                                        else -> G7RowAction(
                                            label = stringResource(R.string.elevated_set_up),
                                            onClick = {
                                                scope.launch {
                                                    app.g7link.android.elevated.PairingNotification.show(context)
                                                    if (!app.g7link.android.elevated.Elevated.start()) {
                                                        openDeveloperOptions(context)
                                                    }
                                                }
                                            },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Another phone or tablet paired with this one.
        items(peers, key = { it.id }, contentType = { "peer" }) { device ->
            Box(g7ItemMotion()) {
                PeerRows(
                    device = device,
                    ringing = device.id in state.ringingDevices,
                    onRing = onRing,
                    onSendFiles = onSendFiles,
                )
            }
        }

        val showClipRow = state.clipboardHistoryEnabled && state.clipboardHistory.isNotEmpty()
        val showTimelineRow = state.timeline.isNotEmpty()
        if (showClipRow || showTimelineRow || state.sendQueue.isNotEmpty() || state.transfers.isNotEmpty() || state.localsendEnabled) {
            g7Item(key = HomeKeys.ACTIVITY, contentType = "group") {
                Column {
                    G7SectionLabel(stringResource(R.string.home_activity))
                    if (showClipRow || showTimelineRow) {
                        HomeFitRow(modifier = Modifier.fillMaxWidth().padding(horizontal = 2.dp)) {
                            if (showClipRow) {
                                HomeWideTile(
                                    label = stringResource(R.string.clipboard_history_title),
                                    icon = G7Icons.clipboard,
                                    tint = tints.lavender,
                                    note = state.clipboardHistory.size.toString(),
                                    highlighted = pulsingTarget == GuideHighlightTarget.HOME_CLIPBOARD_HISTORY,
                                    onClick = { showClipboardHistory = true },
                                )
                            }
                            if (showTimelineRow) {
                                HomeWideTile(
                                    label = stringResource(R.string.timeline_title),
                                    icon = G7Icons.history,
                                    tint = tints.blue,
                                    note = state.timelineTotal.takeIf { it > 0u }?.toString(),
                                    highlighted = pulsingTarget == GuideHighlightTarget.HOME_TIMELINE,
                                    onClick = { showTimeline = true },
                                )
                            }
                        }
                    }
                }
            }
        }
        if (state.sendQueue.isNotEmpty()) {
            g7Item(key = HomeKeys.SEND_QUEUE, contentType = "send_queue") {
                SendQueueCard(
                    state = state,
                    onCancel = onCancelQueueItem,
                    onCancelAll = onCancelAllQueueItems,
                    onRetry = onRetryQueueItem,
                    onClearFinished = onClearFinishedQueueItems,
                )
            }
        }
        if (state.transfers.isNotEmpty()) {
            g7Item(key = "transfers_card", contentType = "transfers") {
                TransfersCard(
                    state = state,
                    onAccept = onAcceptTransfer,
                    onCancel = onCancelTransfer,
                    onPause = onPauseTransfer,
                    onResume = onResumeTransfer,
                )
            }
        }
        if (state.localsendEnabled) {
            g7Item(key = HomeKeys.LOCALSEND, contentType = "localsend") {
                LocalSendCard(
                    peers = state.localsendPeers,
                    onRefresh = onRefreshLocalSend,
                    onSendFiles = onSendFiles,
                )
            }
        }
    }

    val browseDevice = browseFilesPcId?.let { state.device(it) }
    if (browseDevice != null) {
        PcFilesSheet(
            device = browseDevice,
            onListFiles = { path, onResult -> onListPcFiles(browseDevice.id, path, onResult) },
            onDownloadFile = { remotePath, fileName, onSaved ->
                onDownloadPcFile(browseDevice.id, remotePath, fileName, onSaved)
            },
            onDismiss = { browseFilesPcId = null },
        )
    }

    linkPcId?.let { id ->
        LinkDialog(
            pcName = state.nameOf(id) ?: stringResource(R.string.your_pc),
            onOpen = { url ->
                linkPcId = null
                onOpenLink(id, url)
            },
            onDismiss = { linkPcId = null },
        )
    }

    if (showClipboardHistory && state.clipboardHistoryEnabled) {
        ClipboardHistoryDialog(
            entries = state.clipboardHistory,
            onCopy = onCopyClipboardHistory,
            onPin = onPinClipboardHistory,
            onDelete = onDeleteClipboardHistory,
            onClearAll = onClearClipboardHistory,
            loadImage = loadClipboardHistoryImage,
            onDismiss = { showClipboardHistory = false },
        )
    }

    if (showTimeline) {
        TimelineDialog(
            state = state,
            queryPage = queryTimelinePage,
            onCopyClip = onCopyClipboardHistory,
            onResend = onResendTimelineEntry,
            onDelete = onDeleteTimelineEntry,
            onClearAll = onClearTimeline,
            loadClipImage = loadClipboardHistoryImage,
            onDismiss = { showTimeline = false },
        )
    }
}

private fun openAppDetailsSettings(context: android.content.Context) {
    runCatching {
        context.startActivity(
            Intent(
                android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", context.packageName, null),
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }
}

private fun openDeveloperOptions(context: android.content.Context) {
    val devIntent = Intent(android.provider.Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (runCatching { context.startActivity(devIntent) }.isFailure) {
        runCatching {
            context.startActivity(
                Intent(android.provider.Settings.ACTION_SETTINGS)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }
}
