// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.R
import app.g7link.android.elevated.AdbExpiry
import app.g7link.android.elevated.Elevated
import app.g7link.android.elevated.ElevatedMethod
import app.g7link.android.elevated.PairingNotification
import app.g7link.android.elevated.ShizukuElevated
import app.g7link.android.elevated.TrustedNetworks
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.android.ui.theme.G7SectionLabel
import app.g7link.android.ui.theme.G7SwitchRow
import app.g7link.android.ui.theme.g7Tints
import kotlinx.coroutines.launch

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

/** Elevated, through the phone's own wireless debugging, Shizuku or root: real touch and keys. */
@Composable
internal fun ElevatedAccess() {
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
