// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.R
import app.g7link.android.core.Core.DeckPressResult
import app.g7link.android.core.Core.PcAudioRequest
import app.g7link.core.Event
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import kotlinx.coroutines.flow.update

/** Presses a Deck tile on a paired PC (`deck.press`); says when it couldn't. */
suspend fun Core.deckPress(id: String, tile: String): DeckPressResult {
    startJob?.join()
    val node = node ?: run {
        _messages.tryEmit(context.getString(R.string.error_not_connected))
        return DeckPressResult.Offline
    }
    return try {
        node.deckPress(id, tile)
        DeckPressResult.Ok
    } catch (e: G7LinkException) {
        when (e) {
            is G7LinkException.Denied -> DeckPressResult.Denied
            is G7LinkException.Offline -> {
                _messages.tryEmit(describe(e))
                DeckPressResult.Offline
            }
            is G7LinkException.NotFound -> DeckPressResult.NotFound
            else -> {
                _messages.tryEmit(describe(e))
                DeckPressResult.Failed
            }
        }
    }
}

/** Sets the PC's master volume (`0..=100` or `200`/`201` for phone speaker relay) and/or mute state (`deck.audio.set`). */
fun Core.setPcAudio(id: String, volume: Int? = null, muted: Boolean? = null) {
    val isSpeakerRelayToggle = volume == 200 || volume == 201
    val wireVol = if (isSpeakerRelayToggle) {
        volume.toUByte()
    } else {
        volume?.coerceIn(0, 100)?.toUByte()
    }
    // Optimistic local state update so the slider, mute button, and phone speaker switch don't snap back while the RPC runs.
    _state.update { s ->
        val current = s.device(id)?.deckState
        if (current != null) {
            val updatedOutputs = when (volume) {
                201 -> if (current.outputDevices.any { it.id == PHONE_SPEAKER_OUTPUT }) {
                    current.outputDevices
                } else {
                    current.outputDevices + app.g7link.core.AudioOutputDevice(
                        id = PHONE_SPEAKER_OUTPUT,
                        name = "Phone speaker (G7 Link)",
                        isDefault = false,
                    )
                }
                200 -> current.outputDevices.filterNot { it.id == PHONE_SPEAKER_OUTPUT }
                else -> current.outputDevices
            }
            s.reduce(
                Event.DeckState(
                    id = id,
                    state = current.copy(
                        volume = if (isSpeakerRelayToggle) current.volume else (wireVol ?: current.volume),
                        muted = muted ?: current.muted,
                        outputDevices = updatedOutputs,
                    ),
                ),
            )
        } else {
            s
        }
    }
    audioSender.offer(
        id,
        PcAudioRequest(
            relay = wireVol.takeIf { isSpeakerRelayToggle },
            volume = wireVol.takeIf { !isSpeakerRelayToggle },
            muted = muted,
        ),
    )
}

internal suspend fun Core.sendPcAudio(node: G7LinkNode, id: String, volume: UByte?, muted: Boolean?) {
    try {
        node.setPcAudio(id, volume, muted)
    } catch (e: G7LinkException) {
        if (e is G7LinkException.Denied) {
            val name = _state.value.nameOf(id).orEmpty()
            _messages.tryEmit(context.getString(R.string.remote_denied_title, name))
        } else if (e !is G7LinkException.Offline) {
            _messages.tryEmit(describe(e))
        }
    }
}

/** Makes [output], one of the PC's audio outputs, its default (`deck.audio.set { output }`). */
fun Core.setPcAudioOutput(id: String, output: String) {
    // Shown at once; the PC's next state confirms it or puts it back.
    _state.update { s ->
        val current = s.device(id)?.deckState ?: return@update s
        s.reduce(
            Event.DeckState(
                id = id,
                state = current.copy(
                    outputDevices = current.outputDevices.map {
                        if (it.id == PHONE_SPEAKER_OUTPUT) it else it.copy(isDefault = it.id == output)
                    },
                ),
            ),
        )
    }
    enqueueRemoteOp { node ->
        try {
            node.setPcAudioOutput(id, output)
        } catch (e: G7LinkException) {
            if (e is G7LinkException.Denied) {
                val name = _state.value.nameOf(id).orEmpty()
                _messages.tryEmit(context.getString(R.string.remote_denied_title, name))
            } else if (e !is G7LinkException.Offline) {
                _messages.tryEmit(describe(e))
            }
        }
    }
}
