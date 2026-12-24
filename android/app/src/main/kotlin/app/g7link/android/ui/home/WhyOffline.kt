// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import android.text.format.DateUtils
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.Device
import app.g7link.android.core.WakeState
import app.g7link.android.core.recentDrops
import app.g7link.android.ui.theme.G7Row
import app.g7link.android.ui.theme.G7RowAction
import app.g7link.core.LinkDrop
import app.g7link.core.OfflineCause
import app.g7link.core.WhyOffline

/**
 * Under [pc]'s status on Home: why it's offline, when that's known and the status doesn't already say what's
 * going on. When the switch to turn on is this phone's, [onShowAwaySwitch] goes to it.
 */
@Composable
internal fun PcWhy(pc: Device, awayMode: Boolean, onShowAwaySwitch: () -> Unit) {
    val why = pc.why ?: return
    if (pc.online || !pc.reconnect || pc.needsUpdate || pc.wakeState == WakeState.Waking) return
    val text = whyOfflineText(why, pc.name, awayMode) ?: return
    // Never cut short, whatever the text size: what to do comes last in it.
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (namesOwnAwaySwitch(why, awayMode)) {
        G7RowAction(
            label = stringResource(R.string.guide_action_show_me),
            onClick = onShowAwaySwitch,
            modifier = Modifier.padding(top = 6.dp),
        )
    }
}

/**
 * Why the device called [name] is offline, in a sentence that says what to do when there is something to
 * do; null when nothing is known to say. [awayMode]: whether Connect over mobile data is on here.
 */
@Composable
fun whyOfflineText(why: WhyOffline, name: String, awayMode: Boolean): String? =
    whySentence(why, awayMode)?.let { stringResource(it, name) }

/** What a past drop is called in the list. */
@Composable
fun dropLabel(cause: OfflineCause, name: String): String = stringResource(dropLabelRes(cause), name)

@StringRes
internal fun whySentence(why: WhyOffline, awayMode: Boolean): Int? = when (why.cause) {
    OfflineCause.OWN_NOT_ALLOWED -> R.string.why_not_allowed
    OfflineCause.OWN_NO_NETWORK -> R.string.why_no_network
    // It says the switch is off here: no longer true once it's on.
    OfflineCause.OWN_MOBILE_DATA -> R.string.why_mobile_data.takeUnless { awayMode }
    OfflineCause.INTERNET_ONLY -> when {
        !awayMode -> R.string.why_internet_only
        why.onPeer -> R.string.why_internet_only_there
        // Judged before the switch went on here: the core says what's left after its next try.
        else -> null
    }
    OfflineCause.OWN_OTHER_NETWORK -> R.string.why_other_network
    OfflineCause.PEER_ASLEEP -> R.string.why_peer_asleep
    OfflineCause.PEER_APP_CLOSED -> R.string.why_peer_app_closed
    OfflineCause.PEER_DISCONNECTED -> R.string.why_peer_disconnected
    OfflineCause.USB_UNPLUGGED -> R.string.why_usb_unplugged
    OfflineCause.ANSWERS_LOST -> R.string.why_answers_lost
    OfflineCause.SEEN_UNREACHABLE -> R.string.why_seen_unreachable
    OfflineCause.SILENCE -> if (why.ownNetOk) R.string.why_silence_net_ok else R.string.why_silence
    // A PC's own, or known only once the two are connected again: for the list.
    OfflineCause.OWN_NO_ROUTE,
    OfflineCause.OWN_ASLEEP,
    OfflineCause.OWN_APP_CLOSED,
    OfflineCause.PEER_NO_NETWORK,
    OfflineCause.PEER_MOBILE_DATA,
    OfflineCause.PEER_OTHER_NETWORK,
    OfflineCause.PEER_NO_ROUTE,
    OfflineCause.UNKNOWN,
    -> null
}

/** Whether the sentence for [why] says Connect over mobile data is off on this phone, not on the PC. */
internal fun namesOwnAwaySwitch(why: WhyOffline, awayMode: Boolean): Boolean = when (whySentence(why, awayMode)) {
    R.string.why_mobile_data, R.string.why_internet_only -> true
    else -> false
}

@StringRes
internal fun dropLabelRes(cause: OfflineCause): Int = when (cause) {
    OfflineCause.OWN_NOT_ALLOWED -> R.string.why_drop_not_allowed
    OfflineCause.OWN_NO_NETWORK -> R.string.why_drop_no_network
    OfflineCause.OWN_MOBILE_DATA -> R.string.why_drop_mobile_data
    OfflineCause.OWN_NO_ROUTE -> R.string.why_drop_no_route
    OfflineCause.OWN_OTHER_NETWORK -> R.string.why_drop_other_network
    OfflineCause.OWN_ASLEEP -> R.string.why_drop_asleep
    OfflineCause.OWN_APP_CLOSED -> R.string.why_drop_app_closed
    OfflineCause.PEER_ASLEEP -> R.string.why_drop_peer_asleep
    OfflineCause.PEER_APP_CLOSED -> R.string.why_drop_peer_app_closed
    OfflineCause.PEER_DISCONNECTED -> R.string.why_drop_peer_disconnected
    OfflineCause.INTERNET_ONLY -> R.string.why_drop_internet_only
    OfflineCause.PEER_NO_NETWORK -> R.string.why_drop_peer_no_network
    OfflineCause.PEER_MOBILE_DATA -> R.string.why_drop_peer_mobile_data
    OfflineCause.PEER_OTHER_NETWORK -> R.string.why_drop_peer_other_network
    OfflineCause.PEER_NO_ROUTE -> R.string.why_drop_peer_no_route
    OfflineCause.USB_UNPLUGGED -> R.string.why_drop_usb_unplugged
    OfflineCause.ANSWERS_LOST -> R.string.why_drop_answers_lost
    OfflineCause.SEEN_UNREACHABLE -> R.string.why_drop_seen_unreachable
    OfflineCause.SILENCE -> R.string.why_drop_silence
    OfflineCause.UNKNOWN -> R.string.why_drop_unknown
}

/** How long a drop lasted, in its two largest units: "5 min", "2 h 10 min". */
internal data class DropLength(@StringRes val text: Int, val large: Int, val small: Int = 0)

/** From [started] to [ended], both Unix seconds; a clock set back in between counts as nothing. */
internal fun dropLength(started: Long, ended: Long): DropLength {
    val seconds = (ended - started).coerceAtLeast(0L)
    val minutes = seconds / 60
    val hours = minutes / 60
    return when {
        minutes == 0L -> DropLength(R.string.why_length_s, seconds.toInt())
        hours == 0L -> DropLength(R.string.why_length_min, minutes.toInt())
        hours < 24L -> DropLength(R.string.why_length_h_min, hours.toInt(), (minutes % 60).toInt())
        else -> DropLength(R.string.why_length_d_h, (hours / 24).toInt(), (hours % 24).toInt())
    }
}

/** Settings › a device: opens the list of its recent drops. */
@Composable
fun DropsRow(core: Core, device: Device) {
    var open by remember(device.id) { mutableStateOf(false) }
    G7Row(label = stringResource(R.string.why_drops_title), onClick = { open = true })
    if (open) DropsDialog(core = core, device = device, onDismiss = { open = false })
}

/** What the core answered; [drops] is null when it couldn't read them. */
private class LoadedDrops(val drops: List<LinkDrop>?)

/** When [device] was offline lately, for how long and why, newest first. Read once, as it opens. */
@Composable
fun DropsDialog(core: Core, device: Device, onDismiss: () -> Unit) {
    val loaded by produceState<LoadedDrops?>(null, core, device.id) {
        value = LoadedDrops(core.recentDrops(device.id))
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        title = { Text(stringResource(R.string.why_drops_title)) },
        text = {
            val answer = loaded
            val drops = answer?.drops
            when {
                answer == null -> {}
                drops == null -> DropsNote(R.string.error_generic)
                drops.isEmpty() -> DropsNote(R.string.why_drops_empty)
                else -> LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
                    items(drops) { drop ->
                        G7Row(
                            label = dropLabel(drop.cause, device.name),
                            // Read out as one: the cause, then when and for how long.
                            modifier = Modifier.semantics(mergeDescendants = true) {},
                            sublabel = dropWhen(drop),
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_done)) }
        },
    )
}

@Composable
private fun DropsNote(@StringRes text: Int) {
    Text(
        stringResource(text),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** "Dec 23, 5:43 PM · 12 min". */
@Composable
private fun dropWhen(drop: LinkDrop): String {
    val started = DateUtils.formatDateTime(
        LocalContext.current,
        drop.started * 1000L,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_ALL,
    )
    val length = when (val ended = drop.ended) {
        null -> stringResource(R.string.why_still_offline)
        else -> dropLength(drop.started, ended).let { stringResource(it.text, it.large, it.small) }
    }
    return "$started · $length"
}
