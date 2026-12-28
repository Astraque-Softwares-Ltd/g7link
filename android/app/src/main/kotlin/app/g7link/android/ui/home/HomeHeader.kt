// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Device
import app.g7link.android.core.WakeState
import androidx.compose.ui.draw.clip
import app.g7link.android.ui.marks.PcMark
import app.g7link.android.ui.marks.pcOsLabel
import app.g7link.core.Link
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7Mark
import app.g7link.android.update.AppUpdater
import app.g7link.android.update.UpdateButton

/**
 * The PC's mark (the G7 mark until one is paired), its name, its connection,
 * and why it's offline when that's known; an update of G7 Link, while there's
 * one. The chevron switches PC, pairs another, refreshes, and connects or
 * disconnects.
 */
@Composable
internal fun HomeHeader(
    pc: Device?,
    pcs: List<Device>,
    highlighted: Boolean,
    onSelectPc: (String) -> Unit,
    onPairNew: () -> Unit,
    onRefresh: () -> Unit,
    onSetReconnect: (String, Boolean) -> Unit,
    awayMode: Boolean,
    onShowAwaySwitch: () -> Unit,
    updater: AppUpdater,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(10.dp))
            .then(if (highlighted) Modifier.background(scheme.surfaceContainerHigh) else Modifier)
            .padding(start = 10.dp, top = 12.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (pc == null) G7Mark() else PcMark(pc, height = 24.dp, dimmed = !pc.online)
        Column(Modifier.weight(1f)) {
            Text(
                pc?.name ?: stringResource(R.string.app_name),
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                if (pc == null) stringResource(R.string.home_no_pc_paired) else pcStatusLine(pc),
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (pc != null) PcWhy(pc, awayMode, onShowAwaySwitch)
        }
        UpdateButton(updater)
        Box {
            G7IconButton(
                icon = G7Icons.chevronDown,
                contentDescription = stringResource(R.string.home_switch_pc),
                onClick = { menuOpen = true },
                tint = scheme.onSurfaceVariant,
            )
            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                pcs.filter { it.id != pc?.id }.forEach { other ->
                    DropdownMenuItem(
                        text = { Text(other.name) },
                        leadingIcon = { PcMark(other, height = 20.dp, dimmed = !other.online) },
                        onClick = {
                            menuOpen = false
                            onSelectPc(other.id)
                        },
                    )
                }
                if (pc != null) {
                    val label = when {
                        !pc.reconnect -> R.string.action_reconnect
                        pc.online -> R.string.action_disconnect
                        else -> R.string.action_stop_reconnecting
                    }
                    DropdownMenuItem(
                        text = { Text(stringResource(label)) },
                        onClick = {
                            menuOpen = false
                            // Stays paired, and stays disconnected until Reconnect (GitHub #48).
                            onSetReconnect(pc.id, !pc.reconnect)
                        },
                    )
                }
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.action_refresh)) },
                    onClick = {
                        menuOpen = false
                        onRefresh()
                    },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(if (pcs.isEmpty()) R.string.action_pair_with_pc else R.string.action_pair_new)) },
                    onClick = {
                        menuOpen = false
                        onPairNew()
                    },
                )
            }
        }
    }
}

/** "USB · 4 ms · Ubuntu 26.04.1 LTS · 80%": how the PC is connected, what it is, its battery. */
@Composable
private fun pcStatusLine(pc: Device): String {
    val link = when {
        !pc.online && pc.wakeState == WakeState.Waking -> stringResource(R.string.wake_waking, pc.name)
        !pc.online && !pc.reconnect -> stringResource(R.string.link_not_reconnecting)
        !pc.online && pc.needsUpdate -> stringResource(R.string.link_needs_update, pc.name)
        else -> linkText(pc.link)
    }
    val battery = pc.battery?.let {
        if (it.charging) {
            stringResource(R.string.battery_charging, it.level.toInt())
        } else {
            stringResource(R.string.battery_level, it.level.toInt())
        }
    }
    val system = pc.model?.takeIf { it.isNotBlank() } ?: pcOsLabel(pc.os, pc.osVersion)
    return listOfNotNull(link, system, battery).joinToString(" · ")
}

@Composable
internal fun linkText(link: Link): String = when (link) {
    is Link.Online -> when {
        link.relayed -> stringResource(R.string.link_away)
        link.usb -> if (link.rttMs >= 1u) stringResource(R.string.link_usb_rtt, link.rttMs.toInt()) else stringResource(R.string.link_usb)
        link.rttMs >= 1u -> stringResource(R.string.link_online_rtt, link.rttMs.toInt())
        else -> stringResource(R.string.link_online)
    }
    Link.Connecting -> stringResource(R.string.link_connecting)
    is Link.Offline -> when (val seen = link.lastSeen) {
        null -> stringResource(R.string.link_never)
        else -> {
            val now = System.currentTimeMillis()
            if (now - seen * 1000 < DateUtils.MINUTE_IN_MILLIS) {
                stringResource(R.string.link_offline_now)
            } else {
                stringResource(
                    R.string.link_offline_seen,
                    DateUtils.getRelativeTimeSpanString(seen * 1000, now, DateUtils.MINUTE_IN_MILLIS),
                )
            }
        }
    }
}
