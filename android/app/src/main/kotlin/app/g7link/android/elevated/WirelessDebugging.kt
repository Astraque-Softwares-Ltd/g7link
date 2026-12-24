// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.edit
import app.g7link.android.elevated.Elevated.State
import io.github.muntashirakon.adb.AbsAdbConnectionManager
import io.github.muntashirakon.adb.android.AdbMdns
import java.net.InetAddress
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Whether Wireless debugging is on now. Android 17 doesn't tell apps, so
 * there it's whether adbd listens for it on this phone.
 */
private suspend fun Elevated.wirelessDebuggingAnswers(): Boolean =
    if (DebuggingSettings.hidden) adbdPort() != null else wirelessDebuggingOn()

/** The port adbd listens on for Wireless debugging, looked for on this phone. */
private suspend fun Elevated.adbdPort(): Int? =
    runCatching { LoopbackAdb.connectPort(LoopbackAdb.openPorts()) }.getOrNull()

/** [adbdPort], waited for after Wireless debugging was turned on. */
private suspend fun Elevated.awaitAdbdPort(): Int? = withTimeoutOrNull(ADBD_START_MS) {
    var port = adbdPort()
    while (port == null) {
        delay(ADBD_LOOK_MS)
        port = adbdPort()
    }
    port
}

/**
 * Stops a helper started through this phone's Wireless debugging when the
 * phone is on a Wi-Fi network the user doesn't trust, and turns Wireless
 * debugging off if G7 Link turned it on. Root, Shizuku and a PC's adb
 * don't go through it, and carry on.
 */
internal suspend fun Elevated.pauseIfUntrusted() = lock.withLock {
    if (shell == null) return@withLock
    val network = TrustedNetworks.current(context)?.takeIf { it.identifiable } ?: return@withLock
    if (TrustedNetworks.isTrusted(context, network)) return@withLock
    Log.i(TAG, "paused: this Wi-Fi network isn't trusted")
    stopLocked()
    turnOffWirelessDebugging()
    _state.value = State.Paused(network)
}

internal fun Elevated.watchDebugging() = DebuggingSettings.watch(context) { setting, ours ->
    input?.let { send(it, DebuggingSettings.REQUEST) }
    if (setting == DebuggingSettings.Setting.Wireless) onWirelessDebuggingChanged(ours)
}

private var wirelessChange: Job? = null

/** Wireless debugging was turned on or off, by G7 Link if [ours]. */
private fun Elevated.onWirelessDebuggingChanged(ours: Boolean) {
    wirelessChange?.cancel()
    wirelessChange = scope.launch {
        val on = if (DebuggingSettings.hidden) {
            // Turned off, adbd still answers for a moment.
            delay(ADBD_STOP_MS)
            awaitAdbdPort() != null
        } else {
            wirelessDebuggingOn()
        }
        DebuggingSettings.note(context, DebuggingSettings.Setting.Wireless, on)
        // Off, by anyone else: whoever turns it on next owns it.
        if (!on && !ours) prefs().edit { putBoolean(TURNED_ON, false) }
        if (on && !running) onNetworkChanged()
    }
}

/** Drops the connection to adbd; the next start makes a fresh one. */
internal fun Elevated.discardConnection() {
    runCatching { adb?.close() }
    adb = null
}

/** The phone's own adbd, as G7 Link. */
internal class Connection(context: Context) : AbsAdbConnectionManager() {
    private val key = AdbKey.load(context.noBackupFilesDir.resolve("adb"))

    init {
        setApi(Build.VERSION.SDK_INT)
        setHostAddress("127.0.0.1")
    }

    override fun getPrivateKey() = key.privateKey
    override fun getCertificate() = key.certificate
    override fun getDeviceName() = "G7Link"
}

/**
 * Connects to wireless debugging found on 127.0.0.1 (Android 17 and later,
 * see [LoopbackAdb], and earlier when mDNS finds nothing), waiting a moment
 * for it to start listening.
 */
internal suspend fun Elevated.connectOverLoopback(adb: Connection): Boolean {
    loopbackPort = null
    val deadline = System.currentTimeMillis() + CONNECT_MS
    var wait = LOOPBACK_RETRY_MS
    while (true) {
        val port = LoopbackAdb.connectPort(LoopbackAdb.openPorts())
        if (port != null) {
            loopbackPort = port
            return adb.connect(LoopbackAdb.HOST, port)
        }
        if (System.currentTimeMillis() >= deadline) return false
        // Each look tries every port on the phone: often at first, then less.
        delay(wait)
        wait = (wait * 2).coerceAtMost(LOOPBACK_RETRY_MAX_MS)
    }
}

/**
 * Connects to wireless debugging found with mDNS, or else on 127.0.0.1:
 * some phones and networks never answer the lookup (#147), and adbd
 * listens on this phone either way. A pairing adbd forgot is still
 * reported, so the user is asked to pair again.
 */
internal suspend fun Elevated.connectFoundOrLoopback(adb: Connection): Boolean =
    LoopbackAdb.foundOrLoopback(
        found = { adb.connectTls(context, CONNECT_MS) },
        loopback = { connectOverLoopback(adb) },
        onMissed = { Log.i(TAG, "wireless debugging wasn't found on the network; trying this phone directly", it) },
    )

/**
 * Pairs with the code box open on the screen: the one this phone
 * announces, or (always, from Android 17) the one found on 127.0.0.1.
 */
internal suspend fun Elevated.pairWithCodeBox(typed: String): CodeBoxPairing.Outcome {
    val code = CodeBoxPairing.code(typed) ?: return CodeBoxPairing.Outcome.WrongCode
    val loopback = LoopbackAdb.preferred()
    var announced = if (loopback) null else discover(AdbMdns.SERVICE_TYPE_TLS_PAIRING)
    val helperPort = helper?.first
    return CodeBoxPairing.pair(
        // The lookup above had its time: one search is enough after it.
        withinMs = if (loopback) DISCOVERY_MS else 0,
        everyMs = LOOPBACK_RETRY_MS,
        find = {
            announced.also { announced = null }
                ?: LoopbackAdb.codeBoxPort(LoopbackAdb.openPorts().filter { it != helperPort })
        },
        isOpen = { LoopbackAdb.what(it) == LoopbackAdb.Listener.CodeBox },
        attempt = { port -> pairOnPort(port, code) },
    )
}

/** One pairing attempt, on a connection of its own; null once paired, or what went wrong. */
private fun Elevated.pairOnPort(port: Int, code: String): Throwable? = runCatching {
    LoopbackAdb.limited(port, PAIR_MS) { Connection(context).pair(LoopbackAdb.HOST, it, code) }
}.exceptionOrNull()?.also { Log.i(TAG, "no pairing on port $port", it) }

/** The port a wireless debugging service is announced on, if it shows up soon. */
private suspend fun Elevated.discover(service: String): Int? {
    val found = CompletableDeferred<Int>()
    val mdns = AdbMdns(context, service) { _: InetAddress?, port: Int -> if (port > 0) found.complete(port) }
    mdns.start()
    return try {
        withTimeoutOrNull(DISCOVERY_MS) { found.await() }
    } finally {
        mdns.stop()
    }
}

internal fun Elevated.connection(): Connection = adb ?: Connection(context).also { adb = it }

/**
 * Wireless debugging back on, when G7 Link may (granted at the first start).
 * It stays on while the helper runs: the helper is a shell of adbd's, which
 * ends it when Wireless debugging goes off.
 */
internal suspend fun Elevated.turnOnWirelessDebugging() {
    if (context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) != PackageManager.PERMISSION_GRANTED) return
    if (wirelessDebuggingAnswers()) return
    if (!DebuggingSettings.write(context, DebuggingSettings.Setting.Wireless, true)) return
    prefs().edit { putBoolean(TURNED_ON, true) }
    if (DebuggingSettings.hidden) awaitAdbdPort() else delay(1500) // adbd announces itself.
}

/** Wireless debugging off again, if G7 Link turned it on (one the user turned on stays on). */
internal fun Elevated.turnOffWirelessDebugging() {
    if (!prefs().getBoolean(TURNED_ON, false)) return
    if (context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) != PackageManager.PERMISSION_GRANTED) return
    // Without looking first: Android 17 says it's off when it isn't.
    if (DebuggingSettings.write(context, DebuggingSettings.Setting.Wireless, false)) {
        prefs().edit { putBoolean(TURNED_ON, false) }
    }
}

/**
 * The port this phone's Wireless debugging listens on, or null when it's
 * off, the phone isn't on Wi-Fi, or the port can't be found.
 */
internal suspend fun Elevated.wirelessDebuggingPort(): Int? {
    if (!onWifi() || (!DebuggingSettings.hidden && !wirelessDebuggingOn())) return null
    return runCatching {
        if (LoopbackAdb.preferred()) {
            LoopbackAdb.connectPort(LoopbackAdb.openPorts())
        } else {
            discover(AdbMdns.SERVICE_TYPE_TLS_CONNECT)
        }
    }.getOrNull()
}

/** How long adbd may take to listen once Wireless debugging is on, how often to look, and how long it takes to stop. */
private const val ADBD_START_MS = 3_000L
private const val ADBD_LOOK_MS = 300L
private const val ADBD_STOP_MS = 1_000L
private const val DISCOVERY_MS = 10_000L
private const val LOOPBACK_RETRY_MS = 700L
private const val LOOPBACK_RETRY_MAX_MS = 3_000L
private const val PAIR_MS = 6_000L
private const val CONNECT_MS = 10_000L
