// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.content.Context
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.core.content.ContextCompat
import app.g7link.android.toggles.PhoneToggles
import app.g7link.core.LocalNetKind
import java.net.Inet4Address

/**
 * The network this phone is on, as the core is told of it to judge why a PC is offline.
 * Kept in memory only, never logged: [subnets] are the phone's own addresses ("192.168.1.23/24").
 */
data class LocalNetSnapshot(
    val kind: LocalNetKind,
    val subnets: List<String>,
    val tailnet: Boolean,
    /** Whether Android lets G7 Link reach the local network (Android 17). */
    val allowed: Boolean,
)

/** One of the networks Android lists: what it is, and its IPv4 addresses. */
internal data class SystemNetwork(val kind: LocalNetKind, val subnets: List<String>)

object LocalNetState {
    private const val HOTSPOT_STATE_ACTION = "android.net.wifi.WIFI_AP_STATE_CHANGED"
    private const val HOTSPOT_STATE_EXTRA = "wifi_state"

    /** This phone's network now, or null when it can't be read. Asks the system: not on the main thread. */
    fun read(context: Context): LocalNetSnapshot? = runCatching {
        val connectivity = context.getSystemService(ConnectivityManager::class.java) ?: return@runCatching null
        @Suppress("DEPRECATION")
        val networks = connectivity.allNetworks.mapNotNull { network ->
            val kind = connectivity.getNetworkCapabilities(network)?.let(::kindOf) ?: return@mapNotNull null
            val subnets = connectivity.getLinkProperties(network)?.linkAddresses.orEmpty()
                .filter { it.address is Inet4Address }
                .map { "${it.address.hostAddress}/${it.prefixLength}" }
            SystemNetwork(kind, subnets)
        }
        localNetOf(networks, hotspotOn(context), Tailnet.isUp(context), LocalNetwork.granted(context))
    }.getOrNull()

    /** Null for one that isn't a network of its own (a VPN), or carries nothing for apps (the carrier's, for calls). */
    private fun kindOf(network: NetworkCapabilities): LocalNetKind? = when {
        network.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> null
        network.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> LocalNetKind.WIFI
        network.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> LocalNetKind.WIRED
        !network.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) -> null
        network.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> LocalNetKind.MOBILE
        else -> LocalNetKind.OTHER
    }

    /** Whether this phone's hotspot is on, from the state Android keeps; no receiver stays registered. */
    private fun hotspotOn(context: Context): Boolean = runCatching {
        val state = ContextCompat.registerReceiver(
            context,
            null,
            IntentFilter(HOTSPOT_STATE_ACTION),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )?.getIntExtra(HOTSPOT_STATE_EXTRA, -1)
        state != null && PhoneToggles.hotspotApState(state) == true
    }.getOrDefault(false)
}

/**
 * [networks] as the one answer the core takes. With the [hotspot] on, a PC may be on a network Android
 * doesn't list, so neither "only mobile data" nor "another network" may be said: that's OTHER.
 */
internal fun localNetOf(
    networks: List<SystemNetwork>,
    hotspot: Boolean,
    tailnet: Boolean,
    allowed: Boolean,
): LocalNetSnapshot {
    val kinds = networks.map { it.kind }
    val kind = when {
        hotspot -> LocalNetKind.OTHER
        LocalNetKind.WIFI in kinds -> LocalNetKind.WIFI
        LocalNetKind.WIRED in kinds -> LocalNetKind.WIRED
        LocalNetKind.OTHER in kinds -> LocalNetKind.OTHER
        LocalNetKind.MOBILE in kinds -> LocalNetKind.MOBILE
        else -> LocalNetKind.NONE
    }
    val local = kind == LocalNetKind.WIFI || kind == LocalNetKind.WIRED
    val subnets = if (local) {
        networks
            .filter { it.kind == LocalNetKind.WIFI || it.kind == LocalNetKind.WIRED }
            .flatMap { it.subnets }
            .distinct()
            // Android lists networks in no fixed order: the same ones must compare equal.
            .sorted()
    } else {
        emptyList()
    }
    return LocalNetSnapshot(kind, subnets, tailnet, allowed)
}
