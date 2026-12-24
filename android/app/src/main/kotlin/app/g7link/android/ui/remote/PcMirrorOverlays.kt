// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import android.view.Surface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.ui.theme.g7Appear
import app.g7link.android.ui.theme.g7Disappear

/** How a PC's screen stream stands, apart from its pictures. */
internal enum class MirrorStatus {
    /** Asked for, or showing: the picture tells which. */
    Connecting,

    /** The PC doesn't share its screen with this phone (its toggle). */
    Off,

    /** The PC can't capture its screen. */
    CantCapture,

    /** The PC isn't reached; it starts again once it is. */
    Reconnecting,

    /** The PC ended the stream. */
    Stopped,

    /** Play on phone: the player's window is gone. */
    WindowLost,
}

/** The developer stats line's figures (L6). */
internal data class StatsLine(
    val width: Int,
    val height: Int,
    val codec: String,
    val hardware: Boolean,
    val fps: Int,
    val megabits: Float,
    val latencyMs: Long?,
)

/** What the player on the PC plays, for Play on phone's starting state (C10). */
@Composable
internal fun watchTitle(core: Core, pcId: String, watch: String?): String? {
    if (watch == null) return null
    val players by core.pcMedia.everyPlayer.collectAsStateWithLifecycle()
    return players.firstOrNull { it.pc == pcId && it.playerId == watch }?.title?.takeIf { it.isNotBlank() }
}

/**
 * What the picture area says when there's no live picture (§3.3): connecting
 * (C1, C10), sharing off (C3), can't capture (C8), reconnecting and then can't
 * reach (C5), stopped (C7) and the player's window lost (C11).
 */
@Composable
internal fun MirrorStateOverlay(
    status: MirrorStatus,
    live: Boolean,
    shownOnce: Boolean,
    unreachable: Boolean,
    pcName: String,
    watching: Boolean,
    watchTitle: String?,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shown = when (status) {
        MirrorStatus.Connecting -> !live
        else -> true
    }
    androidx.compose.animation.AnimatedVisibility(
        visible = shown,
        enter = g7Appear(),
        exit = g7Disappear(),
        modifier = modifier,
    ) {
        // The last picture stays, dimmed, while the PC is away or has stopped; anything
        // else is said on black.
        val dim = when (status) {
            MirrorStatus.Reconnecting -> if (shownOnce) 0.4f else 1f
            MirrorStatus.Stopped -> if (shownOnce) 0.6f else 1f
            else -> 1f
        }
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = dim))
                // Touches on a state don't reach the PC.
                .pointerInput(Unit) { detectTapGestures { } },
            contentAlignment = Alignment.Center,
        ) {
            when (status) {
                MirrorStatus.Connecting -> if (watching) {
                    StateMessage(
                        title = stringResource(R.string.pc_mirror_watch_starting),
                        body = watchTitle,
                        spinner = true,
                        action = stringResource(R.string.action_cancel),
                        onAction = onClose,
                    )
                } else {
                    StateMessage(title = stringResource(R.string.pc_mirror_connecting, pcName), spinner = true)
                }
                MirrorStatus.Off -> StateMessage(
                    title = stringResource(R.string.pc_mirror_off_title, pcName),
                    body = stringResource(R.string.pc_mirror_off_text, pcName),
                )
                MirrorStatus.CantCapture -> StateMessage(
                    title = stringResource(R.string.pc_mirror_cant_capture_title, pcName),
                    body = stringResource(R.string.pc_mirror_cant_capture_text, pcName),
                )
                MirrorStatus.WindowLost -> StateMessage(
                    title = stringResource(R.string.pc_mirror_window_lost_title),
                    body = stringResource(R.string.pc_mirror_window_lost_text, pcName),
                    action = stringResource(R.string.watch_close),
                    onAction = onClose,
                )
                MirrorStatus.Stopped -> StateMessage(
                    title = stringResource(R.string.pc_mirror_stopped, pcName),
                    action = stringResource(R.string.pc_mirror_start_again),
                    accent = true,
                    onAction = onRetry,
                )
                MirrorStatus.Reconnecting -> if (unreachable) {
                    Surface(shape = RoundedCornerShape(14.dp), color = Color(0xFF222226), contentColor = Color(0xFFF2F2F3)) {
                        Column(
                            modifier = Modifier
                                .widthIn(min = 220.dp)
                                .padding(horizontal = 20.dp, vertical = 18.dp)
                                .semantics { liveRegion = LiveRegionMode.Polite },
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Text(
                                stringResource(R.string.pc_mirror_unreachable, pcName),
                                style = MaterialTheme.typography.titleMedium,
                                textAlign = TextAlign.Center,
                            )
                            StateButton(stringResource(R.string.action_try_again), accent = true, onClick = onRetry)
                        }
                    }
                } else {
                    Row(
                        modifier = Modifier
                            .heightIn(min = 34.dp)
                            .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(17.dp))
                            .padding(horizontal = 14.dp)
                            .semantics { liveRegion = LiveRegionMode.Polite },
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp, color = Color.White)
                        Text(
                            stringResource(R.string.pc_mirror_reconnecting),
                            style = MaterialTheme.typography.labelLarge,
                            color = Color.White,
                        )
                    }
                }
            }
        }
    }
}

/** A state's message: a title, a line under it and one button, on the picture's black. */
@Composable
private fun StateMessage(
    title: String,
    body: String? = null,
    spinner: Boolean = false,
    action: String? = null,
    accent: Boolean = false,
    onAction: () -> Unit = {},
) {
    Column(
        modifier = Modifier
            .widthIn(max = 290.dp)
            .padding(16.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (spinner) {
            CircularProgressIndicator(
                modifier = Modifier.padding(bottom = 4.dp).size(28.dp),
                strokeWidth = 2.5.dp,
                color = Color.White,
            )
        }
        Text(title, style = MaterialTheme.typography.titleMedium, color = Color.White, textAlign = TextAlign.Center)
        if (body != null) {
            Text(body, style = MaterialTheme.typography.bodyMedium, color = Color(0xFFC4C4CB), textAlign = TextAlign.Center)
        }
        if (action != null) {
            StateButton(action, accent = accent, onClick = onAction, modifier = Modifier.padding(top = 8.dp))
        }
    }
}

@Composable
private fun StateButton(label: String, accent: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    Button(
        onClick = onClick,
        shape = RoundedCornerShape(10.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = if (accent) scheme.primary else Color(0xFF2B2B30),
            contentColor = if (accent) scheme.onPrimary else Color(0xFFF2F2F3),
        ),
        modifier = modifier.heightIn(min = 44.dp).widthIn(min = 96.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge)
    }
}

/** A chip over the top of the picture: dragging, a waiting right-click, the hint. */
@Composable
internal fun Chip(text: String) {
    Box(
        modifier = Modifier
            .padding(horizontal = 16.dp)
            .widthIn(max = 320.dp)
            .heightIn(min = 34.dp)
            .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(17.dp))
            .padding(horizontal = 14.dp, vertical = 7.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
        contentAlignment = Alignment.Center,
    ) {
        Text(text, style = MaterialTheme.typography.labelLarge, color = Color.White, textAlign = TextAlign.Center)
    }
}

/** The developer's stats line (L6): size, codec, decoder, frame rate, data rate and latency. */
@Composable
internal fun StatsText(line: StatsLine, modifier: Modifier = Modifier) {
    val codec = when (line.codec) {
        "h265" -> "HEVC"
        "av1" -> "AV1"
        else -> "H.264"
    }
    val decoder = stringResource(if (line.hardware) R.string.pc_mirror_stats_hardware else R.string.pc_mirror_stats_software)
    val text = stringResource(
        R.string.pc_mirror_stats_line,
        line.width,
        line.height,
        codec,
        decoder,
        line.fps,
        "%.1f".format(line.megabits),
        line.latencyMs?.toString() ?: "–",
    )
    Text(
        text,
        style = MaterialTheme.typography.labelSmall.copy(fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace, fontSize = 11.sp),
        color = Color.White,
        maxLines = 1,
        modifier = modifier
            .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(6.dp))
            .padding(horizontal = 8.dp, vertical = 6.dp),
    )
}

/** The whole PC screen in outline, the part in sight filled (P3, L5). */
@Composable
internal fun MiniMap(zoom: PcMirrorZoom, aspect: Float) {
    val description = stringResource(R.string.pc_mirror_minimap_desc)
    val visible = zoom.visible
    Canvas(
        modifier = Modifier
            .width(MINIMAP_WIDTH)
            .height(MINIMAP_WIDTH / aspect.coerceIn(0.5f, 4f))
            .semantics { contentDescription = description },
    ) {
        val stroke = 1.dp.toPx()
        drawRoundRect(color = Color.Black.copy(alpha = 0.66f), cornerRadius = CornerRadius(3.dp.toPx()))
        drawRoundRect(
            color = Color.White.copy(alpha = 0.85f),
            cornerRadius = CornerRadius(3.dp.toPx()),
            style = Stroke(width = stroke),
        )
        drawRect(
            color = Color.White.copy(alpha = 0.85f),
            topLeft = androidx.compose.ui.geometry.Offset(visible.left * size.width, visible.top * size.height),
            size = Size(visible.width * size.width, visible.height * size.height),
        )
    }
}

private val MINIMAP_WIDTH = 64.dp

@Composable
internal fun ExpandCollapseIcon(
    isFullScreen: Boolean,
    modifier: Modifier = Modifier,
) {
    val path = remember { Path() }
    Canvas(modifier = modifier.size(18.dp)) {
        val w = size.width
        val h = size.height
        val stroke = Stroke(
            width = 1.9.dp.toPx(),
            cap = StrokeCap.Round,
            join = StrokeJoin.Round,
        )
        fun sx(v: Float) = (v / 24f) * w
        fun sy(v: Float) = (v / 24f) * h

        path.rewind()
        if (!isFullScreen) {
            // Four outward corner brackets (expand to full screen)
            path.moveTo(sx(4f), sy(9f))
            path.lineTo(sx(4f), sy(4f))
            path.lineTo(sx(9f), sy(4f))

            path.moveTo(sx(15f), sy(4f))
            path.lineTo(sx(20f), sy(4f))
            path.lineTo(sx(20f), sy(9f))

            path.moveTo(sx(20f), sy(15f))
            path.lineTo(sx(20f), sy(20f))
            path.lineTo(sx(15f), sy(20f))

            path.moveTo(sx(9f), sy(20f))
            path.lineTo(sx(4f), sy(20f))
            path.lineTo(sx(4f), sy(15f))
        } else {
            // Four inward corner brackets (collapse full screen)
            path.moveTo(sx(4f), sy(9f))
            path.lineTo(sx(9f), sy(9f))
            path.lineTo(sx(9f), sy(4f))

            path.moveTo(sx(15f), sy(4f))
            path.lineTo(sx(15f), sy(9f))
            path.lineTo(sx(20f), sy(9f))

            path.moveTo(sx(20f), sy(15f))
            path.lineTo(sx(15f), sy(15f))
            path.lineTo(sx(15f), sy(20f))

            path.moveTo(sx(9f), sy(20f))
            path.lineTo(sx(9f), sy(15f))
            path.lineTo(sx(4f), sy(15f))
        }
        drawPath(path = path, color = Color.White, style = stroke)
    }
}
