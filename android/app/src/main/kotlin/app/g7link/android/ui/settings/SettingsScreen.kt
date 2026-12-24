// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import app.g7link.android.ui.player.LocalMiniPlayerInset
import app.g7link.android.ui.theme.G7Slider
import android.app.Activity
import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.R
import app.g7link.android.calls.PhoneCalls
import app.g7link.android.clipboard.PhoneClipboard
import app.g7link.android.ble.PcBleLink
import app.g7link.android.contacts.PhoneContacts
import app.g7link.android.core.Core
import app.g7link.android.core.CoreState
import app.g7link.android.core.Device
import app.g7link.android.elevated.Elevated
import app.g7link.android.sms.PhoneSms
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.ui.AppLanguage
import app.g7link.android.ui.guide.GuideHighlightTarget
import app.g7link.android.ui.home.DropsRow
import app.g7link.android.ui.remote.rememberNearbyDevices
import app.g7link.android.ui.theme.Appearance
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.G7SectionLabel
import app.g7link.android.ui.theme.G7SwitchRow
import app.g7link.android.ui.theme.G7Tabs
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.update.AppUpdater
import app.g7link.android.update.CheckForUpdates
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import app.g7link.android.ui.theme.g7Expand
import app.g7link.android.ui.theme.g7Collapse
import app.g7link.android.ui.theme.G7Chevron
import app.g7link.android.ui.theme.LocalReducedMotion
import androidx.compose.animation.AnimatedVisibility

/** Where each group sits in the list, for jumping to it from the Guide. */
private object Items {
    const val ACCESS = 2
    const val CONNECTION = 3
    const val CLIPBOARD = 4
    const val DATA = 8
}

@Composable
fun SettingsScreen(
    state: CoreState,
    appearance: Appearance,
    onAppearance: ((Appearance) -> Appearance) -> Unit,
    touchpadSensitivity: Float,
    onTouchpadSensitivity: (Float) -> Unit,
    onUnpair: (String) -> Unit,
    onPairNew: () -> Unit,
    onAccessChanged: () -> Unit,
    updater: AppUpdater,
    core: Core,
    onSetStorageEnabled: (pcId: String, enabled: Boolean) -> Unit = { _, _ -> },
    onSetMicEnabled: (pcId: String, enabled: Boolean) -> Unit = { _, _ -> },
    onSetBtMedia: (pcId: String, on: Boolean) -> Unit = { _, _ -> },
    onSetBleLink: (pcId: String, on: Boolean) -> Unit = { _, _ -> },
    onSetAgentApps: (pcId: String, on: Boolean) -> Unit = { _, _ -> },
    startWithoutAsking: Set<String> = emptySet(),
    onSetStartWithoutAsking: (pcId: String, on: Boolean) -> Unit = { _, _ -> },
    onAddSafFolder: (Uri) -> Unit = {},
    onRemoveSafFolder: (String) -> Unit = {},
    onSetClipboardHistoryEnabled: (Boolean) -> Unit = {},
    onClearClipboardHistory: () -> Unit = {},
    suggestClipboardActions: Boolean = true,
    onSetSuggestClipboardActions: (Boolean) -> Unit = {},
    touchpadHaptics: Boolean = true,
    onSetTouchpadHaptics: (Boolean) -> Unit = {},
    volumeKeysControlPc: Boolean = true,
    onSetVolumeKeysControlPc: (Boolean) -> Unit = {},
    backgroundServiceEnabled: Boolean = true,
    onToggleBackgroundService: (Boolean) -> Unit = {},
    onSetTimelineRetentionDays: (UInt) -> Unit = {},
    onClearTimeline: () -> Unit = {},
    onClearMessageCache: () -> Unit = {},
    onClearPhotoCache: () -> Unit = {},
    onClearReceivedFileHistory: () -> Unit = {},
    onClearEverything: () -> Unit = {},
    onToggleLocalSend: (Boolean) -> Unit = {},
    onToggleAwayMode: (Boolean) -> Unit = {},
    onOpenRelaySettings: () -> Unit = {},
    onOpenWalkthrough: () -> Unit = {},
    highlightTarget: GuideHighlightTarget? = null,
    onHighlightConsumed: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    var confirmUnpair by remember { mutableStateOf<Device?>(null) }
    var confirmClearEverything by remember { mutableStateOf(false) }
    var pickLanguage by remember { mutableStateOf(false) }
    var showLogoCredits by remember { mutableStateOf(false) }
    var openDeviceId by rememberSaveable { mutableStateOf<String?>(null) }
    var powerOpen by rememberSaveable { mutableStateOf(false) }
    var pulsing by remember { mutableStateOf<String?>(null) }
    var jumpToControl by remember { mutableStateOf(0) }
    val tints = g7Tints()

    // Keep a screen of rows composed on each side, so scrolling back does not rebuild them.
    @OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
    val listState = androidx.compose.foundation.lazy.rememberLazyListState(
        cacheWindow = androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f),
    )

    val reducedMotion = LocalReducedMotion.current
    LaunchedEffect(jumpToControl) {
        if (jumpToControl == 0) return@LaunchedEffect
        powerOpen = true
        pulsing = "control"
        delay(60)
        runCatching {
            if (reducedMotion) listState.scrollToItem(Items.ACCESS) else listState.animateScrollToItem(Items.ACCESS)
        }
        delay(2200)
        if (pulsing == "control") pulsing = null
    }

    val jumpScope = rememberCoroutineScope()
    LaunchedEffect(highlightTarget) {
        val target = highlightTarget ?: return@LaunchedEffect
        onHighlightConsumed()
        val (key, index) = when (target) {
            GuideHighlightTarget.SETTINGS_AWAY -> "away" to Items.CONNECTION
            GuideHighlightTarget.SETTINGS_NOTIFICATIONS -> "notifications" to Items.ACCESS
            GuideHighlightTarget.SETTINGS_CONTROL -> "control" to Items.ACCESS
            GuideHighlightTarget.SETTINGS_CALLS_CONTACTS -> "calls_contacts" to Items.ACCESS
            GuideHighlightTarget.SETTINGS_PHOTOS_STORAGE -> "photos" to Items.ACCESS
            GuideHighlightTarget.SETTINGS_BACKGROUND -> "background" to Items.CONNECTION
            GuideHighlightTarget.SETTINGS_LOCALSEND -> "localsend" to Items.CONNECTION
            GuideHighlightTarget.SETTINGS_CLIPBOARD -> "clipboard" to Items.CLIPBOARD
            GuideHighlightTarget.SETTINGS_DATA_STORAGE -> "data_storage" to Items.DATA
            else -> return@LaunchedEffect
        }
        if (key == "control") powerOpen = true
        pulsing = key
        // Not in this effect: taking the target changes its key, which would end the jump before it scrolls.
        jumpScope.launch {
            delay(60)
            runCatching { if (reducedMotion) listState.scrollToItem(index) else listState.animateScrollToItem(index) }
            delay(2200)
            if (pulsing == key) pulsing = null
        }
    }

    LazyColumn(
        state = listState,
        modifier = modifier,
        contentPadding = PaddingValues(start = 10.dp, top = 8.dp, end = 10.dp, bottom = 16.dp + LocalMiniPlayerInset.current),
    ) {
        item(key = "header", contentType = "header") {
            Text(
                stringResource(R.string.settings_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.padding(start = 12.dp, top = 12.dp, bottom = 4.dp),
            )
        }

        item(key = "devices", contentType = "group") {
            val context = LocalContext.current
            // The PC whose Bluetooth switch waits for the Nearby devices permission.
            var bleLinkFor by remember { mutableStateOf<String?>(null) }
            val nearbyDevices = rememberNearbyDevices { granted ->
                val pc = bleLinkFor
                bleLinkFor = null
                if (pc != null && granted) onSetBleLink(pc, true)
                onAccessChanged()
            }
            Column {
                G7SectionLabel(stringResource(R.string.settings_devices))
                state.devices.forEach { device ->
                    val open = openDeviceId == device.id
                    G7Row(
                        label = device.name,
                        icon = if (device.isAndroid) G7Icons.phone else G7Icons.monitor,
                        tint = tints.lavender,
                        note = stringResource(if (device.online) R.string.connected else R.string.not_connected),
                        onClick = { openDeviceId = if (open) null else device.id },
                    ) { G7Chevron(open) }
                    AnimatedVisibility(visible = open, enter = g7Expand(), exit = g7Collapse()) {
                        Column(Modifier.padding(start = 36.dp)) {
                            G7SwitchRow(
                                label = stringResource(R.string.storage_pc_toggle),
                                checked = device.storageEnabled,
                                onCheckedChange = { enabled ->
                                    onSetStorageEnabled(device.id, enabled)
                                    if (enabled && !state.storageAllFilesAccess && state.storageSafFolders.isEmpty()) {
                                        runCatching { context.startActivity(PhoneStorage.allFilesAccessIntent(context)) }
                                    }
                                },
                            )
                            if (!device.isAndroid) {
                                G7SwitchRow(
                                    label = stringResource(R.string.mic_pc_toggle),
                                    checked = device.micEnabled,
                                    onCheckedChange = { enabled -> onSetMicEnabled(device.id, enabled) },
                                )
                                G7SwitchRow(
                                    label = stringResource(R.string.bt_media_pc_toggle, device.name),
                                    sublabel = stringResource(R.string.bt_media_pc_hint),
                                    checked = device.btMedia,
                                    onCheckedChange = { on -> onSetBtMedia(device.id, on) },
                                )
                                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                                    G7SwitchRow(
                                        label = stringResource(R.string.ble_link_pc_toggle),
                                        sublabel = stringResource(R.string.ble_link_pc_hint),
                                        checked = device.bleLink,
                                        onCheckedChange = { on ->
                                            if (on && !PcBleLink.canConnect(context)) {
                                                bleLinkFor = device.id
                                                nearbyDevices.ask()
                                            } else {
                                                onSetBleLink(device.id, on)
                                            }
                                        },
                                    )
                                }
                                G7SwitchRow(
                                    label = stringResource(R.string.agent_apps_pc_toggle),
                                    sublabel = stringResource(R.string.agent_apps_pc_hint),
                                    checked = device.agentApps,
                                    onCheckedChange = { on -> onSetAgentApps(device.id, on) },
                                )
                                G7SwitchRow(
                                    label = stringResource(R.string.start_without_asking_toggle),
                                    sublabel = stringResource(R.string.start_without_asking_hint),
                                    checked = device.id in startWithoutAsking,
                                    onCheckedChange = { on -> onSetStartWithoutAsking(device.id, on) },
                                )
                                PcAddressRow(core = core, device = device)
                            }
                            DropsRow(core = core, device = device)
                            G7Row(
                                label = stringResource(R.string.action_unpair),
                                icon = G7Icons.trash,
                                tint = tints.red,
                                onClick = { confirmUnpair = device },
                            )
                        }
                    }
                }
                G7Row(
                    label = stringResource(R.string.action_pair_new),
                    icon = G7Icons.plus,
                    tint = tints.muted,
                    onClick = onPairNew,
                )
            }
        }

        item(key = "access", contentType = "group") {
            Column {
                G7SectionLabel(stringResource(R.string.settings_access))
                G7Row(
                    label = stringResource(R.string.walkthrough_done_power_label),
                    icon = G7Icons.bolt,
                    tint = tints.amber,
                    note = stringResource(
                        when {
                            state.elevated -> R.string.walkthrough_power_elevated_title
                            state.inputAccess -> R.string.walkthrough_power_assist_title
                            else -> R.string.walkthrough_power_standard_title
                        },
                    ),
                    highlighted = pulsing == "control",
                    onClick = { powerOpen = !powerOpen },
                ) { G7Chevron(powerOpen) }
                AnimatedVisibility(visible = powerOpen, enter = g7Expand(), exit = g7Collapse()) {
                    Column(Modifier.padding(start = 36.dp)) {
                        ControlAccess(state.inputAccess)
                        ElevatedAccess()
                    }
                }
                NotificationAccess(state.notificationAccess, highlighted = pulsing == "notifications")
                RuntimePermissionAccess(
                    title = stringResource(R.string.calls_title),
                    icon = G7Icons.call,
                    tint = tints.teal,
                    granted = state.callAccess,
                    permissions = PhoneCalls.permissions,
                    onAccessChanged = onAccessChanged,
                    highlighted = pulsing == "calls_contacts",
                )
                RuntimePermissionAccess(
                    title = stringResource(R.string.contacts_title),
                    icon = G7Icons.person,
                    tint = tints.blue,
                    granted = state.contactsAccess,
                    permissions = PhoneContacts.permissions,
                    onAccessChanged = onAccessChanged,
                    highlighted = pulsing == "calls_contacts",
                )
                RuntimePermissionAccess(
                    title = stringResource(R.string.sms_title),
                    icon = G7Icons.message,
                    tint = tints.blue,
                    granted = state.smsAccess,
                    permissions = PhoneSms.permissions,
                    onAccessChanged = onAccessChanged,
                    highlighted = pulsing == "calls_contacts",
                )
                PhotosAccess(
                    granted = state.photoAccess,
                    partial = state.photoPartialAccess,
                    onAccessChanged = onAccessChanged,
                    highlighted = pulsing == "photos",
                )
                StorageAccess(
                    allFiles = state.storageAllFilesAccess,
                    safFolders = state.storageSafFolders,
                    onAddSafFolder = onAddSafFolder,
                    onRemoveSafFolder = onRemoveSafFolder,
                    highlighted = pulsing == "photos",
                )
                DndAccess(state.dndAccess)
                WriteSettingsAccess(state.writeSettingsAccess || state.elevated)
                BankingPauseAccess()
            }
        }

        item(key = "connection", contentType = "group") {
            Column {
                G7SectionLabel(stringResource(R.string.settings_connection))
                G7SwitchRow(
                    label = stringResource(R.string.guide_away_title),
                    checked = state.awayMode,
                    onCheckedChange = onToggleAwayMode,
                    icon = G7Icons.signal,
                    tint = tints.teal,
                    highlighted = pulsing == "away",
                )
                G7Row(
                    label = stringResource(R.string.relay_settings_title),
                    icon = G7Icons.globe,
                    tint = tints.blue,
                    onClick = onOpenRelaySettings,
                )
                G7SwitchRow(
                    label = stringResource(R.string.settings_run_in_background),
                    checked = backgroundServiceEnabled,
                    onCheckedChange = onToggleBackgroundService,
                    icon = G7Icons.always,
                    tint = tints.lavender,
                    highlighted = pulsing == "background",
                )
                BackgroundBatteryAccess(state.backgroundUnrestricted, highlighted = pulsing == "background")
                CompanionWakeAccess(
                    associated = state.companionAssociated,
                    devices = state.devices,
                    onAccessChanged = onAccessChanged,
                )
                G7SwitchRow(
                    label = stringResource(R.string.settings_localsend_title),
                    checked = state.localsendEnabled,
                    onCheckedChange = onToggleLocalSend,
                    icon = G7Icons.upload,
                    tint = tints.green,
                    highlighted = pulsing == "localsend",
                )
            }
        }

        item(key = "clipboard", contentType = "group") {
            val context = LocalContext.current
            var syncPasswords by remember { mutableStateOf(PhoneClipboard.syncPasswords(context)) }
            Column {
                G7SectionLabel(stringResource(R.string.settings_clipboard_title))
                // Elevated's own row knows every way to start it.
                G7Row(
                    label = stringResource(R.string.settings_background_clipboard_title),
                    sublabel = stringResource(if (state.elevated) R.string.clip_auto_on else R.string.clip_auto_off),
                    icon = G7Icons.clipboard,
                    tint = tints.lavender,
                    highlighted = pulsing == "clipboard",
                    onClick = { jumpToControl++ },
                ) {
                    if (state.elevated) {
                        AllowedText()
                    } else {
                        // Named for what Elevated's row needs now; that row does it.
                        val elevated by Elevated.state.collectAsStateWithLifecycle()
                        val label = when (elevated) {
                            is Elevated.State.Paused -> R.string.elevated_trust_network
                            Elevated.State.Waiting, Elevated.State.Starting -> R.string.elevated_try_again
                            else -> R.string.elevated_set_up
                        }
                        G7RowAction(label = stringResource(label), onClick = { jumpToControl++ })
                    }
                }
                G7SwitchRow(
                    label = stringResource(R.string.settings_clipboard_passwords),
                    sublabel = stringResource(R.string.settings_clipboard_passwords_hint),
                    checked = syncPasswords,
                    onCheckedChange = {
                        syncPasswords = it
                        PhoneClipboard.setSyncPasswords(context, it)
                    },
                    icon = G7Icons.shield,
                    tint = tints.amber,
                )
                G7SwitchRow(
                    label = stringResource(R.string.settings_clipboard_suggestions),
                    checked = suggestClipboardActions,
                    onCheckedChange = onSetSuggestClipboardActions,
                    icon = G7Icons.lightbulb,
                    tint = tints.blue,
                )
            }
        }

        item(key = "remote", contentType = "group") {
            val sensitivityTitle = stringResource(R.string.settings_touchpad_sensitivity)
            Column {
                G7SectionLabel(stringResource(R.string.settings_remote))
                G7Row(
                    label = sensitivityTitle,
                    icon = G7Icons.pointer,
                    tint = tints.teal,
                    note = stringResource(R.string.settings_touchpad_sensitivity_value, touchpadSensitivity),
                )
                G7Slider(
                    value = touchpadSensitivity,
                    onValueChange = onTouchpadSensitivity,
                    valueRange = 0.5f..2.5f,
                    tint = tints.teal,
                    trackColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                    modifier = Modifier
                        .padding(start = 48.dp, end = 12.dp)
                        .semantics { contentDescription = sensitivityTitle },
                )
                G7SwitchRow(
                    label = stringResource(R.string.settings_touchpad_haptics),
                    sublabel = stringResource(R.string.settings_touchpad_haptics_note),
                    checked = touchpadHaptics,
                    onCheckedChange = onSetTouchpadHaptics,
                    icon = G7Icons.phone,
                    tint = tints.teal,
                )
                G7SwitchRow(
                    label = stringResource(R.string.settings_volume_keys_control_pc),
                    checked = volumeKeysControlPc,
                    onCheckedChange = onSetVolumeKeysControlPc,
                    icon = G7Icons.volume,
                    tint = tints.teal,
                )
            }
        }

        item(key = "theme", contentType = "group") {
            ThemeList(appearance = appearance, onSelect = { id -> onAppearance { it.copy(theme = id) } })
        }

        item(key = "appearance", contentType = "group") {
            Column {
                G7SectionLabel(stringResource(R.string.settings_appearance))
                ChoiceRow(
                    label = stringResource(R.string.settings_mode),
                    icon = G7Icons.moon,
                    tint = tints.blue,
                    options = listOf(
                        "system" to stringResource(R.string.mode_system),
                        "light" to stringResource(R.string.mode_light),
                        "dark" to stringResource(R.string.mode_dark),
                    ),
                    selected = appearance.mode,
                ) { value -> onAppearance { it.copy(mode = value) } }
                if (AppLanguage.supported) {
                    // System and English, plus the language picked from the list (or More).
                    val context = LocalContext.current
                    val language = remember { AppLanguage.current(context) }
                    val other = AppLanguage.languages.firstOrNull { it.first == language && it.first != "en" }
                    ChoiceRow(
                        label = stringResource(R.string.settings_language),
                        icon = G7Icons.globe,
                        tint = tints.teal,
                        options = listOf(
                            "" to stringResource(R.string.mode_system),
                            "en" to "English",
                            (other ?: (MORE_LANGUAGES to stringResource(R.string.settings_language_more))),
                        ),
                        selected = language,
                    ) { value ->
                        if (value == "" || value == "en") AppLanguage.set(context, value) else pickLanguage = true
                    }
                }
            }
        }

        item(key = "data_storage", contentType = "group") {
            val highlighted = pulsing == "data_storage"
            Column {
                G7SectionLabel(stringResource(R.string.settings_data_storage_title))
                G7Row(
                    label = stringResource(R.string.data_notifications_title),
                    sublabel = stringResource(R.string.data_notifications_subtitle),
                    icon = G7Icons.bell,
                    tint = tints.muted,
                    highlighted = highlighted,
                )
                G7SwitchRow(
                    label = stringResource(R.string.data_clipboard_title),
                    sublabel = stringResource(R.string.data_clipboard_subtitle),
                    checked = state.clipboardHistoryEnabled,
                    onCheckedChange = onSetClipboardHistoryEnabled,
                    icon = G7Icons.clipboard,
                    tint = tints.muted,
                )
                if (state.clipboardHistory.isNotEmpty()) {
                    G7Row(
                        label = pluralStringResource(
                            R.plurals.data_clipboard_count,
                            state.clipboardHistory.size,
                            state.clipboardHistory.size,
                        ),
                        modifier = Modifier.padding(start = 36.dp),
                    ) {
                        G7RowAction(label = stringResource(R.string.data_action_clear), onClick = onClearClipboardHistory)
                    }
                }
                G7Row(
                    label = stringResource(R.string.data_timeline_title),
                    sublabel = stringResource(R.string.data_timeline_subtitle),
                    icon = G7Icons.history,
                    tint = tints.muted,
                ) {
                    if (state.timeline.isNotEmpty() || state.timelineTotal > 0u) {
                        G7RowAction(label = stringResource(R.string.data_action_clear), onClick = onClearTimeline)
                    }
                }
                Choice(
                    options = listOf(
                        "30" to stringResource(R.string.timeline_retention_30d),
                        "90" to stringResource(R.string.timeline_retention_90d),
                        "365" to stringResource(R.string.timeline_retention_1y),
                        "0" to stringResource(R.string.timeline_retention_all),
                    ),
                    selected = state.timelineRetentionDays.toString(),
                    onSelect = { value -> value.toUIntOrNull()?.let(onSetTimelineRetentionDays) },
                    modifier = Modifier.padding(start = 48.dp, end = 12.dp, bottom = 6.dp),
                )
                G7Row(
                    label = stringResource(R.string.data_messages_title),
                    sublabel = stringResource(R.string.data_messages_subtitle),
                    icon = G7Icons.message,
                    tint = tints.muted,
                ) {
                    if (state.cachedMmsFiles > 0) {
                        G7RowAction(label = stringResource(R.string.data_action_clear), onClick = onClearMessageCache)
                    }
                }
                G7Row(
                    label = stringResource(R.string.data_photos_title),
                    sublabel = stringResource(R.string.data_photos_subtitle),
                    icon = G7Icons.photo,
                    tint = tints.muted,
                ) {
                    if (state.cachedPhotoFiles > 0) {
                        G7RowAction(label = stringResource(R.string.data_action_clear), onClick = onClearPhotoCache)
                    }
                }
                G7Row(
                    label = stringResource(R.string.data_received_files_title),
                    sublabel = stringResource(R.string.data_received_files_subtitle),
                    icon = G7Icons.download,
                    tint = tints.muted,
                ) {
                    if (state.receivedFileRecords > 0 || state.transfers.isNotEmpty()) {
                        G7RowAction(label = stringResource(R.string.data_action_clear), onClick = onClearReceivedFileHistory)
                    }
                }
                G7Row(
                    label = stringResource(R.string.data_clear_everything_button),
                    sublabel = stringResource(R.string.data_clear_everything_hint),
                    icon = G7Icons.trash,
                    tint = tints.red,
                    onClick = { confirmClearEverything = true },
                )
            }
        }

        item(key = "about", contentType = "group") {
            Column {
                G7SectionLabel(stringResource(R.string.settings_about))
                CheckForUpdates(updater)
                G7Row(
                    label = stringResource(R.string.guide_open_walkthrough),
                    icon = G7Icons.guide,
                    tint = tints.muted,
                    onClick = onOpenWalkthrough,
                )
                G7Row(
                    label = stringResource(R.string.settings_logos_credits),
                    icon = G7Icons.info,
                    tint = tints.muted,
                    onClick = { showLogoCredits = true },
                )
            }
        }
    }

    if (showLogoCredits) LogoCreditsDialog(onDismiss = { showLogoCredits = false })

    confirmUnpair?.let { device ->
        AlertDialog(
            onDismissRequest = { confirmUnpair = null },
            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            title = { Text(stringResource(R.string.unpair_title, device.name)) },
            text = { Text(stringResource(R.string.unpair_text)) },
            confirmButton = {
                TextButton(onClick = {
                    onUnpair(device.id)
                    confirmUnpair = null
                    openDeviceId = null
                }) {
                    Text(stringResource(R.string.action_unpair))
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmUnpair = null }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }

    if (pickLanguage && AppLanguage.supported) {
        val context = LocalContext.current
        val language = remember { AppLanguage.current(context) }
        AlertDialog(
            onDismissRequest = { pickLanguage = false },
            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            title = { Text(stringResource(R.string.settings_language)) },
            text = {
                Column {
                    AppLanguage.languages.forEach { (tag, name) ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .selectable(selected = tag == language, role = Role.RadioButton) {
                                    pickLanguage = false
                                    AppLanguage.set(context, tag)
                                }
                                .padding(vertical = 12.dp),
                        ) {
                            RadioButton(selected = tag == language, onClick = null)
                            Spacer(Modifier.width(12.dp))
                            Text(name, style = MaterialTheme.typography.bodyLarge)
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { pickLanguage = false }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }

    if (confirmClearEverything) {
        AlertDialog(
            onDismissRequest = { confirmClearEverything = false },
            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            title = { Text(stringResource(R.string.data_clear_everything_dialog_title)) },
            text = { Text(stringResource(R.string.data_clear_everything_dialog_body)) },
            confirmButton = {
                TextButton(onClick = {
                    onClearEverything()
                    confirmClearEverything = false
                }) {
                    Text(stringResource(R.string.data_clear_everything_confirm))
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmClearEverything = false }) {
                    Text(stringResource(R.string.action_cancel))
                }
            },
        )
    }
}

internal tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is android.content.ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** A setting picked from a few choices: its row, and the choices under it. */
@Composable
private fun ChoiceRow(
    label: String,
    icon: ImageVector,
    tint: Color,
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    G7Row(label = label, icon = icon, tint = tint)
    Choice(options, selected, onSelect, Modifier.padding(start = 48.dp, end = 12.dp, bottom = 6.dp))
}

/** The third language choice when it isn't a picked language: opens the list. */
private const val MORE_LANGUAGES = "more"

/** A row of choices, one picked: text tabs. */
@Composable
internal fun Choice(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    G7Tabs(options = options, selected = selected, onSelect = onSelect, modifier = modifier.fillMaxWidth())
}
