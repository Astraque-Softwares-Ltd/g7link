// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import app.g7link.android.G7LinkApplication
import app.g7link.android.core.CoreStatus
import app.g7link.android.core.LocalNetwork
import app.g7link.android.core.joinFromOtherApp
import app.g7link.android.core.refreshNotificationAccess
import app.g7link.android.core.remoteSlide
import app.g7link.android.core.setInteractive
import app.g7link.android.service.ConnectionService
import app.g7link.android.ui.agents.AgentFocus
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.pairing.PairingLinkDialog
import app.g7link.android.ui.remote.RemoteMode
import app.g7link.android.ui.theme.G7LinkTheme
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
