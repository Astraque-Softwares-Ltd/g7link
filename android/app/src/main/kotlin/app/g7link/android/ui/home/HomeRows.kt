// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.clipboard.SendActivity
import app.g7link.android.core.Device
import kotlinx.coroutines.launch
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.G7SectionLabel
import app.g7link.android.ui.theme.g7Tints

/**
 * Something waiting on you: a call to stop, a request from the PC, a stream
 * running. Its actions sit under it, lined up with the text.
 */
@Composable
internal fun NoticeRow(
    title: String,
    icon: ImageVector,
    tint: Color,
    text: String? = null,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
    secondaryLabel: String? = null,
    onSecondary: (() -> Unit)? = null,
    onDismiss: (() -> Unit)? = null,
) {
    Column(Modifier.fillMaxWidth()) {
        G7Row(label = title, sublabel = text, icon = icon, tint = tint) {
            if (onDismiss != null) {
                G7IconButton(
                    icon = G7Icons.close,
                    contentDescription = stringResource(R.string.action_dismiss),
                    onClick = onDismiss,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if ((actionLabel != null && onAction != null) || (secondaryLabel != null && onSecondary != null)) {
            Row(
                modifier = Modifier.padding(start = 48.dp, bottom = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (actionLabel != null && onAction != null) {
                    G7RowAction(label = actionLabel, onClick = onAction, accent = true)
                }
                if (secondaryLabel != null && onSecondary != null) {
                    G7RowAction(label = secondaryLabel, onClick = onSecondary)
                }
            }
        }
    }
}

/** A paired phone or tablet: its name as the label, then what you can do with it. */
@Composable
internal fun PeerRows(
    device: Device,
    ringing: Boolean,
    onRing: (String, Boolean) -> Unit,
    onSendFiles: (String, List<Uri>) -> Unit,
) {
    val context = LocalContext.current
    val tints = g7Tints()
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) onSendFiles(device.id, uris)
    }
    val kind = stringResource(
        if (device.kind == app.g7link.core.DeviceKind.TABLET) R.string.peer_kind_tablet else R.string.peer_kind_phone,
    )
    val battery = device.battery?.let {
        if (it.charging) {
            stringResource(R.string.battery_charging, it.level.toInt())
        } else {
            stringResource(R.string.battery_level, it.level.toInt())
        }
    }
    val filesLabel = stringResource(R.string.home_files)
    val clipboardLabel = stringResource(R.string.home_tile_clipboard)
    val ringLabel = stringResource(R.string.action_ring_device)
    Column {
        G7SectionLabel(listOfNotNull(device.name, kind, linkText(device.link), battery).joinToString(" · "))
        HomeTileGrid(
            listOf(
                HomeTileSpec(
                    id = "files",
                    label = filesLabel,
                    icon = G7Icons.upload,
                    tint = tints.amber,
                    enabled = !device.online || device.has("pair.files"),
                    onClick = { pickFiles.launch(arrayOf("*/*")) },
                ),
                HomeTileSpec(
                    id = "clipboard",
                    label = clipboardLabel,
                    icon = G7Icons.clipboard,
                    tint = tints.lavender,
                    enabled = !device.online || device.has("pair.clipboard"),
                    onClick = { context.startActivity(SendActivity.sendClipboardIntent(context, device.id, preview = true)) },
                ),
                HomeTileSpec(
                    id = "ring",
                    label = ringLabel,
                    icon = G7Icons.ring,
                    tint = tints.blue,
                    enabled = device.online && device.has("pair.ring"),
                    active = ringing,
                    toggle = true,
                    onClick = { onRing(device.id, !ringing) },
                ),
            ),
        )
    }
}
