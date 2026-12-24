// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import android.app.Activity
import android.content.res.Configuration
import android.view.WindowManager
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.expandVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import app.g7link.android.R
import app.g7link.android.ble.PcBleLink
import app.g7link.android.core.Core
import app.g7link.android.core.Device
import app.g7link.android.core.PcCaptureState
import app.g7link.android.core.PcClipNotice
import app.g7link.android.core.deckPress
import app.g7link.android.core.pcPower
import app.g7link.android.core.remoteCheck
import app.g7link.android.core.remoteClosed
import app.g7link.android.core.remoteLaser
import app.g7link.android.core.remoteShown
import app.g7link.android.core.setPcAudio
import app.g7link.android.core.wake
import app.g7link.android.ui.capture.recordLabel
import app.g7link.android.ui.capture.screenshotLabel
import app.g7link.android.ui.home.PcSoundRows
import app.g7link.android.ui.theme.G7Header
import app.g7link.android.ui.theme.G7IconKeycap
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Motion
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7Tabs
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.g7Appear
import app.g7link.android.ui.theme.g7Page
import app.g7link.android.ui.theme.g7Swap
import app.g7link.android.ui.theme.g7Tints
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

enum class RemoteMode { Touchpad, AirMouse, Presentation, Screen, Media }

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemoteScreen(
    device: Device,
    core: Core,
    sensitivity: Float,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    haptics: Boolean = true,
    initialMode: RemoteMode = RemoteMode.Touchpad,
) {
    val view = LocalView.current
    val context = LocalContext.current

    // Keep the phone's screen on while controlling the PC, and release any
    // held laser/button when leaving.
    DisposableEffect(view, device.id) {
        val window = (context as? Activity)?.window
        val prevKeepOn = view.keepScreenOn
        view.keepScreenOn = true
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            view.keepScreenOn = prevKeepOn
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            core.remoteLaser(device.id, false)
        }
    }

    var mode by rememberSaveable(initialMode) { mutableStateOf(initialMode) }
    var showKeyboard by rememberSaveable { mutableStateOf(false) }
    // The Screen tab's own keyboard: the same typing input, under its picture.
    var screenKeyboard by rememberSaveable { mutableStateOf(false) }
    var screenFullScreen by rememberSaveable { mutableStateOf(false) }
    var showConnection by rememberSaveable(device.id) { mutableStateOf(false) }

    // While this screen shows, the core measures both paths and the PC keeps a
    // Bluetooth link for it; a little longer once it's in the background.
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, core, device.id) {
        val id = device.id
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> core.remoteShown(id, true)
                Lifecycle.Event.ON_STOP -> core.remoteShown(id, false)
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            core.remoteClosed(id)
        }
    }
    // A quick link while a tab that takes Bluetooth shows; balanced again soon after.
    val urgentLink = wantsUrgentLink(device, mode)
    LifecycleStartEffect(device.id, urgentLink) {
        val id = device.id
        if (urgentLink) PcBleLink.setUrgent(id, true)
        onStopOrDispose { if (urgentLink) PcBleLink.setUrgent(id, false) }
    }

    var access by remember(device.id) { mutableStateOf(Core.RemoteAccess.Allowed) }
    // In landscape the touchpad takes the screen, with its buttons under it.
    var touchpadOnlyChosen by rememberSaveable { mutableStateOf(true) }
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val touchpadOnly = landscape && touchpadOnlyChosen && mode == RemoteMode.Touchpad &&
        device.inputReachable && access == Core.RemoteAccess.Allowed
    val isFullScreen = (mode == RemoteMode.Screen && screenFullScreen) || touchpadOnly

    // A text box got the focus on the PC: the keyboard opens, as it would for one
    // on the phone, and closes again when the PC's focus leaves text, if it
    // opened by itself. One the user opened or closed stays as they left it.
    val pcTyping by remember(core, device.id) {
        core.state.map { device.id in it.pcTextFocus }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = false)
    var keyboardOpenedForPc by rememberSaveable { mutableStateOf(false) }
    var screenKeyboardOpenedForPc by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(pcTyping) {
        if (pcTyping) {
            if (!showKeyboard && mode == RemoteMode.Touchpad && !touchpadOnly) {
                showKeyboard = true
                keyboardOpenedForPc = true
            } else if (!screenKeyboard && mode == RemoteMode.Screen && !screenFullScreen) {
                // Not over a full-screen picture, which it would mostly cover.
                screenKeyboard = true
                screenKeyboardOpenedForPc = true
            }
        } else if (keyboardOpenedForPc || screenKeyboardOpenedForPc) {
            // Focus moving from one box to the next isn't leaving text.
            delay(1_500)
            if (keyboardOpenedForPc) {
                showKeyboard = false
                keyboardOpenedForPc = false
            }
            if (screenKeyboardOpenedForPc) {
                screenKeyboard = false
                screenKeyboardOpenedForPc = false
            }
        }
    }
    // Something copied on the PC after the remote opened can be pasted there from
    // here: a chip for a while, and the Paste key in the accent until it's used.
    val openedAt = rememberSaveable(device.id) { System.currentTimeMillis() }
    var pastedUpTo by rememberSaveable(device.id) { mutableLongStateOf(0L) }
    val pcClip by remember(core, device.id) {
        core.state.map { it.pcClip[device.id] }.distinctUntilChanged()
    }.collectAsStateWithLifecycle(initialValue = null)
    val freshClip = pcClip?.takeIf { it.at > openedAt && it.at > pastedUpTo }
    var pasteChip by remember(device.id) { mutableStateOf<PcClipNotice?>(null) }
    LaunchedEffect(freshClip) {
        pasteChip = freshClip
        if (freshClip != null) {
            delay(PASTE_CHIP_MS)
            pasteChip = null
        }
    }
    val onPasted: () -> Unit = { pcClip?.let { pastedUpTo = it.at } }

    DisposableEffect(view, touchpadOnly) {
        val window = (context as? Activity)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        if (touchpadOnly) {
            bars?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars?.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose {
            if (touchpadOnly) bars?.show(WindowInsetsCompat.Type.systemBars())
        }
    }
    val utteranceJoiner = remember(device.id) { UtteranceJoiner() }

    LaunchedEffect(mode) {
        if (mode != RemoteMode.Screen && screenFullScreen) {
            screenFullScreen = false
        }
        // The Screen tab opens without its keyboard, as it always has.
        if (mode != RemoteMode.Screen && screenKeyboard) {
            screenKeyboard = false
            screenKeyboardOpenedForPc = false
        }
    }

    // Check access on entry and poll while denied so the prompt banner clears
    // as soon as the user clicks Allow on the PC. Only while this shows: back
    // from elsewhere, it's asked again at once.
    LaunchedEffect(device.id, device.inputReachable, lifecycleOwner) {
        if (!device.inputReachable) {
            access = Core.RemoteAccess.Offline
            return@LaunchedEffect
        }
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            access = core.remoteCheck(device.id)
            while (access == Core.RemoteAccess.Denied && device.inputReachable) {
                delay(1_500)
                access = core.remoteCheck(device.id)
            }
        }
    }

    val onStatus: (Core.RemoteAccess) -> Unit = { next -> access = next }
    // Felt only for input that reaches the PC, and only when the user wants it (Settings › Remote).
    val haptic = rememberTrackpadHaptics(live = haptics && device.inputReachable && access == Core.RemoteAccess.Allowed)

    val reducedMotion = LocalReducedMotion.current
    Column(
        modifier = modifier
            .fillMaxSize()
            .then(if (isFullScreen) Modifier else Modifier.systemBarsPadding()),
    ) {
        if (!isFullScreen) {
            // How input reaches the PC; where it can go over Bluetooth, the note opens the choice.
            val note = remoteNote(device, mode)
            G7Header(
                title = device.name,
                onBack = onBack,
                note = remoteNoteText(note, device.link),
                noteColor = if (note is RemoteNote.Path && note.warn) g7Tints().amber else Color.Unspecified,
                onNoteClick = if (opensConnectionSheet(device, mode)) ({ showConnection = true }) else null,
            )
            G7Tabs(
                options = listOf(
                    RemoteMode.Touchpad to stringResource(R.string.remote_mode_touchpad),
                    RemoteMode.AirMouse to stringResource(R.string.remote_mode_air),
                    RemoteMode.Presentation to stringResource(R.string.remote_mode_presentation),
                    RemoteMode.Screen to stringResource(R.string.remote_mode_screen),
                    RemoteMode.Media to stringResource(R.string.remote_mode_media),
                ),
                selected = mode,
                onSelect = { mode = it },
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 10.dp),
            )

            // Status banner when offline, denied, or unsupported
            val banner = when {
                !device.inputReachable || access == Core.RemoteAccess.Offline -> RemoteBanner.Offline
                access == Core.RemoteAccess.Denied -> RemoteBanner.Denied
                access == Core.RemoteAccess.Unsupported -> RemoteBanner.Unsupported
                else -> null
            }
            AnimatedContent(
                targetState = banner,
                transitionSpec = { g7Swap(reducedMotion) },
                modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 10.dp),
                label = "RemoteBanner",
            ) { shown ->
                when (shown) {
                    RemoteBanner.Offline -> OfflineWakeBanner(
                        device = device,
                        onWake = { core.wake(device.id) },
                    )
                    RemoteBanner.Denied -> StatusBanner(
                        title = stringResource(R.string.remote_denied_title, device.name),
                        text = stringResource(R.string.remote_denied_text, device.name),
                    )
                    RemoteBanner.Unsupported -> StatusBanner(
                        title = null,
                        text = stringResource(R.string.remote_unsupported_text, device.name),
                    )
                    null -> Unit
                }
            }
        }

        AnimatedContent(
            targetState = mode,
            transitionSpec = { g7Page(forward = targetState.ordinal >= initialState.ordinal, reducedMotion) },
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .then(if (isFullScreen) Modifier else Modifier.padding(horizontal = 16.dp)),
            label = "RemoteModeTransition",
        ) { currentMode ->
            when (currentMode) {
                RemoteMode.Touchpad -> TouchpadView(
                    pcId = device.id,
                    pcName = device.name,
                    core = core,
                    sensitivity = sensitivity,
                    utteranceJoiner = utteranceJoiner,
                    onStatus = onStatus,
                    canBeTouchpadOnly = landscape,
                    touchpadOnly = touchpadOnly,
                    onTouchpadOnly = { touchpadOnlyChosen = it },
                    showKeyboard = showKeyboard,
                    onShowKeyboard = {
                        showKeyboard = it
                        keyboardOpenedForPc = false
                    },
                    // Typing makes the keyboard the user's: it no longer goes by itself.
                    onTypedHere = { keyboardOpenedForPc = false },
                    pasteChip = pasteChip,
                    pasteReady = freshClip != null,
                    onPasted = onPasted,
                    haptics = haptic,
                    modifier = Modifier.fillMaxSize(),
                )
                RemoteMode.AirMouse -> AirMouseView(
                    pcId = device.id,
                    pcName = device.name,
                    core = core,
                    sensitivity = sensitivity,
                    utteranceJoiner = utteranceJoiner,
                    onStatus = onStatus,
                    haptics = haptic,
                    modifier = Modifier.fillMaxSize(),
                )
                RemoteMode.Presentation -> PresentationView(
                    pcId = device.id,
                    pcName = device.name,
                    core = core,
                    onStatus = onStatus,
                    modifier = Modifier.fillMaxSize(),
                )
                RemoteMode.Screen -> Column(
                    // Above the keyboard while it's open: apps are drawn edge to edge
                    // (Android 15 and later), so it would cover the typing field.
                    modifier = Modifier.fillMaxSize().imePadding(),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    // The Touchpad tab's typing input, its own state for this tab.
                    val screenTyping = rememberTypingInput(device.id, core, screenKeyboard, onStatus)
                    PcMirrorView(
                        pcId = device.id,
                        pcName = device.name,
                        core = core,
                        isFullScreen = screenFullScreen,
                        onFullScreenChange = { screenFullScreen = it },
                        touchpadSensitivity = sensitivity,
                        onStatus = onStatus,
                        showKeyboard = screenKeyboard,
                        onShowKeyboard = {
                            screenKeyboard = it
                            screenKeyboardOpenedForPc = false
                        },
                        keyboard = {
                            TypingInput(
                                state = screenTyping,
                                pcName = device.name,
                                core = core,
                                utteranceJoiner = utteranceJoiner,
                                onStatus = onStatus,
                                pasteReady = freshClip != null,
                                onPasted = onPasted,
                                // Typing makes the keyboard the user's: it no longer goes by itself.
                                onTypedHere = { screenKeyboardOpenedForPc = false },
                                haptics = haptic,
                                // Compact over a full-screen picture, which it shrinks.
                                spacing = if (screenFullScreen) 6.dp else 10.dp,
                            )
                        },
                        onPcClick = screenTyping::caretMoved,
                        haptics = haptic,
                        modifier = Modifier.weight(1f).fillMaxWidth(),
                    )
                    // The touchpad under the screen: watch the PC and move its pointer together.
                    // While typing, the room goes to the screen and the field.
                    // It comes back as the keyboard goes down, and goes at once as it opens.
                    AnimatedVisibility(
                        visible = !screenFullScreen && !WindowInsets.isImeVisible,
                        enter = if (reducedMotion) {
                            EnterTransition.None
                        } else {
                            expandVertically(G7Motion.enter(G7Motion.LARGE_IN)) + g7Appear(G7Motion.LARGE_IN)
                        },
                        exit = ExitTransition.None,
                    ) {
                        TouchpadSurface(
                            pcId = device.id,
                            core = core,
                            sensitivity = sensitivity,
                            onStatus = onStatus,
                            haptics = haptic,
                            modifier = Modifier.fillMaxWidth().height(180.dp),
                        )
                    }
                }
                RemoteMode.Media -> MediaView(device = device, core = core, modifier = Modifier.fillMaxSize())
            }
        }

        if (!isFullScreen) {
            // As the keyboard goes down the keys rise into the room it leaves. They go
            // at once when it opens, as they'd only push the typing field up.
            AnimatedVisibility(
                visible = !WindowInsets.isImeVisible,
                enter = if (reducedMotion) {
                    EnterTransition.None
                } else {
                    expandVertically(G7Motion.enter(G7Motion.LARGE_IN)) + g7Appear(G7Motion.LARGE_IN)
                },
                exit = ExitTransition.None,
            ) {
                RemoteToolbar(
                    device = device,
                    core = core,
                    screen = mode == RemoteMode.Screen,
                    keyboardOn = when (mode) {
                        RemoteMode.Touchpad -> showKeyboard
                        RemoteMode.Screen -> screenKeyboard
                        else -> false
                    },
                    onKeyboard = {
                        if (mode == RemoteMode.Screen) {
                            // The Screen tab types under its own picture.
                            screenKeyboardOpenedForPc = false
                            screenKeyboard = !screenKeyboard
                        } else {
                            keyboardOpenedForPc = false
                            if (mode != RemoteMode.Touchpad) {
                                mode = RemoteMode.Touchpad
                                showKeyboard = true
                            } else {
                                showKeyboard = !showKeyboard
                            }
                        }
                    },
                    onVolume = { mode = RemoteMode.Media },
                    haptics = haptic,
                )
            }
        }
    }

    if (showConnection && device.bleRemote) {
        ConnectionSheet(device = device, core = core, onDismiss = { showConnection = false })
    }
}

/**
 * Under every mode: the keyboard, the PC's sound, play or pause, and Lock and
 * Sleep when the PC takes them: raised keys that tap in the hand, as on every
 * remote tab.
 */
@Composable
private fun RemoteToolbar(
    device: Device,
    core: Core,
    screen: Boolean,
    keyboardOn: Boolean,
    onKeyboard: () -> Unit,
    onVolume: () -> Unit,
    haptics: (TrackpadHaptic) -> Unit,
) {
    val tints = g7Tints()
    val pcMedia = core.pcMedia
    val summaries by pcMedia.summaries.collectAsStateWithLifecycle()
    val summary = summaries[device.id]
    val playing = summary?.playing ?: (device.deckState?.playing == true)
    val scope = rememberCoroutineScope()
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        QuickKey(
            icon = G7Icons.keyboard,
            contentDescription = stringResource(R.string.remote_keyboard),
            onClick = onKeyboard,
            tint = tints.pink,
            selected = keyboardOn,
            enabled = device.inputReachable,
            haptics = haptics,
            modifier = Modifier.weight(1f),
        )
        QuickKey(
            icon = G7Icons.volume,
            contentDescription = stringResource(R.string.pc_audio_volume),
            onClick = onVolume,
            tint = tints.teal,
            enabled = device.online,
            haptics = haptics,
            modifier = Modifier.weight(1f),
        )
        QuickKey(
            icon = if (playing) G7Icons.pause else G7Icons.play,
            contentDescription = stringResource(if (playing) R.string.media_pause else R.string.media_play),
            onClick = {
                if (summary != null) {
                    val action = if (playing) app.g7link.core.MediaAction.PAUSE else app.g7link.core.MediaAction.PLAY
                    pcMedia.pressed(device.id, action)
                } else {
                    scope.launch { core.deckPress(device.id, "media_play_pause") }
                }
            },
            tint = tints.pink,
            enabled = device.online,
            haptics = haptics,
            modifier = Modifier.weight(1f),
        )
        // On the Screen tab: a screenshot, or a recording, of what it shows.
        if (screen && device.has("device.pc_capture")) {
            val captures by core.pcCapture.states.collectAsStateWithLifecycle()
            val capture = captures[device.id] ?: PcCaptureState()
            QuickKey(
                icon = G7Icons.screenshot,
                contentDescription = stringResource(screenshotLabel(capture)),
                onClick = { core.pcCapture.screenshot(device.id) },
                tint = tints.blue,
                enabled = device.online && !capture.shooting,
                haptics = haptics,
                modifier = Modifier.weight(1f),
            )
            QuickKey(
                icon = G7Icons.video,
                contentDescription = recordLabel(capture),
                onClick = { core.pcCapture.toggleRecording(device.id) },
                tint = tints.red,
                enabled = device.online && !capture.recordingBusy,
                selected = capture.recordingSince != null,
                haptics = haptics,
                modifier = Modifier.weight(1f),
            )
        }
        if (device.has("device.pc_actions")) {
            QuickKey(
                icon = G7Icons.lock,
                contentDescription = stringResource(R.string.action_lock_pc),
                onClick = { core.pcPower(device.id, false) },
                tint = tints.teal,
                enabled = device.online,
                haptics = haptics,
                modifier = Modifier.weight(1f),
            )
            QuickKey(
                icon = G7Icons.moon,
                contentDescription = stringResource(R.string.action_sleep_pc),
                onClick = { core.pcPower(device.id, true) },
                tint = tints.red,
                enabled = device.online,
                haptics = haptics,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

/** One of the quick actions: a raised key with a tap in the hand. */
@Composable
private fun QuickKey(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    tint: Color,
    haptics: (TrackpadHaptic) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    selected: Boolean = false,
) {
    G7IconKeycap(
        icon = icon,
        contentDescription = contentDescription,
        onClick = {
            haptics(TrackpadHaptic.Key)
            onClick()
        },
        tint = tint,
        enabled = enabled,
        selected = selected,
        modifier = modifier.height(QUICK_KEY_HEIGHT),
    )
}

/** The quick-action keys under every remote tab. */
private val QUICK_KEY_HEIGHT = 56.dp

/** The PC's sound: what plays, with its controls, the volume and where it plays. */
@Composable
private fun MediaView(device: Device, core: Core, modifier: Modifier = Modifier) {
    val deckState = device.deckState
    Column(modifier = modifier.verticalScroll(rememberScrollState())) {
        if (deckState != null && device.online) {
            PcSoundRows(
                pcId = device.id,
                pcName = device.name,
                deckState = deckState,
                onSetPcAudio = { volume, muted -> core.setPcAudio(device.id, volume, muted) },
            )
        } else {
            G7Row(
                label = stringResource(R.string.remote_media_nothing),
                icon = G7Icons.music,
                tint = g7Tints().muted,
            )
        }
    }
}

/** The screen density (xxhdpi) the touchpad speeds and scroll steps were tuned at. */
