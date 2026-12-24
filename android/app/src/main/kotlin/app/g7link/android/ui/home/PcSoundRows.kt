// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import app.g7link.android.ui.theme.G7Slider
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.G7LinkApplication
import app.g7link.android.R
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import app.g7link.core.AudioOutputDevice
import app.g7link.core.DeckState
import kotlin.math.roundToInt
import app.g7link.android.core.PHONE_SPEAKER_OUTPUT
import app.g7link.android.core.setPcAudioOutput
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7SwitchRow
import app.g7link.android.ui.theme.g7Tints

/**
 * The PC's sound as rows, on the remote's Media tab: the volume, where it plays,
 * and whether it plays on this phone instead. Home shows the same as one card
 * ([HomeSoundCard]). What plays is the mini player's (ui/player).
 */
@Composable
internal fun PcSoundRows(
    pcId: String,
    pcName: String,
    deckState: DeckState,
    onSetPcAudio: (volume: Int?, muted: Boolean?) -> Unit,
    highlighted: Boolean = false,
    btMedia: Boolean? = null,
    onSetBtMedia: (on: Boolean) -> Unit = {},
) {
    val context = LocalContext.current
    val tints = g7Tints()
    var showOutputs by remember { mutableStateOf(false) }
    val outputs = rememberPcOutputs(deckState)
    val streamingToPhone = outputs.streamingToPhone
    val hardwareOutputs = outputs.hardware
    val defaultOutput = outputs.default

    PcVolumeRow(deckState = deckState, onSetPcAudio = onSetPcAudio, highlighted = highlighted)
    if (defaultOutput != null) {
        G7Row(
            label = stringResource(R.string.pc_audio_output, defaultOutput.name),
            icon = G7Icons.volume,
            tint = tints.muted,
            note = hardwareOutputs.size.takeIf { it > 1 }?.toString(),
            onClick = { showOutputs = true },
        )
    }
    G7SwitchRow(
        label = stringResource(R.string.pc_audio_use_phone_speaker),
        checked = streamingToPhone,
        onCheckedChange = { on -> onSetPcAudio(if (on) 201 else 200, null) },
        icon = G7Icons.speaker,
        tint = tints.teal,
    )
    if (btMedia != null) {
        // The other way round: this phone's media on the PC over Bluetooth (off by default).
        G7SwitchRow(
            label = stringResource(R.string.bt_media_pc_toggle, pcName),
            sublabel = stringResource(R.string.bt_media_pc_hint),
            checked = btMedia,
            onCheckedChange = onSetBtMedia,
            icon = G7Icons.bluetooth,
            tint = tints.blue,
        )
    }

    if (showOutputs && hardwareOutputs.isNotEmpty()) {
        PcAudioOutputsDialog(
            pcName = pcName,
            devices = hardwareOutputs,
            onPick = { output ->
                (context.applicationContext as? G7LinkApplication)?.core?.setPcAudioOutput(pcId, output)
                showOutputs = false
            },
            onDismiss = { showOutputs = false },
        )
    }
}

/** Where the PC's sound goes: to this phone or not, the PC's own outputs, and the one in use. */
internal class PcOutputs(
    val streamingToPhone: Boolean,
    val hardware: List<AudioOutputDevice>,
    val default: AudioOutputDevice?,
)

@Composable
internal fun rememberPcOutputs(deckState: DeckState): PcOutputs = remember(deckState.outputDevices) {
    val hardware = deckState.outputDevices.filterNot { it.id == PHONE_SPEAKER_OUTPUT }
    PcOutputs(
        streamingToPhone = deckState.outputDevices.any { it.id == PHONE_SPEAKER_OUTPUT },
        hardware = hardware,
        default = hardware.firstOrNull { it.isDefault } ?: hardware.firstOrNull(),
    )
}

/** The PC's volume: the glyph mutes, the slider sets it, and the level or "Muted" after it. */
@Composable
internal fun PcVolumeRow(
    deckState: DeckState,
    onSetPcAudio: (volume: Int?, muted: Boolean?) -> Unit,
    highlighted: Boolean = false,
) {
    val tints = g7Tints()
    val scheme = MaterialTheme.colorScheme
    var draggingVolume by remember { mutableStateOf<Float?>(null) }
    var lastSentVolume by remember { mutableStateOf(deckState.volume.toInt()) }
    if (draggingVolume == null) {
        lastSentVolume = deckState.volume.toInt()
    }
    val shownVolume = draggingVolume?.roundToInt() ?: deckState.volume.toInt()
    val volumeLabel = stringResource(R.string.pc_audio_volume)

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(10.dp))
            .then(if (highlighted) Modifier.background(scheme.surfaceContainerHigh) else Modifier)
            .padding(start = 12.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        val muteLabel = stringResource(if (deckState.muted) R.string.pc_audio_unmute else R.string.pc_audio_mute)
        Icon(
            imageVector = if (deckState.muted) G7Icons.volumeOff else G7Icons.volume,
            contentDescription = muteLabel,
            tint = tints.teal,
            modifier = Modifier
                .size(22.dp)
                .clickable(role = Role.Button, onClickLabel = muteLabel) { onSetPcAudio(null, !deckState.muted) },
        )
        G7Slider(
            value = (draggingVolume ?: deckState.volume.toFloat()).coerceIn(0f, 100f),
            onValueChange = { v ->
                draggingVolume = v
                val rounded = v.roundToInt()
                if (rounded != lastSentVolume) {
                    lastSentVolume = rounded
                    onSetPcAudio(rounded, null)
                }
            },
            onValueChangeFinished = { draggingVolume = null },
            valueRange = 0f..100f,
            tint = tints.teal,
            trackColor = scheme.surfaceContainerHigh,
            modifier = Modifier
                .weight(1f)
                .semantics { contentDescription = volumeLabel },
        )
        Text(
            if (deckState.muted) stringResource(R.string.pc_audio_muted) else shownVolume.toString(),
            style = MaterialTheme.typography.bodyMedium,
            color = scheme.onSurfaceVariant,
        )
    }
}

@Composable
internal fun PcAudioOutputsDialog(
    pcName: String,
    devices: List<AudioOutputDevice>,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        title = { Text(stringResource(R.string.pc_audio_outputs_title, pcName)) },
        text = {
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.verticalScroll(rememberScrollState()),
            ) {
                Text(
                    stringResource(R.string.pc_audio_outputs_hint, pcName),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                devices.forEach { out ->
                    Surface(
                        onClick = { if (!out.isDefault) onPick(out.id) },
                        shape = MaterialTheme.shapes.medium,
                        color = if (out.isDefault) {
                            MaterialTheme.colorScheme.secondaryContainer
                        } else {
                            MaterialTheme.colorScheme.surfaceContainerHigh
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(
                                text = out.name,
                                style = MaterialTheme.typography.bodyMedium,
                                color = if (out.isDefault) {
                                    MaterialTheme.colorScheme.onSecondaryContainer
                                } else {
                                    MaterialTheme.colorScheme.onSurface
                                },
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            if (out.isDefault) {
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    text = stringResource(R.string.pc_audio_default_badge),
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.primary,
                                )
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.clipboard_history_done))
            }
        },
    )
}
