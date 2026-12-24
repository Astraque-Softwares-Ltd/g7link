// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.remoteButton
import app.g7link.android.core.remoteMove
import app.g7link.android.core.remoteScroll
import kotlin.math.abs
import kotlin.math.hypot
import kotlinx.coroutines.Job

@Composable
internal fun AirMouseView(
    pcId: String,
    pcName: String,
    core: Core,
    sensitivity: Float,
    utteranceJoiner: UtteranceJoiner,
    onStatus: (Core.RemoteAccess) -> Unit,
    haptics: (TrackpadHaptic) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val sensorManager = remember(context) {
        context.getSystemService(Context.SENSOR_SERVICE) as? SensorManager
    }
    val gyroSensor = remember(sensorManager) {
        sensorManager?.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
    }
    val hasGyro = gyroSensor != null

    var padHeld by remember { mutableStateOf(false) }
    // While two fingers scroll, the phone's tilt leaves the pointer where the scroll is.
    var twoFingerScrolling by remember { mutableStateOf(false) }
    var aimOffset by remember { mutableStateOf(Offset.Zero) }
    val filter = remember { AirMouseFilter() }
    val flingScope = rememberCoroutineScope()
    val currentSensitivity by rememberUpdatedState(sensitivity)

    DisposableEffect(padHeld, pcId, hasGyro) {
        if (!padHeld || gyroSensor == null || sensorManager == null) {
            filter.reset()
            aimOffset = Offset.Zero
            return@DisposableEffect onDispose {}
        }

        filter.reset()
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                if (!padHeld || event.sensor.type != Sensor.TYPE_GYROSCOPE || event.values.size < 3) return
                val (dx, dy) = filter.onSample(
                    wx = event.values[0],
                    wy = event.values[1],
                    wz = event.values[2],
                    timestampNs = event.timestamp,
                    sensitivity = currentSensitivity,
                )
                if (twoFingerScrolling) return
                if (abs(dx) >= 0.05f || abs(dy) >= 0.05f) {
                    core.remoteMove(pcId, dx, dy)
                    val nextX = (aimOffset.x + dx * 0.35f).coerceIn(-120f, 120f)
                    val nextY = (aimOffset.y + dy * 0.35f).coerceIn(-120f, 120f)
                    aimOffset = Offset(nextX, nextY)
                }
            }

            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
        }

        sensorManager.registerListener(listener, gyroSensor, SensorManager.SENSOR_DELAY_GAME)
        onDispose {
            sensorManager.unregisterListener(listener)
            filter.reset()
            aimOffset = Offset.Zero
        }
    }

    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (!hasGyro) {
            StatusBanner(
                title = stringResource(R.string.remote_air_no_gyro_title),
                text = stringResource(R.string.remote_air_no_gyro_text),
            )
        }

        val primaryColor = MaterialTheme.colorScheme.primary
        val outlineColor = MaterialTheme.colorScheme.outlineVariant
        val airDesc = stringResource(R.string.remote_mode_air)
        Surface(
            shape = MaterialTheme.shapes.extraLarge,
            color = if (padHeld) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer,
            contentColor = if (padHeld) MaterialTheme.colorScheme.onPrimaryContainer else MaterialTheme.colorScheme.onSurface,
            border = BorderStroke(
                width = if (padHeld) 2.dp else 1.dp,
                color = if (padHeld) primaryColor else outlineColor,
            ),
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .semantics { contentDescription = airDesc }
                .pointerInput(pcId, hasGyro) {
                    val tapSlop = viewConfiguration.touchSlop
                    val toReference = TOUCHPAD_REFERENCE_DENSITY / density
                    val tapTimeoutMs = 240L
                    var fling: Job? = null

                    awaitEachGesture {
                        val firstDown = awaitFirstDown(requireUnconsumed = false)
                        fling?.cancel()
                        fling = null
                        val downTime = System.currentTimeMillis()
                        var lastEventTime = firstDown.uptimeMillis
                        var maxPointers = 1
                        var totalMoved = 0f
                        val twoFinger = TwoFingerGesture(tapSlop * toReference)

                        filter.reset()
                        aimOffset = Offset.Zero
                        padHeld = hasGyro

                        while (true) {
                            val event = awaitPointerEvent()
                            val changes = event.changes
                            var pressedCount = 0
                            var avgDx = 0f
                            var avgDy = 0f
                            for (i in 0 until changes.size) {
                                val c = changes[i]
                                if (c.pressed) {
                                    pressedCount++
                                    val d = c.positionChange()
                                    totalMoved += hypot(d.x, d.y)
                                    avgDx += d.x
                                    avgDy += d.y
                                }
                            }
                            if (changes.isNotEmpty()) lastEventTime = changes[0].uptimeMillis
                            if (pressedCount == 0) break
                            if (pressedCount > maxPointers) maxPointers = pressedCount
                            if (pressedCount >= 2) {
                                val clicks = twoFinger.onMove(
                                    avgDx / pressedCount * toReference,
                                    avgDy / pressedCount * toReference,
                                    lastEventTime,
                                )
                                twoFingerScrolling = twoFinger.isScroll
                                if (!clicks.isZero) core.remoteScroll(pcId, clicks.x, clicks.y, fast = true)
                                for (i in 0 until changes.size) changes[i].consume()
                            }
                        }

                        padHeld = false
                        twoFingerScrolling = false
                        filter.reset()
                        aimOffset = Offset.Zero

                        val elapsed = System.currentTimeMillis() - downTime
                        if (maxPointers >= 2 && twoFinger.isScroll) {
                            fling = ScrollFling.start(twoFinger.velocity(lastEventTime))
                                ?.let { flingScope.launchScrollFling(core, pcId, it) }
                        } else if (elapsed <= tapTimeoutMs && totalMoved <= tapSlop * 1.5f) {
                            if (maxPointers == 1) {
                                core.remoteButton(pcId, "left", "click", onStatus)
                            } else if (maxPointers == 2 &&
                                twoFinger.onUp(elapsed, tapTimeoutMs) == TwoFingerRelease.RightClick
                            ) {
                                core.remoteButton(pcId, "right", "click", onStatus)
                            }
                        }
                    }
                },
        ) {
            Box(Modifier.fillMaxSize()) {
                Canvas(Modifier.fillMaxSize()) {
                    val center = Offset(size.width / 2f, size.height / 2f)
                    val ringColor = if (padHeld) primaryColor.copy(alpha = 0.35f) else outlineColor.copy(alpha = 0.5f)
                    drawCircle(
                        color = ringColor,
                        radius = 44.dp.toPx(),
                        center = center,
                    )
                    val dotCenter = Offset(
                        x = (center.x + aimOffset.x.dp.toPx() * 0.4f).coerceIn(24.dp.toPx(), size.width - 24.dp.toPx()),
                        y = (center.y + aimOffset.y.dp.toPx() * 0.4f).coerceIn(24.dp.toPx(), size.height - 24.dp.toPx()),
                    )
                    drawCircle(
                        color = if (padHeld) primaryColor else primaryColor.copy(alpha = 0.45f),
                        radius = if (padHeld) 10.dp.toPx() else 6.dp.toPx(),
                        center = dotCenter,
                    )
                }

                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(horizontal = 20.dp, vertical = 18.dp),
                ) {
                    Text(
                        text = if (!hasGyro) {
                            stringResource(R.string.remote_air_no_gyro_title)
                        } else if (padHeld) {
                            stringResource(R.string.remote_air_active, pcName)
                        } else {
                            stringResource(R.string.remote_air_hold, pcName)
                        },
                        style = MaterialTheme.typography.titleMedium,
                        textAlign = TextAlign.Center,
                    )
                }

                Text(
                    stringResource(R.string.remote_air_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (padHeld) {
                        MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f)
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                    textAlign = TextAlign.Center,
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .padding(horizontal = 20.dp, vertical = 14.dp),
                )
            }
        }

        // Left / Right click under the air mouse pad: the remote's mouse buttons. No
        // Middle: its tap locks a touchpad to scrolling, which the air mouse doesn't do.
        MouseButtons(pcId = pcId, core = core, onStatus = onStatus, haptics = haptics)

        // Voice typing bar (Dictate button: hold to talk, or tap to start/stop)
        VoiceTypingBar(
            pcId = pcId,
            pcName = pcName,
            core = core,
            utteranceJoiner = utteranceJoiner,
            onStatus = onStatus,
        )
    }
}
