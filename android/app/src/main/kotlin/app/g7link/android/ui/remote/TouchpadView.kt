// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.PcClipNotice
import app.g7link.android.core.remoteKey
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Keycap
import app.g7link.android.ui.theme.G7Motion
import app.g7link.android.ui.theme.G7Well
import app.g7link.android.ui.theme.LocalReducedMotion
import app.g7link.android.ui.theme.g7Appear
import app.g7link.android.ui.theme.g7Disappear
import kotlin.math.hypot
import kotlinx.coroutines.delay

/**
 * The touchpad surface: moves, clicks, drags and scrolls the PC pointer. On
 * every tab that has one it's a sunken well with a faint dot grid and a tick in
 * the hand for each input; it stays empty, and a help button in its corner
 * shows what the gestures are for a while.
 */
@Composable
internal fun TouchpadSurface(
    pcId: String,
    core: Core,
    sensitivity: Float,
    onStatus: (Core.RemoteAccess) -> Unit,
    modifier: Modifier = Modifier,
    scrollLocked: Boolean = false,
    haptics: (TrackpadHaptic) -> Unit = {},
) {
    var dragging by remember { mutableStateOf(false) }
    var touchPoint by remember { mutableStateOf<Offset?>(null) }
    // Each tap on help shows the legend again; it goes by itself, or at a touch.
    var legendShows by remember { mutableIntStateOf(0) }
    var legendVisible by remember { mutableStateOf(false) }
    LaunchedEffect(legendShows) {
        if (legendShows == 0) return@LaunchedEffect
        legendVisible = true
        delay(GESTURE_LEGEND_MS)
        legendVisible = false
    }
    val flingScope = rememberCoroutineScope()
    val currentScrollLocked by rememberUpdatedState(scrollLocked)
    val currentHaptics by rememberUpdatedState(haptics)
    val scheme = MaterialTheme.colorScheme
    val primaryColor = scheme.primary
    val reducedMotion = LocalReducedMotion.current
    val touchpadDesc = stringResource(R.string.remote_mode_touchpad)
    val gesturesDesc = stringResource(R.string.remote_gestures)
    val padInput = Modifier
        .semantics { contentDescription = touchpadDesc }
        .pointerInput(pcId, sensitivity) {
            touchpadGestures(
                pcId = pcId,
                core = core,
                sensitivity = sensitivity,
                flingScope = flingScope,
                onStatus = onStatus,
                onTouch = {
                    touchPoint = it
                    if (it != null) legendVisible = false
                },
                onDragging = { dragging = it },
                scrollLocked = { currentScrollLocked },
                onHaptic = { currentHaptics(it) },
            )
        }
    BoxWithConstraints(modifier = modifier) {
        // The strip left while typing has no room to explain itself.
        val roomForLegend = maxHeight >= ROOM_FOR_GESTURE_LEGEND
        val compactLegend = maxHeight < ROOM_FOR_ROOMY_LEGEND
        G7Well(
            dots = true,
            outline = if (dragging || scrollLocked) primaryColor else null,
            modifier = Modifier.fillMaxSize().then(padInput),
        ) {
            TouchMark(point = { touchPoint }, color = primaryColor)
            // The pill and the lit Scroll key say it; no sentence across the pad.
            if (scrollLocked) {
                ScrollLockPill(Modifier.align(Alignment.TopStart).padding(10.dp))
            }
            AnimatedVisibility(
                visible = legendVisible && roomForLegend,
                enter = if (reducedMotion) EnterTransition.None else fadeIn(G7Motion.enter(G7Motion.SMALL_IN)),
                exit = g7Disappear(),
                modifier = Modifier.align(Alignment.Center).padding(8.dp),
            ) {
                GestureLegend(compact = compactLegend)
            }
        }
        // A sibling over the well, not inside it: its touches never reach the pad.
        if (roomForLegend) {
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(12.dp)
                    .size(44.dp)
                    .clip(CircleShape)
                    .clickable(role = Role.Button) { legendShows++ }
                    .semantics { contentDescription = gesturesDesc },
            ) {
                Icon(G7Icons.help, contentDescription = null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(20.dp))
            }
        }
    }
}

/** Where the finger is on the touchpad, read as it draws. */
@Composable
private fun TouchMark(point: () -> Offset?, color: Color) {
    Canvas(Modifier.fillMaxSize()) {
        point()?.let { pt ->
            drawCircle(
                color = color.copy(alpha = 0.22f),
                radius = 28.dp.toPx(),
                center = pt,
            )
            drawCircle(
                color = color.copy(alpha = 0.65f),
                radius = 6.dp.toPx(),
                center = pt,
            )
        }
    }
}

/** On the touchpad while Middle has it scrolling. Read aloud, it says how scroll mode works. */
@Composable
private fun ScrollLockPill(modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val howItWorks = stringResource(R.string.remote_scroll_mode_hint)
    Row(
        modifier = modifier
            .semantics(mergeDescendants = true) { contentDescription = howItWorks }
            .clip(CircleShape)
            .background(scheme.primary.copy(alpha = 0.16f))
            .border(1.dp, scheme.primary.copy(alpha = 0.5f), CircleShape)
            .padding(start = 8.dp, end = 10.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(G7Icons.scroll, contentDescription = null, tint = scheme.primary, modifier = Modifier.size(14.dp))
        Text(
            stringResource(R.string.remote_scroll_lock),
            style = MaterialTheme.typography.labelMedium,
            color = scheme.primary,
            maxLines = 1,
        )
    }
}

/** What the touchpad's gestures do, each beside a drawing of the fingers. */
private enum class PadGesture(@param:StringRes val label: Int) {
    Move(R.string.remote_gesture_move),
    Tap(R.string.remote_gesture_tap),
    Scroll(R.string.remote_gesture_scroll),
    RightClick(R.string.remote_gesture_right_click),
    Drag(R.string.remote_gesture_drag),
}

/** The touchpad's gestures, shown over it from the help button. */
@Composable
private fun GestureLegend(compact: Boolean, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(18.dp))
            .background(scheme.surfaceContainerHigh.copy(alpha = 0.92f))
            .padding(if (compact) 12.dp else 20.dp),
        verticalArrangement = Arrangement.spacedBy(if (compact) 6.dp else 16.dp),
    ) {
        for (gesture in PadGesture.entries) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                GestureGlyph(gesture, scheme.onSurfaceVariant, Modifier.size(if (compact) 22.dp else 28.dp))
                Text(
                    stringResource(gesture.label),
                    style = MaterialTheme.typography.bodyMedium,
                    color = scheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** A gesture drawn on a 28-unit square: dots are fingers, rings are taps, arrows are movement. */
@Composable
private fun GestureGlyph(gesture: PadGesture, tint: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val u = size.minDimension / 28f
        val stroke = 1.6f * u
        fun at(x: Float, y: Float) = Offset(x * u, y * u)
        fun dot(x: Float, y: Float) = drawCircle(tint, radius = 3.2f * u, center = at(x, y))
        fun ring(x: Float, y: Float, r: Float) =
            drawCircle(tint, radius = r * u, center = at(x, y), style = Stroke(width = stroke))
        fun arrow(x0: Float, y0: Float, x1: Float, y1: Float) {
            val length = hypot(x1 - x0, y1 - y0)
            if (length <= 0f) return
            val dx = (x1 - x0) / length
            val dy = (y1 - y0) / length
            val head = 3.5f
            drawLine(tint, at(x0, y0), at(x1, y1), strokeWidth = stroke, cap = StrokeCap.Round)
            drawLine(tint, at(x1, y1), at(x1 - head * (dx + dy), y1 - head * (dy - dx)), strokeWidth = stroke, cap = StrokeCap.Round)
            drawLine(tint, at(x1, y1), at(x1 - head * (dx - dy), y1 - head * (dy + dx)), strokeWidth = stroke, cap = StrokeCap.Round)
        }
        when (gesture) {
            PadGesture.Move -> {
                dot(7f, 14f)
                arrow(13f, 14f, 25f, 14f)
            }
            PadGesture.Tap -> {
                ring(14f, 14f, 8.5f)
                dot(14f, 14f)
            }
            PadGesture.Scroll -> {
                dot(6f, 14f)
                dot(14f, 14f)
                arrow(23f, 14f, 23f, 4f)
                arrow(23f, 14f, 23f, 24f)
            }
            PadGesture.RightClick -> {
                ring(8f, 14f, 5.5f)
                dot(8f, 14f)
                ring(20f, 14f, 5.5f)
                dot(20f, 14f)
            }
            PadGesture.Drag -> {
                ring(7f, 14f, 5.5f)
                dot(7f, 14f)
                arrow(15f, 14f, 26f, 14f)
            }
        }
    }
}

/** How long the gesture legend stays, and how long it takes to fade. */
private const val GESTURE_LEGEND_MS = 4_000L

/** Pad heights that fit the gesture legend at all, and with room to spare. */
private val ROOM_FOR_GESTURE_LEGEND = 160.dp
private val ROOM_FOR_ROOMY_LEGEND = 280.dp

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TouchpadView(
    pcId: String,
    pcName: String,
    core: Core,
    sensitivity: Float,
    utteranceJoiner: UtteranceJoiner,
    onStatus: (Core.RemoteAccess) -> Unit,
    canBeTouchpadOnly: Boolean,
    touchpadOnly: Boolean,
    onTouchpadOnly: (Boolean) -> Unit,
    showKeyboard: Boolean,
    onShowKeyboard: (Boolean) -> Unit,
    onTypedHere: () -> Unit,
    pasteChip: PcClipNotice?,
    pasteReady: Boolean,
    onPasted: () -> Unit,
    haptics: (TrackpadHaptic) -> Unit,
    modifier: Modifier = Modifier,
) {
    // The typing box, the keys over it and what it knows of the PC's field (TypingInput.kt).
    val typingInput = rememberTypingInput(pcId, core, showKeyboard, onStatus)
    // Middle locks the touchpad to scrolling, as a middle click starts autoscroll.
    var scrollLocked by rememberSaveable(pcId) { mutableStateOf(false) }

    val imeVisible = WindowInsets.isImeVisible
    val reducedMotion = LocalReducedMotion.current

    // Above the keyboard while it's open: apps are drawn edge to edge
    // (Android 15 and later), so the keyboard would cover the typing field.
    BoxWithConstraints(modifier = modifier.fillMaxWidth().imePadding()) {
        // While typing, a strip of touchpad stays when there's room for it and the
        // field, so the pointer can move without closing the keyboard (#52).
        val padWhileTyping = maxHeight >= ROOM_FOR_PAD_WHILE_TYPING
        // Tall keys under the pad when there's room; the usual height while typing or tight.
        // Read where the keys are measured, so its frames relayout the row and recompose nothing.
        val mouseKeyHeight = animateDpAsState(
            targetValue = if (!imeVisible && !touchpadOnly && maxHeight >= ROOM_FOR_TALL_MOUSE_KEYS) {
                TALL_MOUSE_KEY_HEIGHT
            } else {
                MOUSE_KEY_HEIGHT
            },
            animationSpec = if (reducedMotion) snap() else G7Motion.enter(G7Motion.LARGE_IN),
            label = "MouseKeyHeight",
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .then(if (touchpadOnly) Modifier.padding(8.dp) else Modifier)
                // A gap between the typing field and the keyboard, so they don't touch.
                .then(if (imeVisible) Modifier.padding(bottom = 10.dp) else Modifier),
            verticalArrangement = Arrangement.spacedBy(if (touchpadOnly) 6.dp else 10.dp),
        ) {
            // The touchpad takes whatever room the keys and the keyboard leave. Where
            // it gives way to typing, it fades back in as the keyboard goes down.
            AnimatedVisibility(
                visible = !imeVisible || padWhileTyping,
                enter = if (reducedMotion) EnterTransition.None else fadeIn(G7Motion.enter(G7Motion.LARGE_IN)),
                exit = ExitTransition.None,
                modifier = Modifier.weight(1f).heightIn(min = PAD_WHILE_TYPING).fillMaxWidth(),
            ) {
                TouchpadSurface(
                    pcId = pcId,
                    core = core,
                    sensitivity = sensitivity,
                    onStatus = onStatus,
                    modifier = Modifier.fillMaxSize(),
                    scrollLocked = scrollLocked,
                    haptics = haptics,
                )
            }

            // The last clip offered, so the line can fade out with its words still on it.
            val lastClip = remember { arrayOfNulls<PcClipNotice>(1) }
            if (pasteChip != null) lastClip[0] = pasteChip
            // The mouse buttons, with the Paste line above them in their own column: the
            // line brings its gap in and out with it.
            Column {
                AnimatedVisibility(
                    visible = pasteChip != null,
                    enter = if (reducedMotion) {
                        EnterTransition.None
                    } else {
                        expandVertically(G7Motion.enter(G7Motion.SMALL_IN)) + g7Appear()
                    },
                    exit = if (reducedMotion) {
                        ExitTransition.None
                    } else {
                        shrinkVertically(G7Motion.exit(G7Motion.SMALL_OUT)) + g7Disappear()
                    },
                ) {
                    lastClip[0]?.let { clip ->
                        Box(Modifier.padding(bottom = if (touchpadOnly) 6.dp else 10.dp)) {
                            PasteChip(
                                clip = clip,
                                onPaste = {
                                    core.remoteKey(pcId, "paste", emptyList(), onStatus)
                                    onPasted()
                                },
                            )
                        }
                    }
                }
                // The mouse buttons, and in landscape the switch to the touchpad alone
                MouseButtons(
                    pcId = pcId,
                    core = core,
                    onStatus = onStatus,
                    haptics = haptics,
                    scrollLock = ScrollLock(scrollLocked) { scrollLocked = it },
                    keyModifier = Modifier.animatedHeight(mouseKeyHeight),
                ) {
                    if (canBeTouchpadOnly) {
                        G7Keycap(
                            label = stringResource(if (touchpadOnly) R.string.remote_more_controls else R.string.remote_touchpad_only),
                            onClick = {
                                haptics(TrackpadHaptic.Key)
                                if (!touchpadOnly) onShowKeyboard(false)
                                onTouchpadOnly(!touchpadOnly)
                            },
                            modifier = Modifier.weight(1.2f).animatedHeight(mouseKeyHeight),
                        )
                    }
                }
            }

            if (touchpadOnly) return@Column

            if (!showKeyboard) return@Column

            TypingInput(
                state = typingInput,
                pcName = pcName,
                core = core,
                utteranceJoiner = utteranceJoiner,
                onStatus = onStatus,
                pasteReady = pasteReady,
                onPasted = onPasted,
                onTypedHere = onTypedHere,
                haptics = haptics,
            )
        }
    }
}

/** The touchpad strip while the keyboard is open. */
private val PAD_WHILE_TYPING = 96.dp

/** [height] as an exact height, read while measuring rather than composing. */
private fun Modifier.animatedHeight(height: State<Dp>): Modifier = layout { measurable, constraints ->
    val px = height.value.roundToPx().coerceIn(constraints.minHeight, constraints.maxHeight)
    val placeable = measurable.measure(constraints.copy(minHeight = px, maxHeight = px))
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}

/** The Middle key's scroll lock: whether the pad scrolls, and the switch. */
internal class ScrollLock(val locked: Boolean, val onChange: (Boolean) -> Unit)

/**
 * Height above the keyboard that fits the strip, the buttons, the field and a row
 * of the keys below them, which scroll to make room.
 */
private val ROOM_FOR_PAD_WHILE_TYPING = 308.dp
