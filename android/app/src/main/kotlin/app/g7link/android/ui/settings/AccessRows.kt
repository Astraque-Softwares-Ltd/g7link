// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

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
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.companion.PcBeaconScan
import app.g7link.android.companion.PcCompanion
import app.g7link.android.core.BackgroundAccess
import app.g7link.android.core.Device
import app.g7link.android.mirror.InputService
import app.g7link.android.notifications.NotificationListener
import app.g7link.android.photos.RecentPhotos
import app.g7link.android.storage.PhoneStorage
import app.g7link.android.toggles.PhoneToggles
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.g7Tints
import kotlinx.coroutines.launch

private fun openAppInfoSettings(context: Context) {
    runCatching {
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }
}

@Composable
internal fun AllowedText() {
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
internal fun NotificationAccess(granted: Boolean, highlighted: Boolean) {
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
internal fun BackgroundBatteryAccess(unrestricted: Boolean, highlighted: Boolean) {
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
internal fun CompanionWakeAccess(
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
internal fun DndAccess(granted: Boolean) {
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
internal fun WriteSettingsAccess(granted: Boolean) {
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
internal fun ControlAccess(on: Boolean) {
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

@Composable
internal fun RuntimePermissionAccess(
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
internal fun PhotosAccess(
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
internal fun StorageAccess(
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
