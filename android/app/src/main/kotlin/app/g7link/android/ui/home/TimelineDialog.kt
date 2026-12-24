// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.net.Uri
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.CoreState
import android.app.DownloadManager
import android.content.Intent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.FilterChip
import androidx.compose.runtime.LaunchedEffect
import androidx.core.content.FileProvider
import app.g7link.android.clipboard.PhoneClipboard
import app.g7link.core.TimelineEntry
import app.g7link.core.TimelinePage
import app.g7link.core.TimelineKind
import java.io.File
import java.text.DateFormat
import java.util.Calendar
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun TimelineDialog(
    state: CoreState,
    queryPage: suspend (TimelineKind?, String?, String?, UInt) -> TimelinePage?,
    onCopyClip: (String) -> Unit,
    onResend: (TimelineEntry) -> Unit,
    onDelete: (Long) -> Unit,
    onClearAll: () -> Unit,
    loadClipImage: suspend (String) -> ByteArray?,
    onDismiss: () -> Unit,
) {
    var search by remember { mutableStateOf("") }
    var kindFilter by remember { mutableStateOf<TimelineKind?>(null) }
    var deviceFilter by remember { mutableStateOf<String?>(null) }
    var pagedEntries by remember { mutableStateOf<List<TimelineEntry>>(state.timeline) }
    var hasMore by remember { mutableStateOf(state.timelineHasMore) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(state.timeline, search, kindFilter, deviceFilter) {
        val trimmed = search.trim().takeIf { it.isNotEmpty() }
        if (trimmed == null && kindFilter == null && deviceFilter == null) {
            pagedEntries = state.timeline
            hasMore = state.timelineHasMore
        } else {
            val page = queryPage(kindFilter, deviceFilter, trimmed, 0u)
            pagedEntries = page?.items ?: emptyList()
            hasMore = page?.hasMore ?: false
        }
    }

    val kindChips = listOf<Pair<TimelineKind?, String>>(
        null to stringResource(R.string.timeline_filter_all),
        TimelineKind.FILE to stringResource(R.string.timeline_filter_files),
        TimelineKind.CLIP to stringResource(R.string.timeline_filter_clips),
        TimelineKind.LINK to stringResource(R.string.timeline_filter_links),
        TimelineKind.PHOTO to stringResource(R.string.timeline_filter_photos),
        TimelineKind.RECORDING to stringResource(R.string.timeline_filter_recordings),
        TimelineKind.SESSION to stringResource(R.string.timeline_filter_sessions),
    )

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        title = {
            Column {
                Text(stringResource(R.string.timeline_title))
                Spacer(Modifier.height(4.dp))
                Text(
                    stringResource(R.string.timeline_subtitle),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val searchLabel = stringResource(R.string.timeline_search)
                OutlinedTextField(
                    value = search,
                    onValueChange = { search = it },
                    placeholder = { Text(searchLabel) },
                    singleLine = true,
                    modifier = Modifier
                        .fillMaxWidth()
                        .semantics { contentDescription = searchLabel },
                )
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    kindChips.forEach { (kind, label) ->
                        FilterChip(
                            selected = kindFilter == kind,
                            onClick = { kindFilter = kind },
                            label = { Text(label) },
                        )
                    }
                }
                if (state.devices.size > 1) {
                    Row(
                        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        FilterChip(
                            selected = deviceFilter == null,
                            onClick = { deviceFilter = null },
                            label = { Text(stringResource(R.string.timeline_filter_all)) },
                        )
                        state.devices.forEach { dev ->
                            FilterChip(
                                selected = deviceFilter == dev.id,
                                onClick = { deviceFilter = dev.id },
                                label = { Text(dev.name) },
                            )
                        }
                    }
                }
                when {
                    pagedEntries.isEmpty() && search.isBlank() && kindFilter == null && deviceFilter == null -> Text(
                        stringResource(R.string.timeline_empty),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    pagedEntries.isEmpty() -> Text(
                        stringResource(R.string.timeline_no_match, search.trim().ifEmpty { "…" }),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    else -> {
                        val todayLabel = stringResource(R.string.timeline_today)
                        val yesterdayLabel = stringResource(R.string.timeline_yesterday)
                        val dayLabels = remember(pagedEntries, todayLabel, yesterdayLabel) {
                            timelineDayLabels(pagedEntries, todayLabel, yesterdayLabel)
                        }
                        LazyColumn(
                            modifier = Modifier.fillMaxWidth().heightIn(max = 360.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            pagedEntries.forEachIndexed { idx, entry ->
                                val dayLabel = dayLabels[idx]
                                val prevDayLabel = if (idx > 0) dayLabels[idx - 1] else null
                                if (dayLabel != prevDayLabel) {
                                    item(key = "day_${entry.id}", contentType = "day_header") {
                                        Text(
                                            dayLabel,
                                            style = MaterialTheme.typography.labelMedium,
                                            color = MaterialTheme.colorScheme.primary,
                                            modifier = Modifier.padding(top = if (idx > 0) 6.dp else 0.dp),
                                        )
                                    }
                                }
                                item(key = entry.id, contentType = "timeline_row") {
                                    TimelineRow(
                                        entry = entry,
                                        devicePaired = state.device(entry.deviceId) != null,
                                        onCopyClip = onCopyClip,
                                        onResend = { onResend(entry) },
                                        onDelete = { onDelete(entry.id) },
                                        loadClipImage = loadClipImage,
                                    )
                                }
                            }
                            if (hasMore) {
                                item(key = "load_more") {
                                    OutlinedButton(
                                        onClick = {
                                            scope.launch {
                                                val trimmed = search.trim().takeIf { it.isNotEmpty() }
                                                val next = queryPage(kindFilter, deviceFilter, trimmed, pagedEntries.size.toUInt())
                                                if (next != null) {
                                                    pagedEntries = pagedEntries + next.items
                                                    hasMore = next.hasMore
                                                }
                                            }
                                        },
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        Text(stringResource(R.string.timeline_action_load_more))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
        dismissButton = {
            if (state.timeline.isNotEmpty()) {
                TextButton(onClick = onClearAll) {
                    Text(stringResource(R.string.timeline_action_clear_all))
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

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TimelineRow(
    entry: TimelineEntry,
    devicePaired: Boolean,
    onCopyClip: (String) -> Unit,
    onResend: () -> Unit,
    onDelete: () -> Unit,
    loadClipImage: suspend (String) -> ByteArray?,
) {
    val context = LocalContext.current
    val direction = if (entry.incoming) {
        stringResource(R.string.clipboard_history_from, entry.deviceName)
    } else {
        stringResource(R.string.clipboard_history_sent_to, entry.deviceName)
    }
    val justNowLabel = stringResource(R.string.clipboard_history_just_now)
    val meta = remember(entry.id, entry.timestamp, entry.sizeBytes, entry.durationSecs, entry.detail, direction, justNowLabel) {
        val now = System.currentTimeMillis()
        val whenText = if (now - entry.timestamp * 1000L < DateUtils.MINUTE_IN_MILLIS) {
            justNowLabel
        } else {
            DateUtils.getRelativeTimeSpanString(entry.timestamp * 1000L, now, DateUtils.MINUTE_IN_MILLIS).toString()
        }
        buildString {
            append(direction)
            append(" · ")
            append(whenText)
            if (entry.sizeBytes > 0uL) {
                append(" · ")
                append(Formatter.formatShortFileSize(context, entry.sizeBytes.toLong()))
            }
            if (entry.durationSecs > 0uL) {
                append(" · ")
                append(DateUtils.formatElapsedTime(entry.durationSecs.toLong()))
            }
            if (entry.detail.isNotEmpty()) {
                append(" · ")
                append(entry.detail)
            }
        }
    }

    val targetExists by produceState(
        initialValue = when (entry.kind) {
            TimelineKind.LINK -> true
            TimelineKind.FILE, TimelineKind.PHOTO, TimelineKind.RECORDING -> entry.target.startsWith("content://")
            else -> false
        },
        entry.target,
        entry.kind,
    ) {
        if (entry.kind == TimelineKind.FILE || entry.kind == TimelineKind.PHOTO || entry.kind == TimelineKind.RECORDING) {
            if (!entry.target.startsWith("content://") && entry.target.isNotEmpty()) {
                value = withContext(Dispatchers.IO) { File(entry.target).exists() }
            }
        }
    }
    val canOpen = when (entry.kind) {
        TimelineKind.LINK -> true
        TimelineKind.FILE, TimelineKind.PHOTO, TimelineKind.RECORDING -> targetExists
        else -> false
    }
    val canShowFolder = when (entry.kind) {
        TimelineKind.FILE, TimelineKind.PHOTO, TimelineKind.RECORDING -> entry.incoming || targetExists
        else -> false
    }
    val canCopy = when (entry.kind) {
        TimelineKind.CLIP -> entry.clipAvailable && entry.refId != null
        TimelineKind.LINK -> true
        else -> false
    }
    val canSendAgain = devicePaired && when (entry.kind) {
        TimelineKind.CLIP -> entry.clipAvailable && entry.refId != null
        TimelineKind.LINK -> true
        TimelineKind.FILE, TimelineKind.PHOTO, TimelineKind.RECORDING -> targetExists
        TimelineKind.SESSION -> false
    }

    Surface(
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                meta,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                entry.title,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            val clipId = entry.refId
            if (entry.kind == TimelineKind.CLIP && entry.clipAvailable && clipId != null && entry.imageDataUrl != null) {
                rememberClipPreview(clipId, loadClipImage)?.let { img ->
                    Image(
                        bitmap = img,
                        contentDescription = stringResource(R.string.clipboard_history_image),
                        modifier = Modifier.fillMaxWidth().heightIn(max = 100.dp),
                        contentScale = ContentScale.Fit,
                    )
                }
            }
            FlowRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                if (canOpen) {
                    FilledTonalButton(onClick = { openTimelineTarget(context, entry) }) {
                        Text(stringResource(R.string.timeline_action_open))
                    }
                }
                if (canShowFolder) {
                    TextButton(onClick = {
                        runCatching {
                            context.startActivity(
                                Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                            )
                        }
                    }) {
                        Text(stringResource(R.string.timeline_action_folder))
                    }
                }
                if (canCopy) {
                    FilledTonalButton(onClick = {
                        when (entry.kind) {
                            TimelineKind.CLIP -> entry.refId?.let(onCopyClip)
                            TimelineKind.LINK -> PhoneClipboard.write(context, entry.target.ifEmpty { entry.title })
                            else -> Unit
                        }
                    }) {
                        Text(stringResource(R.string.timeline_action_copy))
                    }
                }
                if (canSendAgain) {
                    TextButton(onClick = onResend) {
                        Text(stringResource(R.string.timeline_action_send_again))
                    }
                }
                TextButton(onClick = onDelete) {
                    Text(stringResource(R.string.timeline_action_remove))
                }
            }
        }
    }
}

private fun openTimelineTarget(context: android.content.Context, entry: TimelineEntry) {
    runCatching {
        when (entry.kind) {
            TimelineKind.LINK -> {
                val url = entry.target.ifEmpty { entry.title }
                context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            TimelineKind.FILE, TimelineKind.PHOTO, TimelineKind.RECORDING -> {
                val target = entry.target
                val uri = when {
                    target.startsWith("content://") -> Uri.parse(target)
                    target.isNotEmpty() && File(target).exists() ->
                        FileProvider.getUriForFile(context, "${context.packageName}.files", File(target))
                    else -> return
                }
                val view = Intent(Intent.ACTION_VIEW)
                    .setData(uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(Intent.createChooser(view, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            else -> Unit
        }
    }
}

private fun timelineDayLabels(
    entries: List<TimelineEntry>,
    todayLabel: String,
    yesterdayLabel: String,
): List<String> {
    if (entries.isEmpty()) return emptyList()
    val nowCal = Calendar.getInstance()
    val nowYear = nowCal.get(Calendar.YEAR)
    val nowDay = nowCal.get(Calendar.DAY_OF_YEAR)
    val itemCal = Calendar.getInstance()
    val fmt = DateFormat.getDateInstance(DateFormat.MEDIUM)
    val date = Date()
    return entries.map { entry ->
        val ms = entry.timestamp * 1000L
        itemCal.timeInMillis = ms
        val sameYear = nowYear == itemCal.get(Calendar.YEAR)
        val dayDiff = if (sameYear) nowDay - itemCal.get(Calendar.DAY_OF_YEAR) else -1
        when {
            sameYear && dayDiff == 0 -> todayLabel
            sameYear && dayDiff == 1 -> yesterdayLabel
            else -> {
                date.time = ms
                fmt.format(date)
            }
        }
    }
}

internal fun timelineDayLabel(timestampSecs: Long, todayLabel: String, yesterdayLabel: String): String {
    val nowCal = Calendar.getInstance()
    val itemCal = Calendar.getInstance().apply { timeInMillis = timestampSecs * 1000L }
    val sameYear = nowCal.get(Calendar.YEAR) == itemCal.get(Calendar.YEAR)
    val dayDiff = if (sameYear) nowCal.get(Calendar.DAY_OF_YEAR) - itemCal.get(Calendar.DAY_OF_YEAR) else -1
    return when {
        sameYear && dayDiff == 0 -> todayLabel
        sameYear && dayDiff == 1 -> yesterdayLabel
        else -> DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(timestampSecs * 1000L))
    }
}
