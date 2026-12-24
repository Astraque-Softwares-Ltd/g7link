// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.net.Uri
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.g7link.android.R
import app.g7link.android.clipboard.SendActivity
import app.g7link.android.clipboard.PhoneClipboard

/** Opens a web link on the PC; starts with the link on the clipboard, if there's one. */
@Composable
internal fun LinkDialog(pcName: String, onOpen: (String) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var text by remember {
        mutableStateOf(
            (PhoneClipboard.read(context) as? PhoneClipboard.Read.Text)?.text?.let { SendActivity.handoffUrl(it) }.orEmpty(),
        )
    }
    val url = text.trim()
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        title = { Text(stringResource(R.string.home_link_title, pcName)) },
        text = {
            androidx.compose.material3.OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                singleLine = true,
                placeholder = { Text(stringResource(R.string.home_link_hint)) },
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                    keyboardType = androidx.compose.ui.text.input.KeyboardType.Uri,
                    imeAction = androidx.compose.ui.text.input.ImeAction.Go,
                ),
                keyboardActions = androidx.compose.foundation.text.KeyboardActions(
                    onGo = { if (url.isNotEmpty()) onOpen(url) },
                ),
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = {
            TextButton(enabled = url.isNotEmpty(), onClick = { onOpen(url) }) {
                Text(stringResource(R.string.clip_action_open))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) }
        },
    )
}
