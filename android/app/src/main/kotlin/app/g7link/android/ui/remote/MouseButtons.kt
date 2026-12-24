// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.remoteButton
import app.g7link.android.ui.theme.G7Keycap

/**
 * The mouse buttons, as every remote tab has them: Left and Right click, and
 * with a [scrollLock], Middle between them (a tap locks the pad to scrolling, a
 * long press middle-clicks). Each is a key that taps in the hand. [trailing]
 * keys follow in the same row.
 */
@Composable
internal fun MouseButtons(
    pcId: String,
    core: Core,
    onStatus: (Core.RemoteAccess) -> Unit,
    haptics: (TrackpadHaptic) -> Unit,
    modifier: Modifier = Modifier,
    scrollLock: ScrollLock? = null,
    keyModifier: Modifier = Modifier.height(MOUSE_KEY_HEIGHT),
    trailing: @Composable RowScope.() -> Unit = {},
) {
    Row(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        G7Keycap(
            label = stringResource(R.string.remote_left_click),
            onClick = {
                haptics(TrackpadHaptic.Click)
                core.remoteButton(pcId, "left", "click", onStatus)
            },
            modifier = Modifier.weight(1f).then(keyModifier),
        )
        if (scrollLock != null) {
            val locked = scrollLock.locked
            G7Keycap(
                label = stringResource(if (locked) R.string.remote_scroll_mode else R.string.remote_middle_click),
                onClick = {
                    haptics(if (locked) TrackpadHaptic.ScrollLockOff else TrackpadHaptic.ScrollLockOn)
                    scrollLock.onChange(!locked)
                },
                onLongClick = {
                    haptics(TrackpadHaptic.LongPress)
                    core.remoteButton(pcId, "middle", "click", onStatus)
                },
                selected = locked,
                modifier = Modifier.weight(1f).then(keyModifier),
            )
        }
        G7Keycap(
            label = stringResource(R.string.remote_right_click),
            onClick = {
                haptics(TrackpadHaptic.Click)
                core.remoteButton(pcId, "right", "click", onStatus)
            },
            modifier = Modifier.weight(1f).then(keyModifier),
        )
        trailing()
    }
}

/** Left, Middle and Right, with their edge: tall under a roomy pad, the usual height when space is tight. */
internal val TALL_MOUSE_KEY_HEIGHT = 58.dp
internal val MOUSE_KEY_HEIGHT = 48.dp

/** Room the touchpad tab needs before its mouse keys stand tall. */
internal val ROOM_FOR_TALL_MOUSE_KEYS = 420.dp
