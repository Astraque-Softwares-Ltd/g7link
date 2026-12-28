// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.update

import android.content.Context
import android.content.Intent
import android.text.format.Formatter
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.BuildConfig
import app.g7link.android.R
import app.g7link.android.ui.agents.ButtonPair
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Mark
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.g7Tints

/**
 * A small download icon in Home's header while there's an update, with a dot
 * while it waits for you. Tapping it opens what's new and Update.
 */
@Composable
internal fun UpdateButton(updater: AppUpdater) {
    val state by updater.state.collectAsStateWithLifecycle()
    var open by rememberSaveable { mutableStateOf(false) }
    // Gone while it's open: another one doesn't open it by itself.
    LaunchedEffect(state.update == null) { if (state.update == null) open = false }
    val update = state.update ?: return
    val underWay = state is AppUpdater.State.Downloading || state is AppUpdater.State.Installing
    Box {
        G7IconButton(
            icon = G7Icons.download,
            contentDescription = stringResource(R.string.update_title, update.title(LocalContext.current)),
            onClick = { open = true },
            tint = if (underWay) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary,
        )
        if (!underWay) {
            Box(
                Modifier
                    .align(Alignment.TopEnd)
                    .offset(x = (-9).dp, y = 10.dp)
                    .size(7.dp)
                    .background(MaterialTheme.colorScheme.primary, CircleShape),
            )
        }
        if (open) UpdateSheet(updater, state, update, onDismiss = { open = false })
    }
}

/** An update: its version, its size and what's new, with Update or Later, and then how far it is. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun UpdateSheet(updater: AppUpdater, state: AppUpdater.State, update: AppUpdater.Update, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scheme = MaterialTheme.colorScheme
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = scheme.surfaceContainerHigh,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                G7Mark(Modifier.padding(start = 2.dp))
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.about_version, update.title(context)), style = MaterialTheme.typography.titleMedium)
                    Text(
                        listOfNotNull(
                            stringResource(R.string.update_have, BuildConfig.VERSION_NAME),
                            update.size.takeIf { it > 0 }?.let { Formatter.formatShortFileSize(context, it) },
                        ).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                    )
                }
            }
            if (update.news.isNotEmpty()) News(update.news)
            updateStatus(state)?.let { status ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        status,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (state is AppUpdater.State.Failed) g7Tints().amber else scheme.onSurfaceVariant,
                    )
                    UpdateProgress(state, Modifier.fillMaxWidth())
                }
            }
            val underWay = state is AppUpdater.State.Downloading || state is AppUpdater.State.Installing
            ButtonPair(
                secondary = stringResource(if (underWay) R.string.update_hide else R.string.update_later),
                onSecondary = onDismiss,
                secondaryEnabled = true,
                primary = stringResource(
                    when (state) {
                        is AppUpdater.State.NeedsPermission -> R.string.action_allow
                        is AppUpdater.State.Failed -> R.string.action_try_again
                        else -> R.string.action_update
                    },
                ),
                onPrimary = {
                    if (state is AppUpdater.State.NeedsPermission) {
                        context.startActivity(updater.allowInstallsIntent())
                    } else {
                        updater.requestInstall(update)?.let(context::startActivity)
                    }
                },
                primaryEnabled = !underWay,
            )
            G7RowAction(
                label = stringResource(R.string.update_all_changes),
                onClick = { openNotes(context, update) },
                modifier = Modifier.align(Alignment.CenterHorizontally),
            )
        }
    }
}

@Composable
private fun News(lines: List<AppUpdater.NewsLine>) {
    val tints = g7Tints()
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        lines.forEach { line ->
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                val (icon, tint) = when (line.kind) {
                    "fixed" -> G7Icons.check to tints.teal
                    "changed" -> G7Icons.sparkle to tints.blue
                    else -> G7Icons.plus to tints.green
                }
                Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.padding(top = 2.dp).size(16.dp))
                Text(line.text, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

/** The version's own page: everything that changed. */
internal fun openNotes(context: Context, update: AppUpdater.Update) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, update.notesUrl.toUri())) }
}
