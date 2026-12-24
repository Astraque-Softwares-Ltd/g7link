// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui

import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.G7LinkApplication
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.CoreState
import app.g7link.android.core.CoreStatus
import app.g7link.android.core.PairingState
import app.g7link.android.core.acceptTransfer
import app.g7link.android.core.addSafFolder
import app.g7link.android.core.cancelAllQueueItems
import app.g7link.android.core.cancelQueueItem
import app.g7link.android.core.cancelTransfer
import app.g7link.android.core.clearClipboardHistory
import app.g7link.android.core.clearEverything
import app.g7link.android.core.clearFinishedQueueItems
import app.g7link.android.core.clearMessageCache
import app.g7link.android.core.clearPhotoThumbnailsCache
import app.g7link.android.core.clearReceivedFileHistory
import app.g7link.android.core.clearTimeline
import app.g7link.android.core.clearWebcamRequest
import app.g7link.android.core.clipboardHistoryImage
import app.g7link.android.core.confirmCode
import app.g7link.android.core.copyClipboardHistory
import app.g7link.android.core.declineMicRequest
import app.g7link.android.core.deleteClipboardHistory
import app.g7link.android.core.deleteTimelineEntry
import app.g7link.android.core.dismissStorageRequest
import app.g7link.android.core.downloadPcFile
import app.g7link.android.core.joinWithLink
import app.g7link.android.core.listPcFiles
import app.g7link.android.core.openLinkOnPc
import app.g7link.android.core.pairNearby
import app.g7link.android.core.pairingLink
import app.g7link.android.core.pauseTransfer
import app.g7link.android.core.pcPower
import app.g7link.android.core.pinClipboardHistory
import app.g7link.android.core.queryTimelinePage
import app.g7link.android.core.refresh
import app.g7link.android.core.refreshLocalSend
import app.g7link.android.core.refreshNotificationAccess
import app.g7link.android.core.removeSafFolder
import app.g7link.android.core.resendTimelineEntry
import app.g7link.android.core.resetPairing
import app.g7link.android.core.resumeTransfer
import app.g7link.android.core.retryQueueItem
import app.g7link.android.core.ring
import app.g7link.android.core.runClipSuggestion
import app.g7link.android.core.sendFiles
import app.g7link.android.core.sendFolder
import app.g7link.android.core.setAgentApps
import app.g7link.android.core.setAwayMode
import app.g7link.android.core.setBleLink
import app.g7link.android.core.setBtMedia
import app.g7link.android.core.setClipboardHistoryEnabled
import app.g7link.android.core.setLocalSendEnabled
import app.g7link.android.core.setMicEnabled
import app.g7link.android.core.setPairingScreenOpen
import app.g7link.android.core.setPcAudio
import app.g7link.android.core.setReconnect
import app.g7link.android.core.setStorageEnabled
import app.g7link.android.core.setTimelineRetentionDays
import app.g7link.android.core.start
import app.g7link.android.core.stopKeyboardFromPc
import app.g7link.android.core.stopRinging
import app.g7link.android.core.unpair
import app.g7link.android.core.wake
import app.g7link.android.mirror.MirrorService
import app.g7link.android.recorder.RecorderService
import app.g7link.android.service.ConnectionService
import app.g7link.android.ui.agents.AgentSessionScreen
import app.g7link.android.ui.agents.AgentThreadScreen
import app.g7link.android.ui.agents.AgentsScreen
import app.g7link.android.ui.deck.DeckScreen
import app.g7link.android.ui.guide.FeaturesGuideScreen
import app.g7link.android.ui.guide.GuideHighlightTarget
import app.g7link.android.ui.home.HomeScreen
import app.g7link.android.ui.capture.PcShotActivity
import androidx.lifecycle.repeatOnLifecycle
import app.g7link.android.ui.pairing.PairingActions
import app.g7link.android.ui.player.LocalMiniPlayerInset
import app.g7link.android.ui.player.PlayerLayer
import app.g7link.android.ui.player.rememberMiniPlayerInset
import app.g7link.android.ui.pairing.PairingScreen
import app.g7link.android.ui.recorder.RecorderScreen
import app.g7link.android.ui.remote.RemoteMode
import app.g7link.android.ui.remote.RemoteScreen
import app.g7link.android.ui.settings.RelaySettingsDialog
import app.g7link.android.ui.settings.SettingsScreen
import app.g7link.android.ui.theme.Appearance
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.g7Page
import app.g7link.android.ui.theme.g7Crossfade
import app.g7link.android.ui.walkthrough.WelcomeScreen
import app.g7link.android.ui.walkthrough.WalkthroughStep
import app.g7link.android.ui.walkthrough.resolveStartupWalkthrough
import app.g7link.android.ui.webcam.WebcamScreen
import app.g7link.android.webcam.WebcamService
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

private sealed interface ScreenRoute {
    data object Starting : ScreenRoute
    data class Failed(val message: String) : ScreenRoute
    data object Walkthrough : ScreenRoute
    data object Pairing : ScreenRoute
    data class Webcam(val pcId: String) : ScreenRoute
    data class Recorder(val pcId: String) : ScreenRoute
    data class Deck(val pcId: String) : ScreenRoute
    data class Desk(val pcId: String) : ScreenRoute
    data class Remote(val pcId: String) : ScreenRoute
    data class Agents(val pcId: String) : ScreenRoute
    data class AgentThread(val pcId: String, val threadId: String) : ScreenRoute
    data class AgentSession(val pcId: String, val sessionId: String) : ScreenRoute
    data object Main : ScreenRoute
}

@Composable
internal fun App(
    core: Core,
    state: CoreState,
    appearance: Appearance,
    preferences: Preferences,
    requestedRemotePc: String?,
    requestedRemoteMode: RemoteMode,
    onRemoteConsumed: () -> Unit,
    requestedDeckPc: String?,
    onDeckConsumed: () -> Unit,
    requestedRecordPc: String?,
    onRecordConsumed: () -> Unit,
    requestedWebcamPc: String?,
    requestedWebcamAutoStart: Boolean,
    requestedWebcamHeight: Int?,
    requestedWebcamCamera: String?,
    onWebcamConsumed: () -> Unit,
    onActiveRemoteChanged: (String?) -> Unit,
    requestedElevatedSettings: Boolean,
    onElevatedSettingsConsumed: () -> Unit,
    requestedAgentPc: String?,
    requestedAgentThread: String?,
    requestedAgentSession: String?,
    onAgentConsumed: () -> Unit,
) {
    var tab by rememberSaveable { mutableStateOf(Tab.Home) }
    var pairing by rememberSaveable { mutableStateOf(false) }
    var manualWalkthroughOpen by rememberSaveable { mutableStateOf(false) }
    var activeFirstRunWalkthrough by rememberSaveable { mutableStateOf(false) }
    var pendingHighlightTarget by rememberSaveable { mutableStateOf<GuideHighlightTarget?>(null) }
    var remotePcId by rememberSaveable { mutableStateOf<String?>(null) }
    var remoteInitialMode by rememberSaveable { mutableStateOf(RemoteMode.Touchpad) }
    var deckPcId by rememberSaveable { mutableStateOf<String?>(null) }
    var deskPcId by rememberSaveable { mutableStateOf<String?>(null) }
    var recordPcId by rememberSaveable { mutableStateOf<String?>(null) }
    var webcamPcId by rememberSaveable { mutableStateOf<String?>(null) }
    var webcamAutoStart by rememberSaveable { mutableStateOf(false) }
    var webcamInitialHeight by rememberSaveable { mutableStateOf<Int?>(null) }
    var webcamInitialCamera by rememberSaveable { mutableStateOf<String?>(null) }
    var agentsPcId by rememberSaveable { mutableStateOf<String?>(null) }
    var agentThreadId by rememberSaveable { mutableStateOf<String?>(null) }
    var agentSessionId by rememberSaveable { mutableStateOf<String?>(null) }
    val walkthroughPersistence by preferences.walkthrough.collectAsStateWithLifecycle()
    val startupWalkthrough = remember(walkthroughPersistence, state.devices.isNotEmpty(), activeFirstRunWalkthrough) {
        resolveStartupWalkthrough(
            persistence = walkthroughPersistence,
            hasPairedDevices = state.devices.isNotEmpty(),
            walkthroughAlreadyActive = activeFirstRunWalkthrough,
        )
    }
    LaunchedEffect(state.status, startupWalkthrough.showWalkthrough, walkthroughPersistence.completed) {
        if (walkthroughPersistence.completed) {
            activeFirstRunWalkthrough = false
        } else if (state.status is CoreStatus.Ready && startupWalkthrough.showWalkthrough) {
            activeFirstRunWalkthrough = true
        }
    }
    LaunchedEffect(state.status, startupWalkthrough.markCompletedAutomatically) {
        if (state.status is CoreStatus.Ready && startupWalkthrough.markCompletedAutomatically) {
            preferences.updateWalkthrough { it.copy(completed = true) }
        }
    }
    val snackbar = remember { SnackbarHostState() }
    val appScope = androidx.compose.runtime.rememberCoroutineScope()
    val undoLabel = stringResource(R.string.send_queue_undo)
    LaunchedEffect(Unit) { core.messages.collect { snackbar.showSnackbar(it) } }
    // A screenshot of a PC opens to crop once it's here and the app is in view.
    val shotContext = LocalContext.current
    val shotLifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(shotLifecycle) {
        shotLifecycle.repeatOnLifecycle(androidx.lifecycle.Lifecycle.State.STARTED) {
            core.pcCapture.shot.collect { shot ->
                if (shot != null) {
                    runCatching { shotContext.startActivity(PcShotActivity.intent(shotContext, shot)) }
                    core.pcCapture.shotShown(shot)
                }
            }
        }
    }
    LaunchedEffect(undoLabel) {
        core.queuedNotices.collectLatest { notice ->
            val result = snackbar.showSnackbar(
                message = notice.message,
                actionLabel = undoLabel,
                duration = androidx.compose.material3.SnackbarDuration.Short,
            )
            if (result == androidx.compose.material3.SnackbarResult.ActionPerformed) {
                if (notice.queueId != null) {
                    core.cancelQueueItem(notice.queueId)
                } else if (notice.peerId != null) {
                    core.cancelAllQueueItems(notice.peerId)
                }
            }
        }
    }
    LaunchedEffect(Unit) {
        core.clipSuggestions.collectLatest { notice ->
            val result = snackbar.showSnackbar(
                message = notice.message,
                actionLabel = notice.actionLabel,
                duration = androidx.compose.material3.SnackbarDuration.Short,
            )
            if (result == androidx.compose.material3.SnackbarResult.ActionPerformed) {
                core.runClipSuggestion(notice.suggestion)
            }
        }
    }

    LaunchedEffect(requestedElevatedSettings) {
        if (!requestedElevatedSettings) return@LaunchedEffect
        pairing = false
        pendingHighlightTarget = GuideHighlightTarget.SETTINGS_CONTROL
        tab = Tab.Settings
        onElevatedSettingsConsumed()
    }
    LaunchedEffect(requestedRemotePc, state.devices) {
        val req = requestedRemotePc ?: return@LaunchedEffect
        val target = if (req == "first") state.devices.firstOrNull()?.id else state.device(req)?.id
        if (target != null) {
            recordPcId = null
            deckPcId = null
            deskPcId = null
            webcamPcId = null
            remoteInitialMode = requestedRemoteMode
            remotePcId = target
            onRemoteConsumed()
        }
    }

    LaunchedEffect(requestedDeckPc, state.devices) {
        val req = requestedDeckPc ?: return@LaunchedEffect
        val target = if (req == "first") state.devices.firstOrNull()?.id else state.device(req)?.id
        if (target != null) {
            remotePcId = null
            recordPcId = null
            deskPcId = null
            webcamPcId = null
            deckPcId = target
            onDeckConsumed()
        }
    }

    LaunchedEffect(requestedRecordPc, state.devices) {
        val req = requestedRecordPc ?: return@LaunchedEffect
        val target = if (req == "first") state.devices.firstOrNull()?.id else state.device(req)?.id
        if (target != null) {
            remotePcId = null
            deckPcId = null
            deskPcId = null
            webcamPcId = null
            recordPcId = target
            onRecordConsumed()
        }
    }

    LaunchedEffect(requestedWebcamPc, state.devices) {
        val req = requestedWebcamPc ?: return@LaunchedEffect
        val target = if (req == "first") state.devices.firstOrNull()?.id else state.device(req)?.id
        if (target != null) {
            remotePcId = null
            deckPcId = null
            deskPcId = null
            recordPcId = null
            webcamAutoStart = requestedWebcamAutoStart
            webcamInitialHeight = requestedWebcamHeight
            webcamInitialCamera = requestedWebcamCamera
            webcamPcId = target
            onWebcamConsumed()
        }
    }

    LaunchedEffect(requestedAgentPc, requestedAgentThread, requestedAgentSession, state.devices) {
        val req = requestedAgentPc ?: return@LaunchedEffect
        val target = state.device(req)?.id
        if (target != null) {
            remotePcId = null
            deckPcId = null
            deskPcId = null
            recordPcId = null
            webcamPcId = null
            pairing = false
            agentsPcId = target
            agentThreadId = requestedAgentThread
            agentSessionId = requestedAgentSession.takeIf { requestedAgentThread == null }
        }
        // A PC that isn't paired (anymore): nothing to open.
        if (target != null || state.status is CoreStatus.Ready) onAgentConsumed()
    }

    val remoteDevice = remotePcId?.let { state.device(it) }
    val agentsDevice = agentsPcId?.let { state.device(it) }
    val openAgentThread = agentThreadId
    val openAgentSession = agentSessionId
    val deckDevice = deckPcId?.let { state.device(it) }
    val deskDevice = deskPcId?.let { state.device(it) }
    val recordDevice = recordPcId?.let { state.device(it) }
    val webcamDevice = webcamPcId?.let { state.device(it) }
    LaunchedEffect(remoteDevice?.id) {
        onActiveRemoteChanged(remoteDevice?.id)
    }

    val actions = remember(core) {
        object : PairingActions {
            override fun visible(open: Boolean) = core.setPairingScreenOpen(open)
            override fun join(link: String) = core.joinWithLink(link)
            override fun pairNearby(id: String) = core.pairNearby(id)
            override fun confirm(matches: Boolean) = core.confirmCode(matches)
            override fun reset() = core.resetPairing()
            override suspend fun showCode(): String? = core.pairingLink()
        }
    }

    val showWalkthrough = manualWalkthroughOpen ||
        (state.status is CoreStatus.Ready && startupWalkthrough.showWalkthrough)

    val currentRoute: ScreenRoute = when {
        state.status is CoreStatus.Starting -> ScreenRoute.Starting
        state.status is CoreStatus.Failed -> ScreenRoute.Failed(state.status.message)
        showWalkthrough -> ScreenRoute.Walkthrough
        pairing || state.pairing != PairingState.Idle -> ScreenRoute.Pairing
        webcamDevice != null -> ScreenRoute.Webcam(webcamDevice.id)
        recordDevice != null -> ScreenRoute.Recorder(recordDevice.id)
        deckDevice != null -> ScreenRoute.Deck(deckDevice.id)
        deskDevice != null -> ScreenRoute.Desk(deskDevice.id)
        remoteDevice != null -> ScreenRoute.Remote(remoteDevice.id)
        agentsDevice != null && openAgentThread != null -> ScreenRoute.AgentThread(agentsDevice.id, openAgentThread)
        agentsDevice != null && openAgentSession != null -> ScreenRoute.AgentSession(agentsDevice.id, openAgentSession)
        agentsDevice != null -> ScreenRoute.Agents(agentsDevice.id)
        else -> ScreenRoute.Main
    }

    val reducedMotion = LocalReducedMotion.current
    AnimatedContent(
        targetState = currentRoute,
        transitionSpec = {
            val instant = reducedMotion || initialState is ScreenRoute.Starting
            when {
                targetState !is ScreenRoute.Main && initialState is ScreenRoute.Main -> g7Page(forward = true, instant)
                targetState is ScreenRoute.Main && initialState !is ScreenRoute.Main -> g7Page(forward = false, instant)
                else -> g7Crossfade(instant)
            }
        },
        label = "screen_route",
    ) { route ->
        when (route) {
            ScreenRoute.Starting -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                if (reducedMotion) {
                    CircularProgressIndicator(progress = { 0.75f })
                } else {
                    CircularProgressIndicator()
                }
            }
            is ScreenRoute.Failed -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.core_failed, route.message))
            }
            ScreenRoute.Walkthrough -> {
                BackHandler(enabled = manualWalkthroughOpen) { manualWalkthroughOpen = false }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    WelcomeScreen(
                        state = state,
                        onPair = {
                            manualWalkthroughOpen = false
                            activeFirstRunWalkthrough = false
                            tab = Tab.Home
                            preferences.updateWalkthrough {
                                it.copy(completed = true, currentStepIndex = WalkthroughStep.Done.index)
                            }
                            pairing = true
                        },
                        onAccessChanged = core::refreshNotificationAccess,
                        modifier = Modifier.fillMaxSize().padding(padding),
                    )
                }
            }
            ScreenRoute.Pairing -> {
                BackHandler(enabled = pairing || state.devices.isNotEmpty()) { core.resetPairing(); pairing = false }
                PairingScreen(state, actions, cancellable = pairing || state.devices.isNotEmpty()) { pairing = false }
            }
            is ScreenRoute.Webcam -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { webcamPcId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    WebcamScreen(
                        device = dev,
                        autoStart = webcamAutoStart,
                        initialHeight = webcamInitialHeight,
                        initialCamera = webcamInitialCamera,
                        onAutoStartConsumed = {
                            webcamAutoStart = false
                            webcamInitialHeight = null
                            webcamInitialCamera = null
                        },
                        onAccessChanged = core::refreshNotificationAccess,
                        onBack = { webcamPcId = null },
                        modifier = Modifier.fillMaxSize().padding(padding),
                    )
                }
            }
            is ScreenRoute.Recorder -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { recordPcId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    RecorderScreen(
                        device = dev,
                        state = state,
                        core = core,
                        onBack = { recordPcId = null },
                        modifier = Modifier.fillMaxSize().padding(padding),
                    )
                }
            }
            is ScreenRoute.Deck -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { deckPcId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    DeckScreen(
                        device = dev,
                        core = core,
                        onBack = { deckPcId = null },
                        modifier = Modifier.fillMaxSize().padding(padding),
                    )
                }
            }
            is ScreenRoute.Desk -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { deskPcId = null }
                app.g7link.android.ui.desk.DeskScreen(
                    device = dev,
                    core = core,
                    onBack = { deskPcId = null },
                    onOpenRemote = { mode ->
                        val id = dev.id
                        deskPcId = null
                        remoteInitialMode = mode
                        remotePcId = id
                    },
                    onOpenDeck = {
                        val id = dev.id
                        deskPcId = null
                        deckPcId = id
                    },
                    onOpenAgents = {
                        val id = dev.id
                        deskPcId = null
                        agentThreadId = null
                        agentSessionId = null
                        agentsPcId = id
                    },
                    modifier = Modifier.fillMaxSize(),
                )
            }
            is ScreenRoute.Agents -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { agentsPcId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    AgentsScreen(
                        device = dev,
                        core = core,
                        onOpenThread = { agentThreadId = it },
                        onOpenSession = { agentSessionId = it },
                        onBack = { agentsPcId = null },
                        modifier = Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding),
                    )
                }
            }
            is ScreenRoute.AgentSession -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { agentSessionId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    AgentSessionScreen(
                        device = dev,
                        core = core,
                        sessionId = route.sessionId,
                        onOpenThread = { threadId ->
                            // Continued here: it's a thread now; Back from it goes to the list.
                            agentSessionId = null
                            agentThreadId = threadId
                        },
                        onBack = { agentSessionId = null },
                        modifier = Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding),
                    )
                }
            }
            is ScreenRoute.AgentThread -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { agentThreadId = null }
                Scaffold(
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    AgentThreadScreen(
                        device = dev,
                        core = core,
                        threadId = route.threadId,
                        onBack = { agentThreadId = null },
                        modifier = Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding),
                    )
                }
            }
            is ScreenRoute.Remote -> {
                val dev = state.device(route.pcId) ?: return@AnimatedContent
                BackHandler { remotePcId = null }
                val sensitivity by preferences.touchpadSensitivity.collectAsStateWithLifecycle()
                val touchpadHaptics by preferences.touchpadHaptics.collectAsStateWithLifecycle()
                Scaffold(
                    contentWindowInsets = androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0),
                    snackbarHost = { SnackbarHost(snackbar) },
                ) { padding ->
                    RemoteScreen(
                        device = dev,
                        core = core,
                        sensitivity = sensitivity,
                        haptics = touchpadHaptics,
                        initialMode = remoteInitialMode,
                        onBack = { remotePcId = null },
                        modifier = Modifier.fillMaxSize().padding(padding),
                    )
                }
            }
            ScreenRoute.Main -> Box(Modifier.fillMaxSize()) {
                BackHandler(enabled = tab != Tab.Home) { tab = Tab.Home }
                // What plays on a PC: the mini player above the tabs, the full player over everything (ui/player).
                // It owns the inset lists keep clear of; Back closes the full player first (its handler comes later).
                var bottomBarHeight by remember { mutableStateOf(0.dp) }
                val density = LocalDensity.current
                CompositionLocalProvider(LocalMiniPlayerInset provides rememberMiniPlayerInset()) {
                    Scaffold(
                        containerColor = androidx.compose.ui.graphics.Color.Transparent,
                        snackbarHost = { SnackbarHost(snackbar) },
                        bottomBar = {
                            G7BottomBar(
                                selectedTab = tab,
                                onSelectTab = { tab = it },
                                modifier = Modifier.onSizeChanged { size -> bottomBarHeight = with(density) { size.height.toDp() } },
                            )
                        },
                    ) { padding ->
                        val context = LocalContext.current
                        val mirrorSession by MirrorService.session.collectAsStateWithLifecycle()
                        val webcamSession by WebcamService.session.collectAsStateWithLifecycle()
                        val micStreamingTo by app.g7link.android.mic.MicService.streaming.collectAsStateWithLifecycle()
                        val pcCaptureStates by core.pcCapture.states.collectAsStateWithLifecycle()
                        val recorderFlow = remember {
                            RecorderService.session.distinctUntilChanged { a, b ->
                                a.active == b.active &&
                                    a.paused == b.paused &&
                                    a.pcId == b.pcId &&
                                    (a.elapsedMs / 1000L) == (b.elapsedMs / 1000L)
                            }
                        }
                        val recorderInitial = remember { RecorderService.currentSession() }
                        val recorderSession by recorderFlow.collectAsStateWithLifecycle(recorderInitial)
                        val touchpadSensitivity by preferences.touchpadSensitivity.collectAsStateWithLifecycle()
                        val suggestClipboardActions by preferences.suggestClipboardActions.collectAsStateWithLifecycle()
                        val volumeKeysControlPc by preferences.volumeKeysControlPc.collectAsStateWithLifecycle()
                        val touchpadHaptics by preferences.touchpadHaptics.collectAsStateWithLifecycle()
                        val backgroundServiceEnabled by preferences.backgroundServiceEnabled.collectAsStateWithLifecycle()
                        val startWithoutAsking by app.g7link.android.service.PcAutoStart.pcs(context).collectAsStateWithLifecycle()
                        val saveableStateHolder = androidx.compose.runtime.saveable.rememberSaveableStateHolder()

                        // Tabs slide in from the side of the tab you picked.
                        AnimatedContent(
                            targetState = tab,
                            transitionSpec = {
                                g7Page(forward = targetState.ordinal > initialState.ordinal, reducedMotion)
                            },
                            modifier = Modifier
                                .fillMaxSize()
                                .padding(top = padding.calculateTopPadding(), bottom = padding.calculateBottomPadding()),
                            label = "main_tab",
                        ) { shownTab ->
                            when (shownTab) {
                                Tab.Home -> saveableStateHolder.SaveableStateProvider("tab_home") {
                                    HomeScreen(
                                        state = state,
                                        onRing = core::ring,
                                        onStopRinging = core::stopRinging,
                                        onPairNew = { pairing = true },
                                        onRefresh = core::refresh,
                                        onPower = { id, sleep, onDone -> core.pcPower(id, sleep, onDone = onDone) },
                                        onWake = core::wake,
                                        onSetReconnect = core::setReconnect,
                                        onRemote = { id ->
                                            remoteInitialMode = RemoteMode.Touchpad
                                            remotePcId = id
                                        },
                                        onDeck = { id ->
                                            deckPcId = id
                                        },
                                        onDesk = { id ->
                                            deskPcId = id
                                        },
                                        onAgents = { id ->
                                            agentThreadId = null
                                            agentSessionId = null
                                            agentsPcId = id
                                        },
                                        onAgentThread = { id, threadId ->
                                            agentSessionId = null
                                            agentThreadId = threadId
                                            agentsPcId = id
                                        },
                                        onAgentSession = { id, sessionId ->
                                            agentThreadId = null
                                            agentSessionId = sessionId
                                            agentsPcId = id
                                        },
                                        onRecord = { id ->
                                            recordPcId = id
                                        },
                                        onWebcam = { id ->
                                            webcamAutoStart = false
                                            webcamPcId = id
                                        },
                                        updater = (context.applicationContext as G7LinkApplication).updater,
                                        onSendFiles = core::sendFiles,
                                        onSendFolder = core::sendFolder,
                                        onAccessChanged = core::refreshNotificationAccess,
                                        onShowAwaySwitch = {
                                            pendingHighlightTarget = GuideHighlightTarget.SETTINGS_AWAY
                                            tab = Tab.Settings
                                        },
                                        onCancelTransfer = core::cancelTransfer,
                                        onPauseTransfer = core::pauseTransfer,
                                        onResumeTransfer = core::resumeTransfer,
                                        onAcceptTransfer = core::acceptTransfer,
                                        onCancelQueueItem = core::cancelQueueItem,
                                        onCancelAllQueueItems = { core.cancelAllQueueItems(null) },
                                        onRetryQueueItem = core::retryQueueItem,
                                        onClearFinishedQueueItems = { core.clearFinishedQueueItems(null) },
                                        onRefreshLocalSend = core::refreshLocalSend,
                                        onAllowStorage = { pcId -> core.setStorageEnabled(pcId, true) },
                                        onDismissStorageRequest = core::dismissStorageRequest,
                                        onAcceptWebcamRequest = { req ->
                                            core.clearWebcamRequest(req.pcId)
                                            webcamInitialHeight = req.height
                                            webcamInitialCamera = req.camera
                                            webcamAutoStart = true
                                            webcamPcId = req.pcId
                                        },
                                        onDismissWebcamRequest = { core.clearWebcamRequest() },
                                        onCopyClipboardHistory = core::copyClipboardHistory,
                                        onPinClipboardHistory = core::pinClipboardHistory,
                                        onDeleteClipboardHistory = core::deleteClipboardHistory,
                                        onClearClipboardHistory = core::clearClipboardHistory,
                                        loadClipboardHistoryImage = core::clipboardHistoryImage,
                                        queryTimelinePage = { kind, dev, search, offset ->
                                            core.queryTimelinePage(kind, dev, search, offset)
                                        },
                                        onDeleteTimelineEntry = core::deleteTimelineEntry,
                                        onClearTimeline = core::clearTimeline,
                                        onResendTimelineEntry = core::resendTimelineEntry,
                                        onSetPcAudio = core::setPcAudio,
                                        onSetBtMedia = core::setBtMedia,
                                        onStopKeyboardFromPc = core::stopKeyboardFromPc,
                                        onListPcFiles = core::listPcFiles,
                                        onDownloadPcFile = core::downloadPcFile,
                                        onOpenLink = { id, url ->
                                            appScope.launch { snackbar.showSnackbar(core.openLinkOnPc(id, url)) }
                                        },
                                        pcCapture = pcCaptureStates,
                                        onPcScreenshot = core.pcCapture::screenshot,
                                        onPcRecord = core.pcCapture::toggleRecording,
                                        mirrorSession = mirrorSession,
                                        webcamSession = webcamSession,
                                        recorderSession = recorderSession,
                                        micStreamingTo = micStreamingTo,
                                        onDeclineMicRequest = core::declineMicRequest,
                                        onStartMic = { pcId ->
                                            // Asks for the microphone permission if needed, then starts.
                                            context.startActivity(
                                                android.content.Intent(context, app.g7link.android.mic.MicStartActivity::class.java)
                                                    .putExtra(app.g7link.android.mic.MicStartActivity.EXTRA_PC, pcId),
                                            )
                                        },
                                        onStopMic = { app.g7link.android.mic.MicService.stopFromUser(context) },
                                        onStopMirror = { MirrorService.stopCurrent() },
                                        onOpenWebcam = { pcId ->
                                            webcamAutoStart = false
                                            webcamPcId = pcId
                                        },
                                        onStopWebcam = { WebcamService.stop(context) },
                                        onOpenRecorder = { pcId -> recordPcId = pcId },
                                        onStopRecorder = { RecorderService.stop(context) },
                                        showWhatsNewGuideBanner = startupWalkthrough.showWhatsNewGuideBanner,
                                        backgroundServiceEnabled = backgroundServiceEnabled,
                                        onTurnOnBackgroundService = {
                                            preferences.updateBackgroundServiceEnabled(true)
                                            core.start()
                                            ConnectionService.start(context)
                                        },
                                        onDismissWhatsNewGuide = {
                                            preferences.updateWalkthrough { it.dismissWhatsNewGuide() }
                                        },
                                        onOpenFeaturesGuide = {
                                            preferences.updateWalkthrough { it.dismissWhatsNewGuide() }
                                            tab = Tab.Guide
                                        },
                                        onOpenWalkthrough = {
                                            preferences.updateWalkthrough { it.goToStep(WalkthroughStep.Welcome) }
                                            manualWalkthroughOpen = true
                                        },
                                        highlightTarget = pendingHighlightTarget,
                                        onHighlightConsumed = { pendingHighlightTarget = null },
                                        modifier = Modifier.fillMaxSize(),
                                    )
                                }
                                Tab.Guide -> saveableStateHolder.SaveableStateProvider("tab_guide") {
                                    FeaturesGuideScreen(
                                        state = state,
                                        onShowMe = { target ->
                                            core.resetPairing()
                                            pairing = false
                                            pendingHighlightTarget = target
                                            tab = when (target) {
                                                GuideHighlightTarget.HOME_PAIR_PC,
                                                GuideHighlightTarget.HOME_PC_CARD,
                                                GuideHighlightTarget.HOME_PC_AUDIO,
                                                GuideHighlightTarget.HOME_CLIPBOARD_HISTORY,
                                                GuideHighlightTarget.HOME_TIMELINE,
                                                GuideHighlightTarget.HOME_SEND_QUEUE,
                                                GuideHighlightTarget.HOME_SETUP_PERMISSIONS,
                                                GuideHighlightTarget.HOME_LOCALSEND -> Tab.Home
                                                GuideHighlightTarget.SETTINGS_AWAY,
                                                GuideHighlightTarget.SETTINGS_NOTIFICATIONS,
                                                GuideHighlightTarget.SETTINGS_CONTROL,
                                                GuideHighlightTarget.SETTINGS_BACKGROUND,
                                                GuideHighlightTarget.SETTINGS_CALLS_CONTACTS,
                                                GuideHighlightTarget.SETTINGS_PHOTOS_STORAGE,
                                                GuideHighlightTarget.SETTINGS_CLIPBOARD,
                                                GuideHighlightTarget.SETTINGS_LOCALSEND,
                                                GuideHighlightTarget.SETTINGS_DATA_STORAGE -> Tab.Settings
                                            }
                                        },
                                        onOpenWalkthrough = {
                                            core.resetPairing()
                                            pairing = false
                                            preferences.updateWalkthrough { it.goToStep(WalkthroughStep.Welcome) }
                                            manualWalkthroughOpen = true
                                        },
                                        onPairNew = { pairing = true },
                                        onAccessChanged = core::refreshNotificationAccess,
                                        modifier = Modifier.fillMaxSize(),
                                    )
                                }
                                Tab.Settings -> saveableStateHolder.SaveableStateProvider("tab_settings") {
                                    var relaySettingsOpen by remember { mutableStateOf(false) }
                                    if (relaySettingsOpen) {
                                        RelaySettingsDialog(
                                            core = core,
                                            awayMode = state.awayMode,
                                            onDismiss = { relaySettingsOpen = false },
                                        )
                                    }
                                    SettingsScreen(
                                        state = state,
                                        appearance = appearance,
                                        onAppearance = preferences::update,
                                        touchpadSensitivity = touchpadSensitivity,
                                        onTouchpadSensitivity = preferences::updateTouchpadSensitivity,
                                        onUnpair = core::unpair,
                                        onPairNew = { pairing = true },
                                        onAccessChanged = core::refreshNotificationAccess,
                                        updater = (context.applicationContext as G7LinkApplication).updater,
                                        core = core,
                                        onSetStorageEnabled = core::setStorageEnabled,
                                        onSetMicEnabled = core::setMicEnabled,
                                        onSetBtMedia = core::setBtMedia,
                                        onSetBleLink = core::setBleLink,
                                        onSetAgentApps = core::setAgentApps,
                                        startWithoutAsking = startWithoutAsking,
                                        onSetStartWithoutAsking = { pc, on -> app.g7link.android.service.PcAutoStart.set(context, pc, on) },
                                        onAddSafFolder = core::addSafFolder,
                                        onRemoveSafFolder = core::removeSafFolder,
                                        onSetClipboardHistoryEnabled = core::setClipboardHistoryEnabled,
                                        onClearClipboardHistory = core::clearClipboardHistory,
                                        suggestClipboardActions = suggestClipboardActions,
                                        onSetSuggestClipboardActions = preferences::updateSuggestClipboardActions,
                                        touchpadHaptics = touchpadHaptics,
                                        onSetTouchpadHaptics = preferences::updateTouchpadHaptics,
                                        volumeKeysControlPc = volumeKeysControlPc,
                                        onSetVolumeKeysControlPc = preferences::updateVolumeKeysControlPc,
                                        backgroundServiceEnabled = backgroundServiceEnabled,
                                        onToggleBackgroundService = { enabled ->
                                            preferences.updateBackgroundServiceEnabled(enabled)
                                            if (enabled) {
                                                core.start()
                                                ConnectionService.start(context)
                                            } else {
                                                ConnectionService.stop(context)
                                            }
                                        },
                                        onSetTimelineRetentionDays = core::setTimelineRetentionDays,
                                        onClearTimeline = core::clearTimeline,
                                        onClearMessageCache = core::clearMessageCache,
                                        onClearPhotoCache = core::clearPhotoThumbnailsCache,
                                        onClearReceivedFileHistory = core::clearReceivedFileHistory,
                                        onClearEverything = core::clearEverything,
                                        onToggleLocalSend = core::setLocalSendEnabled,
                                        onToggleAwayMode = core::setAwayMode,
                                        onOpenRelaySettings = { relaySettingsOpen = true },
                                        onOpenWalkthrough = {
                                            preferences.updateWalkthrough { it.goToStep(WalkthroughStep.Welcome) }
                                            manualWalkthroughOpen = true
                                        },
                                        highlightTarget = pendingHighlightTarget,
                                        onHighlightConsumed = { pendingHighlightTarget = null },
                                        modifier = Modifier.fillMaxSize(),
                                    )
                                }
                            }
                        }
                    }
                }
                PlayerLayer(bottomBarHeight = bottomBarHeight)
            }
        }
    }
}
