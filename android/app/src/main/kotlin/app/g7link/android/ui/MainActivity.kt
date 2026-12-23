// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.background
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import app.g7link.android.G7LinkApplication
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.CoreState
import app.g7link.android.core.CoreStatus
import app.g7link.android.core.LocalNetwork
import app.g7link.android.core.PairingState
import app.g7link.android.mirror.MirrorService
import app.g7link.android.recorder.RecorderService
import app.g7link.android.service.ConnectionService
import app.g7link.android.ui.agents.AgentFocus
import app.g7link.android.ui.agents.AgentSessionScreen
import app.g7link.android.ui.agents.AgentThreadScreen
import app.g7link.android.ui.agents.AgentsModel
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
import app.g7link.android.ui.pairing.PairingLinkDialog
import app.g7link.android.ui.pairing.PairingScreen
import app.g7link.android.ui.recorder.RecorderScreen
import app.g7link.android.ui.remote.RemoteMode
import app.g7link.android.ui.remote.RemoteScreen
import app.g7link.android.ui.settings.RelaySettingsDialog
import app.g7link.android.ui.settings.SettingsScreen
import app.g7link.android.ui.theme.Appearance
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.G7LinkTheme
import app.g7link.android.ui.theme.g7Page
import app.g7link.android.ui.theme.g7Crossfade
import app.g7link.android.ui.theme.g7StateFraction
import androidx.compose.ui.graphics.graphicsLayer
import app.g7link.android.ui.walkthrough.WelcomeScreen
import app.g7link.android.ui.walkthrough.WalkthroughStep
import app.g7link.android.ui.walkthrough.resolveStartupWalkthrough
import app.g7link.android.ui.webcam.WebcamScreen
import app.g7link.android.webcam.WebcamService
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    @Volatile
    private var activeRemotePcId: String? = null
    private var requestedRemotePc by mutableStateOf<String?>(null)
    private var requestedRemoteMode by mutableStateOf(RemoteMode.Touchpad)
    private var requestedDeckPc by mutableStateOf<String?>(null)
    private var requestedRecordPc by mutableStateOf<String?>(null)

    /** An agent thread to open, from its notification: the PC, and the thread (null for the list). */
    private var requestedAgentPc by mutableStateOf<String?>(null)
    private var requestedAgentThread by mutableStateOf<String?>(null)

    /** A followed session to open, from its notification (with [requestedAgentPc]). */
    private var requestedAgentSession by mutableStateOf<String?>(null)

    /**
     * A pairing link that arrived from outside the app (a web page, another app, the system
     * camera). Pairing waits for the user to confirm: any app or site can send such a link,
     * and pairing grants that PC this phone's notifications and messages.
     */
    private var pendingPairingLink by mutableStateOf<String?>(null)
    private var requestedWebcamPc by mutableStateOf<String?>(null)
    private var requestedWebcamAutoStart by mutableStateOf(false)
    private var requestedWebcamHeight by mutableStateOf<Int?>(null)
    private var requestedWebcamCamera by mutableStateOf<String?>(null)
    private var requestedElevatedSettings by mutableStateOf(false)

    private val permissions =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            // The local network may have just been allowed: reconnect now.
            (application as G7LinkApplication).core.refreshNotificationAccess()
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val core = (application as G7LinkApplication).core
        val preferences = Preferences(this)
        StarNotification.onAppOpened(this)

        // Notifications (transfers, calls, requests from PCs) and, on Android
        // 17, the local network, without which no PC can be reached.
        window.decorView.post {
            val wanted = buildList {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) add(Manifest.permission.POST_NOTIFICATIONS)
                if (LocalNetwork.needed()) add(LocalNetwork.PERMISSION)
            }.filter { checkSelfPermission(it) != android.content.pm.PackageManager.PERMISSION_GRANTED }
            if (wanted.isNotEmpty()) permissions.launch(wanted.toTypedArray())
        }
        if (savedInstanceState != null) {
            pendingPairingLink = savedInstanceState.getString(STATE_PENDING_PAIRING_LINK)
        } else {
            handlePairingLink(intent)
            handleRemoteIntent(intent)
            handleDeckIntent(intent)
            handleRecordIntent(intent)
            handleWebcamIntent(intent)
            handleElevatedIntent(intent)
            handleAgentIntent(intent)
        }

        setContent {
            val appearance by preferences.appearance.collectAsStateWithLifecycle()
            val state by core.state.collectAsStateWithLifecycle()
            // Stay reachable in the background while a PC is paired.
            LaunchedEffect(state.devices.isNotEmpty(), state.status is CoreStatus.Ready) {
                if (state.devices.isNotEmpty()) {
                    ConnectionService.start(this@MainActivity)
                } else if (state.status is CoreStatus.Ready) {
                    ConnectionService.stop(this@MainActivity)
                }
            }
            LaunchedEffect(state.ringingPeer) {
                if (state.ringingPeer != null) startActivity(RingActivity.intent(this@MainActivity))
            }
            G7LinkTheme(appearance = appearance) {
                // Every screen sits on the theme's background, not the
                // window's (which can't follow the app's own light/dark choice).
                Surface(color = MaterialTheme.colorScheme.background) {
                    App(
                        core = core,
                        state = state,
                        appearance = appearance,
                        preferences = preferences,
                        requestedRemotePc = requestedRemotePc,
                        requestedRemoteMode = requestedRemoteMode,
                        onRemoteConsumed = { requestedRemotePc = null },
                        requestedDeckPc = requestedDeckPc,
                        onDeckConsumed = { requestedDeckPc = null },
                        requestedRecordPc = requestedRecordPc,
                        onRecordConsumed = { requestedRecordPc = null },
                        requestedWebcamPc = requestedWebcamPc,
                        requestedWebcamAutoStart = requestedWebcamAutoStart,
                        requestedWebcamHeight = requestedWebcamHeight,
                        requestedWebcamCamera = requestedWebcamCamera,
                        onWebcamConsumed = {
                            requestedWebcamPc = null
                            requestedWebcamAutoStart = false
                            requestedWebcamHeight = null
                            requestedWebcamCamera = null
                        },
                        onActiveRemoteChanged = { activeRemotePcId = it },
                        requestedElevatedSettings = requestedElevatedSettings,
                        onElevatedSettingsConsumed = { requestedElevatedSettings = false },
                        requestedAgentPc = requestedAgentPc,
                        requestedAgentThread = requestedAgentThread,
                        requestedAgentSession = requestedAgentSession,
                        onAgentConsumed = {
                            requestedAgentPc = null
                            requestedAgentThread = null
                            requestedAgentSession = null
                        },
                    )
                    pendingPairingLink?.let { link ->
                        val clearPending = {
                            pendingPairingLink = null
                            if (intent?.action == Intent.ACTION_VIEW) {
                                setIntent(Intent(this@MainActivity, MainActivity::class.java))
                            }
                        }
                        // Opened by another app (a browser, a chat, the camera): any app can.
                        PairingLinkDialog(
                            link = link,
                            fromOtherApp = true,
                            onConfirm = {
                                clearPending()
                                if (PairingLinks(this@MainActivity).consume(link)) {
                                    core.joinFromOtherApp(link)
                                }
                            },
                            onDismiss = clearPending,
                        )
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        // Links to PCs are checked every 5 s instead of 15 s while the app is on screen.
        (application as G7LinkApplication).core.setInteractive(true)
    }

    override fun onStop() {
        (application as G7LinkApplication).core.setInteractive(false)
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        // Back from Settings, maybe with notification access changed.
        val app = application as G7LinkApplication
        if (app.core.state.value.status is CoreStatus.Ready) {
            app.core.refreshNotificationAccess()
        }
        if (app.updater.enabled) {
            // Back from allowing installs: the update the user started carries on.
            app.updater.onAppResumed()
            lifecycleScope.launch { app.updater.updateIfDue() }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_PENDING_PAIRING_LINK, pendingPairingLink)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handlePairingLink(intent)
        handleRemoteIntent(intent)
        handleDeckIntent(intent)
        handleRecordIntent(intent)
        handleWebcamIntent(intent)
        handleElevatedIntent(intent)
        handleAgentIntent(intent)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        val pcId = activeRemotePcId
        if (pcId != null) {
            when (keyCode) {
                KeyEvent.KEYCODE_VOLUME_DOWN -> {
                    if (event?.repeatCount == 0) {
                        (application as G7LinkApplication).core.remoteSlide(pcId, "next")
                    }
                    return true
                }
                KeyEvent.KEYCODE_VOLUME_UP -> {
                    if (event?.repeatCount == 0) {
                        (application as G7LinkApplication).core.remoteSlide(pcId, "previous")
                    }
                    return true
                }
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent?): Boolean {
        if (activeRemotePcId != null &&
            (keyCode == KeyEvent.KEYCODE_VOLUME_DOWN || keyCode == KeyEvent.KEYCODE_VOLUME_UP)
        ) {
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    private fun handleRemoteIntent(intent: Intent?) {
        val pc = intent?.getStringExtra("remote_pc") ?: return
        val mode = intent.getStringExtra("remote_mode")
        requestedRemoteMode = when {
            mode.equals("presentation", ignoreCase = true) -> RemoteMode.Presentation
            mode.equals("air", ignoreCase = true) ||
                mode.equals("air_mouse", ignoreCase = true) ||
                mode.equals("airmouse", ignoreCase = true) -> RemoteMode.AirMouse
            else -> RemoteMode.Touchpad
        }
        requestedRemotePc = pc
    }

    private fun handleDeckIntent(intent: Intent?) {
        val pc = intent?.getStringExtra("deck_pc") ?: return
        requestedDeckPc = pc
    }

    private fun handleRecordIntent(intent: Intent?) {
        val pc = intent?.getStringExtra("record_pc") ?: return
        requestedRecordPc = pc
    }

    private fun handleWebcamIntent(intent: Intent?) {
        val pc = intent?.getStringExtra("webcam_pc") ?: return
        // Auto-start only for our own request notification (see WebcamRequests).
        requestedWebcamAutoStart = intent.getBooleanExtra("webcam_auto_start", false) &&
            app.g7link.android.webcam.WebcamRequests.consumeAutoStartToken(intent.getStringExtra("webcam_token"))
        requestedWebcamHeight = intent.getIntExtra("webcam_height", 0).takeIf { it > 0 }
        requestedWebcamCamera = intent.getStringExtra("webcam_camera")
        requestedWebcamPc = pc
    }

    /**
     * A PC's pairing QR code opened from another app (e.g. the camera).
     * Each link holds a one-time secret, so a link is used once: Android
     * re-delivers the original intent when the task is restored or reopened
     * from Recents, and that must not start a stale pairing.
     */
    private fun handlePairingLink(intent: Intent?) {
        val link = intent?.takeIf { it.action == Intent.ACTION_VIEW }?.dataString ?: return
        if (!link.startsWith("g7link://pair?")) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (PairingLinks(this).isUsed(link)) return
        pendingPairingLink = link
    }

    private fun handleElevatedIntent(intent: Intent?) {
        if (intent?.getBooleanExtra(EXTRA_OPEN_ELEVATED, false) == true) requestedElevatedSettings = true
    }

    /** An agent thread's notification: its PC and thread, checked before they're used. */
    private fun handleAgentIntent(intent: Intent?) {
        val pc = intent?.getStringExtra(EXTRA_OPEN_AGENT_PC)?.takeIf { AgentsModel.isId(it, max = AgentsModel.MAX_PC_ID) } ?: return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val thread = intent.getStringExtra(EXTRA_OPEN_AGENT_THREAD)?.takeIf { AgentsModel.isId(it) }
        requestedAgentThread = thread
        requestedAgentSession = intent.getStringExtra(EXTRA_OPEN_AGENT_SESSION)?.takeIf { AgentsModel.isId(it) }
        requestedAgentPc = pc
        // A limit reset's Open: the thread with its reply box focused, nothing typed.
        if (thread != null && intent.getBooleanExtra(EXTRA_FOCUS_AGENT_REPLY, false)) AgentFocus.request(pc, thread)
        // Handed over from the PC: the thread where the PC showed it, with the draft from there; nothing else.
        if (thread != null && intent.getBooleanExtra(EXTRA_AGENT_HANDOFF, false)) {
            val seq = intent.getLongExtra(EXTRA_AGENT_HANDOFF_SEQ, 0L).takeIf { it > 0L }?.toULong()
            app.g7link.android.ui.agents.AgentHandoffs.request(pc, thread, seq)
        }
    }

    companion object {
        /** Opens Settings at Elevated (from the notification saying it's paused on a network). */
        const val EXTRA_OPEN_ELEVATED = "open_elevated"

        /** Opens a PC's agent threads, and with [EXTRA_OPEN_AGENT_THREAD] one of them (from its notification). */
        const val EXTRA_OPEN_AGENT_PC = "open_agent_pc"
        const val EXTRA_OPEN_AGENT_THREAD = "open_agent_thread"

        /** With [EXTRA_OPEN_AGENT_PC]: a session started on that PC, followed (from its notification). */
        const val EXTRA_OPEN_AGENT_SESSION = "open_agent_session"

        /** With [EXTRA_OPEN_AGENT_THREAD]: its reply box focused (a limit reset's Open). */
        const val EXTRA_FOCUS_AGENT_REPLY = "focus_agent_reply"

        /** With [EXTRA_OPEN_AGENT_THREAD]: handed over from the PC ("Continue on this phone"), at [EXTRA_AGENT_HANDOFF_SEQ]. */
        const val EXTRA_AGENT_HANDOFF = "agent_handoff"
        const val EXTRA_AGENT_HANDOFF_SEQ = "agent_handoff_seq"
        private const val STATE_PENDING_PAIRING_LINK = "pending_pairing_link"
    }
}

private enum class Tab { Home, Guide, Settings }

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
private fun App(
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

@Composable
private fun G7BottomBar(selectedTab: Tab, onSelectTab: (Tab) -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val line = scheme.outlineVariant
    androidx.compose.foundation.layout.Row(
        modifier = modifier
            .fillMaxWidth()
            .background(scheme.background)
            .drawBehind { drawRect(line, size = androidx.compose.ui.geometry.Size(size.width, 1.dp.toPx())) }
            .windowInsetsPadding(androidx.compose.foundation.layout.WindowInsets.navigationBars)
            .padding(top = 6.dp, bottom = 6.dp)
            .selectableGroup(),
    ) {
        listOf(
            Triple(Tab.Home, app.g7link.android.ui.theme.G7Icons.home, R.string.home_title),
            Triple(Tab.Guide, app.g7link.android.ui.theme.G7Icons.guide, R.string.home_guide_title),
            Triple(Tab.Settings, app.g7link.android.ui.theme.G7Icons.settings, R.string.settings_title),
        ).forEach { (item, icon, label) ->
            val selected = item == selectedTab
            androidx.compose.foundation.layout.Column(
                modifier = Modifier
                    .weight(1f)
                    .selectable(selected = selected, role = Role.Tab) { onSelectTab(item) }
                    .padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(3.dp),
            ) {
                // The tab's colors change as it's drawn, not recomposed.
                val selectedShown = g7StateFraction(selected)
                Box {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = scheme.onSurfaceVariant,
                        modifier = Modifier.size(22.dp).graphicsLayer { alpha = 1f - selectedShown.value },
                    )
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = scheme.primary,
                        modifier = Modifier.size(22.dp).graphicsLayer { alpha = selectedShown.value },
                    )
                }
                val labelIdle = scheme.onSurfaceVariant
                val labelSelected = scheme.onSurface
                androidx.compose.foundation.text.BasicText(
                    stringResource(label),
                    style = MaterialTheme.typography.labelMedium,
                    color = { androidx.compose.ui.graphics.lerp(labelIdle, labelSelected, selectedShown.value) },
                    maxLines = 1,
                )
            }
        }
    }
}
