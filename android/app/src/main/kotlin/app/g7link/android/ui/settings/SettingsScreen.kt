// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import app.g7link.android.ui.player.LocalMiniPlayerInset
import app.g7link.android.ui.theme.G7Slider
import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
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
import app.g7link.android.companion.PcBeaconScan
import app.g7link.android.companion.PcCompanion
import app.g7link.android.contacts.PhoneContacts
import app.g7link.android.core.BackgroundAccess
import app.g7link.android.core.Core
import app.g7link.android.core.CoreState
import app.g7link.android.core.Device
import app.g7link.android.elevated.AdbExpiry
import app.g7link.android.elevated.Elevated
import app.g7link.android.elevated.ElevatedMethod
import app.g7link.android.elevated.PairingNotification
import app.g7link.android.elevated.ShizukuElevated
import app.g7link.android.elevated.TrustedNetworks
import app.g7link.android.mirror.InputService
import app.g7link.android.notifications.NotificationListener
import app.g7link.android.photos.RecentPhotos
import app.g7link.android.sms.PhoneSms
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.toggles.PhoneToggles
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
import app.g7link.android.ui.theme.Palettes
import app.g7link.android.ui.theme.ThemeColors
import app.g7link.android.ui.theme.g7Tints
import app.g7link.android.ui.theme.isDark
import app.g7link.android.ui.theme.themeColors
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

/**
 * The themes: G7, then the palettes from G7 Linux. Each row previews its colors
 * as the mode shows them; picking one only recolors.
 */
@Composable
private fun ThemeList(appearance: Appearance, onSelect: (String) -> Unit) {
    val systemDark = androidx.compose.foundation.isSystemInDarkTheme()
    fun colorsOf(id: String) = themeColors(id, isDark(appearance.copy(theme = id), systemDark))
    Column(Modifier.selectableGroup()) {
        G7SectionLabel(stringResource(R.string.settings_theme))
        Text(
            stringResource(R.string.settings_theme_note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 6.dp),
        )
        ThemeRow(
            name = "G7",
            sublabel = stringResource(R.string.theme_g7_sub),
            colors = colorsOf("quiet"),
            selected = appearance.theme == "quiet",
            onClick = { onSelect("quiet") },
        )
        Palettes.families.forEach { family ->
            ThemeRow(
                name = family.name,
                sublabel = stringResource(
                    if (family.light == null) R.string.theme_dark_only else R.string.theme_light_and_dark,
                ),
                colors = colorsOf(family.id),
                selected = appearance.theme == family.id,
                onClick = { onSelect(family.id) },
            )
        }
    }
}

/** A theme: a tile in its ground with its accent and five tints, its name, and a check when it's on. */
@Composable
private fun ThemeRow(name: String, sublabel: String, colors: ThemeColors, selected: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(shape)
            .then(if (selected) Modifier.background(scheme.surfaceContainer) else Modifier)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        val tints = colors.tints
        Column(
            modifier = Modifier
                .size(width = 76.dp, height = 40.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(colors.palette.surface)
                .border(1.dp, scheme.outlineVariant, RoundedCornerShape(8.dp))
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            Box(
                Modifier
                    .size(width = 34.dp, height = 6.dp)
                    .background(colors.palette.primary, RoundedCornerShape(3.dp)),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                listOf(tints.blue, tints.green, tints.amber, tints.red, tints.pink).forEach { dot ->
                    Box(Modifier.size(7.dp).background(dot, CircleShape))
                }
            }
        }
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.bodyLarge, color = scheme.onSurface)
            Text(sublabel, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
        Icon(
            G7Icons.check,
            contentDescription = null,
            tint = scheme.primary,
            modifier = Modifier.size(18.dp).alpha(if (selected) 1f else 0f),
        )
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is android.content.ContextWrapper -> baseContext.findActivity()
    else -> null
}

private fun openAppInfoSettings(context: Context) {
    runCatching {
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }
}

/** Shizuku's app, where it's started and where G7 Link is allowed. */
private fun openShizuku(context: Context) {
    context.packageManager.getLaunchIntentForPackage(ShizukuElevated.PACKAGE)
        ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        ?.let { runCatching { context.startActivity(it) } }
}

private fun openDeveloperOptionsSettings(context: Context) {
    val devIntent = Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (runCatching { context.startActivity(devIntent) }.isFailure) {
        runCatching {
            context.startActivity(Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }
}

@Composable
private fun AllowedText() {
    Text(
        stringResource(R.string.access_allowed),
        style = MaterialTheme.typography.labelLarge,
        color = g7Tints().teal,
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 7.dp),
    )
}

/**
 * Something Android must allow: Allowed (tap to manage it in Android's settings)
 * or an Allow button.
 */
@Composable
private fun AccessRow(
    label: String,
    icon: ImageVector,
    tint: Color,
    granted: Boolean,
    onAllow: () -> Unit,
    onManage: () -> Unit,
    sublabel: String? = null,
    highlighted: Boolean = false,
    allowLabel: String = stringResource(R.string.action_allow),
) {
    G7Row(
        label = label,
        icon = icon,
        tint = tint,
        sublabel = sublabel,
        highlighted = highlighted,
        onClick = if (granted) onManage else onAllow,
    ) {
        if (granted) AllowedText() else G7RowAction(label = allowLabel, onClick = onAllow)
    }
}

/**
 * Android holds some settings back for apps installed from a file: where to
 * allow them.
 */
@Composable
private fun RestrictedRow() {
    val context = LocalContext.current
    G7Row(
        label = stringResource(R.string.action_app_info),
        sublabel = stringResource(R.string.notifications_restricted),
        icon = G7Icons.shield,
        tint = g7Tints().muted,
        onClick = { openAppInfoSettings(context) },
    )
}

/** Notification access, which mirroring needs. Android shows the switch in its own settings. */
@Composable
private fun NotificationAccess(granted: Boolean, highlighted: Boolean) {
    val context = LocalContext.current
    val open = { runCatching { context.startActivity(NotificationListener.settingsIntent(context)) }.let {} }
    AccessRow(
        label = stringResource(R.string.notifications_title),
        icon = G7Icons.bell,
        tint = g7Tints().blue,
        granted = granted,
        onAllow = open,
        onManage = open,
        highlighted = highlighted,
    )
    if (!granted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) RestrictedRow()
}

/** Unrestricted background execution and the phone maker's own battery settings. */
@Composable
private fun BackgroundBatteryAccess(unrestricted: Boolean, highlighted: Boolean) {
    val context = LocalContext.current
    val oemGuide = BackgroundAccess.oemGuideResId()?.let { stringResource(it) }
    AccessRow(
        label = stringResource(R.string.background_title),
        icon = G7Icons.battery,
        tint = g7Tints().green,
        granted = unrestricted,
        onAllow = { runCatching { context.startActivity(BackgroundAccess.requestIntent(context)) } },
        onManage = { runCatching { context.startActivity(BackgroundAccess.oemSettingsIntent(context)) } },
        highlighted = highlighted,
    )
    G7Row(
        label = stringResource(R.string.battery_open_oem_settings),
        sublabel = oemGuide,
        modifier = Modifier.padding(start = 36.dp),
        onClick = { runCatching { context.startActivity(BackgroundAccess.oemSettingsIntent(context)) } },
    )
}

/**
 * Wake when PC is nearby: the Nearby devices permission for the scan that finds
 * paired PCs' beacons (Android 12 and later), and the Companion Device
 * association that lets G7 Link start its connection from the background.
 */
@Composable
private fun CompanionWakeAccess(
    associated: Boolean,
    devices: List<Device>,
    onAccessChanged: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val scans = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
    var scanAllowed by remember { mutableStateOf(!scans || PcBeaconScan.canScan(context)) }
    val notFound = stringResource(R.string.companion_wake_not_found)
    val chooserLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartIntentSenderForResult(),
    ) { result ->
        if (result.resultCode == Activity.RESULT_OK) {
            PcCompanion.startObservingPresence(context)
        }
        onAccessChanged()
    }
    val primaryPc = devices.firstOrNull { it.online } ?: devices.firstOrNull()
    val associate: () -> Unit = {
        val activity = context.findActivity()
        val pc = primaryPc
        if (activity != null && pc != null) {
            scope.launch {
                // Android 12 and later: the chooser shows the PC whose beacon this phone just saw.
                val address = if (scans) PcCompanion.findPc(context, pc.id) else null
                if (scans && address == null) {
                    Toast.makeText(context, notFound, Toast.LENGTH_LONG).show()
                    return@launch
                }
                PcCompanion.requestAssociation(
                    activity = activity,
                    pcName = pc.name,
                    pcDeviceId = pc.id,
                    address = address,
                    onResult = { onAccessChanged() },
                    onLauncherFallback = { sender ->
                        runCatching {
                            chooserLauncher.launch(IntentSenderRequest.Builder(sender).build())
                        }
                    },
                )
            }
        }
    }
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        scanAllowed = granted
        onAccessChanged()
        if (granted && !associated) associate()
    }
    val start = {
        if (!scanAllowed) permissionLauncher.launch(Manifest.permission.BLUETOOTH_SCAN) else associate()
    }
    AccessRow(
        label = stringResource(R.string.companion_wake_title),
        icon = G7Icons.monitor,
        tint = g7Tints().blue,
        granted = associated && scanAllowed,
        onAllow = start,
        onManage = start,
        allowLabel = stringResource(R.string.companion_wake_associate),
    )
}

/** Do Not Disturb and silent ringer control from a PC. */
@Composable
private fun DndAccess(granted: Boolean) {
    val context = LocalContext.current
    val open = { runCatching { context.startActivity(PhoneToggles.dndSettingsIntent()) }.let {} }
    AccessRow(
        label = stringResource(R.string.dnd_access_title),
        icon = G7Icons.moon,
        tint = g7Tints().lavender,
        granted = granted,
        onAllow = open,
        onManage = open,
    )
}

/** Screen brightness control from a PC (Modify system settings, or Elevated). */
@Composable
private fun WriteSettingsAccess(granted: Boolean) {
    val context = LocalContext.current
    val open = { runCatching { context.startActivity(PhoneToggles.writeSettingsIntent(context)) }.let {} }
    AccessRow(
        label = stringResource(R.string.write_settings_title),
        icon = G7Icons.sun,
        tint = g7Tints().amber,
        granted = granted,
        onAllow = open,
        onManage = open,
    )
}

/** Assist: G7 Link's accessibility service, turned on in Android's settings. */
@Composable
private fun ControlAccess(on: Boolean) {
    val context = LocalContext.current
    val open = { runCatching { context.startActivity(InputService.settingsIntent()) }.let {} }
    AccessRow(
        label = stringResource(R.string.walkthrough_power_assist_title),
        sublabel = stringResource(R.string.control_title),
        icon = G7Icons.pointer,
        tint = g7Tints().pink,
        granted = on,
        onAllow = open,
        onManage = open,
    )
    if (!on && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) RestrictedRow()
}

/** Elevated, through the phone's own wireless debugging, Shizuku or root: real touch and keys. */
@Composable
private fun ElevatedAccess() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val tints = g7Tints()
    val state by Elevated.state.collectAsStateWithLifecycle()
    var steps by remember { mutableStateOf(false) }
    val shizukuInstalled = remember { ShizukuElevated.installed(context) }
    val failure = (state as? Elevated.State.Failed)?.reason
    val shizukuFailure = failure == Elevated.Reason.ShizukuNotRunning ||
        failure == Elevated.Reason.ShizukuDenied || failure == Elevated.Reason.ShizukuRoot
    // Through Shizuku, the way back is in Shizuku's app, not Developer options.
    val viaShizuku = Elevated.usesShizuku() || shizukuFailure
    val methods = remember { ElevatedMethod.available(shizukuInstalled, Elevated.isRootAvailable()) }
    var method by remember {
        mutableStateOf(if (Elevated.usesShizuku()) ElevatedMethod.Shizuku else ElevatedMethod.WirelessDebugging)
    }
    fun setUp() {
        when (method) {
            ElevatedMethod.WirelessDebugging -> {
                Elevated.useWirelessDebugging()
                steps = true
            }
            ElevatedMethod.Shizuku -> scope.launch {
                if (!Elevated.setUpWithShizuku() && !ShizukuElevated.running()) openShizuku(context)
            }
            ElevatedMethod.Root -> scope.launch { Elevated.setUpWithRoot() }
        }
    }
    val status = when (state) {
        Elevated.State.Waiting -> when {
            Elevated.usesShizuku() -> R.string.elevated_shizuku_waiting
            // On already: G7 Link just can't reach it yet.
            Elevated.wirelessDebuggingOn() -> R.string.elevated_waiting_unreachable
            else -> R.string.elevated_waiting
        }
        Elevated.State.Starting -> R.string.elevated_starting
        is Elevated.State.Failed -> when ((state as Elevated.State.Failed).reason) {
            Elevated.Reason.NotPaired -> R.string.elevated_not_paired
            Elevated.Reason.RootDenied -> R.string.elevated_root_failed
            Elevated.Reason.ShizukuNotRunning -> R.string.elevated_shizuku_not_running
            Elevated.Reason.ShizukuDenied -> R.string.elevated_shizuku_denied
            Elevated.Reason.ShizukuRoot -> R.string.elevated_shizuku_root
            else -> R.string.elevated_failed
        }
        is Elevated.State.Paused -> R.string.elevated_paused
        Elevated.State.Running -> when {
            Elevated.rootActive -> R.string.elevated_method_root
            Elevated.shizukuActive -> R.string.elevated_method_shizuku
            else -> R.string.elevated_method_wireless
        }
        else -> null
    }
    G7Row(
        label = stringResource(R.string.walkthrough_power_elevated_title),
        sublabel = status?.let { stringResource(it) },
        icon = G7Icons.bolt,
        tint = tints.amber,
    ) {
        when (state) {
            Elevated.State.NotSetUp, is Elevated.State.Failed ->
                G7RowAction(label = stringResource(R.string.elevated_set_up), onClick = { setUp() }, accent = true)
            Elevated.State.Waiting -> G7RowAction(
                label = stringResource(R.string.elevated_try_again),
                onClick = {
                    // Picked another way while waiting for this one.
                    val waitingFor =
                        if (Elevated.usesShizuku()) ElevatedMethod.Shizuku else ElevatedMethod.WirelessDebugging
                    if (method != waitingFor) {
                        setUp()
                    } else {
                        scope.launch {
                            if (Elevated.usesShizuku()) {
                                if (!Elevated.start() && !ShizukuElevated.running()) openShizuku(context)
                            } else {
                                PairingNotification.show(context)
                                if (!Elevated.start()) openDeveloperOptionsSettings(context)
                            }
                        }
                    }
                },
            )
            is Elevated.State.Paused -> G7RowAction(
                label = stringResource(R.string.elevated_trust_network),
                onClick = { Elevated.trustCurrentNetwork() },
                accent = true,
            )
            Elevated.State.Running -> G7RowAction(
                label = stringResource(R.string.elevated_turn_off),
                onClick = { scope.launch { Elevated.forget() } },
            )
            Elevated.State.Starting -> CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        }
    }
    if (AdbExpiry.exists && !viaShizuku && !Elevated.rootActive && method == ElevatedMethod.WirelessDebugging) {
        val keep by AdbExpiry.keep.collectAsStateWithLifecycle()
        G7SwitchRow(
            label = stringResource(R.string.elevated_keep),
            sublabel = stringResource(R.string.elevated_keep_text),
            checked = keep,
            onCheckedChange = AdbExpiry::set,
            modifier = Modifier.padding(start = 36.dp),
        )
    }
    if (state != Elevated.State.NotSetUp && Elevated.pairedWithWirelessDebugging()) TrustedWifiNetworks(state)
    if (state == Elevated.State.Waiting || state is Elevated.State.Failed) {
        if (viaShizuku && shizukuInstalled) {
            G7Row(
                label = stringResource(R.string.elevated_open_shizuku),
                modifier = Modifier.padding(start = 36.dp),
                onClick = { openShizuku(context) },
            )
        } else {
            G7Row(
                label = stringResource(R.string.elevated_open_developer),
                modifier = Modifier.padding(start = 36.dp),
                onClick = {
                    PairingNotification.show(context)
                    openDeveloperOptionsSettings(context)
                },
            )
        }
    }
    // Shizuku and root only show when the phone has them, and nothing asks for
    // either until the user picks it and taps Set up. To change the way it
    // started, turn it off first.
    if (methods.size > 1 && state != Elevated.State.Running && state != Elevated.State.Starting) {
        Column(
            modifier = Modifier.padding(start = 48.dp, end = 12.dp, bottom = 6.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                stringResource(R.string.elevated_start_with),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Choice(
                options = methods.map { option ->
                    option.name to stringResource(
                        when (option) {
                            ElevatedMethod.WirelessDebugging -> R.string.elevated_method_wireless
                            ElevatedMethod.Shizuku -> R.string.elevated_method_shizuku
                            ElevatedMethod.Root -> R.string.elevated_method_root
                        },
                    )
                },
                selected = method.name,
                onSelect = { picked -> method = ElevatedMethod.valueOf(picked) },
            )
            val hint = when (method) {
                ElevatedMethod.WirelessDebugging -> null
                ElevatedMethod.Shizuku -> R.string.elevated_shizuku_hint
                ElevatedMethod.Root -> R.string.elevated_root_hint
            }
            hint?.let {
                Text(
                    stringResource(it),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
    if (steps) {
        LaunchedEffect(Unit) { AdbExpiry.told() }
        AlertDialog(
            onDismissRequest = { steps = false },
            title = { Text(stringResource(R.string.elevated_steps_title)) },
            text = {
                val text = if (PairingNotification.onPcFirst) R.string.elevated_steps_pc else R.string.elevated_steps
                Text(stringResource(text), Modifier.verticalScroll(rememberScrollState()))
            },
            confirmButton = {
                TextButton(onClick = {
                    steps = false
                    PairingNotification.show(context)
                    openDeveloperOptionsSettings(context)
                }) { Text(stringResource(R.string.elevated_open_developer)) }
            },
            dismissButton = {
                TextButton(onClick = { steps = false }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }
}

/**
 * The Wi-Fi networks G7 Link turns Wireless debugging on in for Elevated:
 * the one the phone is on, to trust, and the trusted ones, to remove.
 */
@Composable
private fun TrustedWifiNetworks(state: Elevated.State) {
    val context = LocalContext.current
    val tints = g7Tints()
    val trusted by remember { TrustedNetworks.trusted(context).let { TrustedNetworks.list } }
        .collectAsStateWithLifecycle()
    // Elevated's state follows the network, so the phone's network is read again with it.
    val current = remember(state, trusted) { TrustedNetworks.current(context)?.takeIf { it.identifiable } }
    Column(Modifier.padding(start = 36.dp)) {
        G7SectionLabel(stringResource(R.string.elevated_trusted_networks))
        if (current != null && trusted.none { it.matches(current) }) {
            G7Row(
                label = stringResource(R.string.elevated_network, current.address),
                sublabel = stringResource(R.string.elevated_this_network),
                icon = G7Icons.wifi,
                tint = tints.muted,
            ) {
                G7RowAction(
                    label = stringResource(R.string.elevated_trust_network),
                    onClick = { Elevated.trustCurrentNetwork() },
                )
            }
        }
        trusted.forEach { network ->
            G7Row(
                label = stringResource(R.string.elevated_network, network.address),
                sublabel = if (current != null && network.matches(current)) stringResource(R.string.elevated_this_network) else null,
                icon = G7Icons.wifi,
                tint = tints.teal,
            ) {
                G7RowAction(
                    label = stringResource(R.string.elevated_remove_network),
                    onClick = { Elevated.untrust(network) },
                )
            }
        }
        if (trusted.isEmpty() && current == null) {
            Text(
                stringResource(R.string.elevated_no_trusted_networks),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
            )
        }
    }
}

@Composable
private fun RuntimePermissionAccess(
    title: String,
    icon: ImageVector,
    tint: Color,
    granted: Boolean,
    permissions: Array<String>,
    onAccessChanged: () -> Unit,
    highlighted: Boolean = false,
) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { grants ->
        onAccessChanged()
        if (grants.values.none { it }) {
            openAppInfoSettings(context)
        }
    }
    AccessRow(
        label = title,
        icon = icon,
        tint = tint,
        granted = granted,
        onAllow = { ask.launch(permissions) },
        onManage = { openAppInfoSettings(context) },
        highlighted = highlighted,
    )
}

@Composable
private fun PhotosAccess(
    granted: Boolean,
    partial: Boolean,
    onAccessChanged: () -> Unit,
    highlighted: Boolean,
) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { grants ->
        onAccessChanged()
        if (grants.values.none { it }) {
            openAppInfoSettings(context)
        }
    }
    AccessRow(
        label = stringResource(R.string.photos_title),
        icon = G7Icons.photo,
        tint = g7Tints().coral,
        granted = granted && !partial,
        onAllow = { ask.launch(RecentPhotos.permissions) },
        onManage = { openAppInfoSettings(context) },
        highlighted = highlighted,
        allowLabel = stringResource(if (partial) R.string.action_select_photos else R.string.action_allow),
    )
}

@Composable
private fun StorageAccess(
    allFiles: Boolean,
    safFolders: List<String>,
    onAddSafFolder: (Uri) -> Unit,
    onRemoveSafFolder: (String) -> Unit,
    highlighted: Boolean,
) {
    val context = LocalContext.current
    val pickFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) onAddSafFolder(uri)
    }
    val open = { runCatching { context.startActivity(PhoneStorage.allFilesAccessIntent(context)) }.let {} }
    AccessRow(
        label = stringResource(R.string.storage_all_files_title),
        icon = G7Icons.folder,
        tint = g7Tints().amber,
        granted = allFiles,
        onAllow = open,
        onManage = open,
        highlighted = highlighted,
    )
    if (!allFiles) {
        G7Row(
            label = stringResource(R.string.storage_saf_title),
            modifier = Modifier.padding(start = 36.dp),
        ) {
            G7RowAction(label = stringResource(R.string.storage_add_folder), onClick = { pickFolder.launch(null) })
        }
        safFolders.forEach { name ->
            G7Row(label = name, modifier = Modifier.padding(start = 36.dp)) {
                G7RowAction(label = stringResource(R.string.storage_remove_folder), onClick = { onRemoveSafFolder(name) })
            }
        }
    }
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
