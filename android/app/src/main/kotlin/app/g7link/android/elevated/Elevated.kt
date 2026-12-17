// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.provider.Settings
import android.util.Log
import android.view.KeyEvent
import android.view.WindowManager
import androidx.core.content.edit
import app.g7link.android.banking.BankingPause
import app.g7link.android.calls.CallCompanion
import app.g7link.android.notifications.NotificationListener
import app.g7link.core.MirrorInputEvent
import app.g7link.core.TouchPhase
import io.github.muntashirakon.adb.AbsAdbConnectionManager
import io.github.muntashirakon.adb.AdbPairingRequiredException
import io.github.muntashirakon.adb.AdbStream
import io.github.muntashirakon.adb.android.AdbMdns
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.OutputStreamWriter
import java.io.Writer
import java.net.InetAddress
import java.security.SecureRandom

/**
 * The Elevated level (docs/PLAN.md §4.6) through the phone's own wireless
 * debugging, with nothing else to install: the user pairs G7 Link once
 * with a pairing code, and from then on G7 Link connects to the phone's
 * debugging service and runs [InputServer] with the shell's permissions,
 * for real touch and keys on the mirrored screen.
 *
 * Wireless debugging turns itself off on a reboot or a new Wi-Fi network;
 * after the first pairing G7 Link may turn it back on itself
 * (WRITE_SECURE_SETTINGS, which it grants itself through the shell), but
 * only on a Wi-Fi network the user trusts ([TrustedNetworks]).
 */
object Elevated {
    sealed interface State {
        /** Never set up. */
        data object NotSetUp : State
        /** Set up, but wireless debugging is off (or the phone isn't on Wi-Fi). */
        data object Waiting : State
        data object Starting : State
        data object Running : State
        /** Pairing or starting failed. */
        data class Failed(val reason: Reason) : State
        /** Set up with Wireless debugging, on a Wi-Fi network the user doesn't trust with it. */
        data class Paused(val network: WifiNetwork) : State
    }

    enum class Reason { WrongCode, NoPairingDialog, NotPaired, RootDenied, ShizukuNotRunning, ShizukuDenied, ShizukuRoot, Other }

    private const val TAG = "Elevated"
    private const val LOG_TIMEOUT_MS = 10_000
    private const val PREFS = "elevated"
    private const val PAIRED = "paired"
    /**
     * A PC's adb started it over Wi-Fi, so it's set up that way: G7 Link keeps
     * Wireless debugging on for that PC on trusted networks, as it does for itself.
     */
    private const val THROUGH_PC = "pc_over_wifi"
    /** Set up through root (the user chose Use root) rather than Wireless debugging. */
    private const val ROOT = "root"
    /** Set up through Shizuku (the user chose Use Shizuku), see [ShizukuElevated]. */
    private const val SHIZUKU = "shizuku"
    /** The shell user, which the helper runs as however it's started. */
    private const val SHELL_UID = "2000"
    /** The version [compileIfUpdated] last asked Android to compile. */
    private const val COMPILED_VERSION = "compiled_version"
    /** For the helper to start giving a copied picture's bytes, and between them. */
    private const val COPIED_IMAGE_TIMEOUT_MS = 10_000
    /** How long after the helper starts the compile waits, so Android has recorded which code starting up uses. */
    private const val COMPILE_AFTER_MS = 2 * 60_000L
    /** G7 Link turned Wireless debugging on (not the user), so it may turn it off again. */
    private const val TURNED_ON = "turned_on_wireless_debugging"
    /** The notification saying Elevated is paused on a network was shown (once). */
    private const val PAUSED_NOTICE = "paused_notice_shown"

    private val _state = MutableStateFlow<State>(State.NotSetUp)
    val state: StateFlow<State> = _state.asStateFlow()

    private lateinit var context: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Mutex()
    private var adb: Connection? = null
    private var shell: AdbStream? = null
    private var rootProcess: Process? = null
    @Volatile private var input: Writer? = null
    private var socket: java.net.Socket? = null
    /** Where the helper listens, and the token it wants, while it runs. */
    @Volatile private var helper: Pair<Int, String>? = null
    @Volatile private var screenOffRequested = false

    /** True when the running helper was started through root (`su`), not Wireless debugging. */
    @Volatile var rootActive: Boolean = false
        private set

    /** True when the running helper was started through Shizuku. */
    @Volatile var shizukuActive: Boolean = false
        private set

    val running: Boolean get() = input != null

    /** Running through adb (Wireless debugging or a PC's), which Android lets in for a while only. */
    val runsThroughAdb: Boolean get() = running && !rootActive && !shizukuActive

    private val rootAvailableCached: Boolean by lazy {
        val paths = arrayOf(
            "/system/bin/su",
            "/system/xbin/su",
            "/sbin/su",
            "/debug_ramdisk/su",
            "/data/adb/ksu/bin/su",
            "/data/adb/ap/bin/su",
        )
        paths.any { runCatching { java.io.File(it).exists() }.getOrDefault(false) }
    }

    /**
     * Whether a `su` binary (Magisk, KernelSU, APatch) is on the phone, so
     * Elevated may offer root as a way to start. Only looks for the file:
     * nothing asks for root until the user picks it.
     */
    fun isRootAvailable(): Boolean = rootAvailableCached

    /** Whether the user set Elevated up through root. */
    private fun usesRoot() = isRootAvailable() && prefs().getBoolean(ROOT, false)

    /** Whether the user set Elevated up through Shizuku. */
    fun usesShizuku(): Boolean = prefs().getBoolean(SHIZUKU, false)

    /** Set up one way or another, so it should start whenever it can. */
    private fun isSetUp() = paired() || throughPc() || usesRoot() || usesShizuku()

    private fun prefs() = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** The user picked Wireless debugging: root and Shizuku are no longer tried first. */
    fun useWirelessDebugging() {
        prefs().edit {
            putBoolean(ROOT, false)
            putBoolean(SHIZUKU, false)
        }
    }

    /**
     * Sets Elevated up through root, as the user asked (instead of pairing
     * Wireless debugging). The root manager asks once; after that Elevated
     * starts by itself, also after a restart and away from Wi-Fi. The helper
     * still runs as the shell user, with the same permissions either way.
     */
    suspend fun setUpWithRoot(): Boolean = withContext(Dispatchers.IO) {
        if (!isRootAvailable()) return@withContext false
        val started = lock.withLock {
            if (running) return@withLock true
            _state.value = State.Starting
            tryStartWithRootLocked()
        }
        prefs().edit {
            putBoolean(ROOT, started)
            if (started) putBoolean(SHIZUKU, false)
        }
        if (started) {
            cancelRetry()
        } else {
            _state.value = State.Failed(Reason.RootDenied)
        }
        started
    }

    /**
     * Sets Elevated up through Shizuku, as the user asked: Shizuku asks once
     * whether G7 Link may use it, and from then on Elevated starts through
     * it whenever Shizuku runs. The helper runs as the shell user, as through
     * Wireless debugging; a Shizuku running as root isn't used.
     */
    suspend fun setUpWithShizuku(): Boolean = withContext(Dispatchers.IO) {
        ShizukuElevated.requestPermission()?.let { problem ->
            _state.value = State.Failed(reasonFor(problem))
            return@withContext false
        }
        prefs().edit {
            putBoolean(SHIZUKU, true)
            putBoolean(ROOT, false)
        }
        held = false
        val started = lock.withLock {
            if (running && !shizukuActive) stopLocked()
            if (running) return@withLock true
            _state.value = State.Starting
            tryStartWithShizukuLocked()
        }
        if (started) cancelRetry()
        started
    }

    fun init(context: Context) {
        this.context = context.applicationContext
        AdbExpiry.init(context)
        watchDebugging()
        // Shizuku's service comes after the app on a boot, and again whenever
        // it's restarted: start then, if Elevated goes through it.
        runCatching {
            ShizukuElevated.watch {
                if (usesShizuku() && !held && !running && !BankingPause.isPaused(context)) scope.launch { start() }
            }
        }.onFailure { Log.i(TAG, "can't watch for Shizuku", it) }
        scope.launch(Dispatchers.IO) {
            if (isSetUp()) {
                _state.value = State.Waiting
                start()
            }
        }
    }

    // ---- Staying in sync ----
    //
    // Wireless debugging turns itself off when Wi-Fi drops or changes, and
    // comes back (G7 Link turns it on, or the user does) a moment after
    // the new network is up. A single attempt on the network change is
    // usually too early, so Elevated retries with a backoff while the phone
    // is on Wi-Fi, and starts right away when wireless debugging turns on.

    private var retryJob: Job? = null
    @Volatile private var retryAttempt = 0

    /**
     * Stopped on purpose (the connection service was turned off): retries and
     * network changes leave it stopped until something calls [start] again.
     */
    @Volatile private var held = false

    /** The network changed: try now, and keep trying from a short delay (or pause on one not trusted). */
    fun onNetworkChanged() {
        if (held) return
        retryAttempt = 0
        scope.launch { if (running) pauseIfUntrusted() else start() }
    }

    /** The user opened G7 Link: what waits for its next try, perhaps minutes away, tries now. */
    fun onAppOpened() {
        if (!running && retryJob != null) onNetworkChanged()
    }

    /** Whether Wireless debugging is on in Developer options, as far as G7 Link knows ([DebuggingSettings]). */
    fun wirelessDebuggingOn(): Boolean = DebuggingSettings.isOn(context, DebuggingSettings.Setting.Wireless) == true

    /**
     * Whether Wireless debugging is on now. Android 17 doesn't tell apps, so
     * there it's whether adbd listens for it on this phone.
     */
    private suspend fun wirelessDebuggingAnswers(): Boolean =
        if (DebuggingSettings.hidden) adbdPort() != null else wirelessDebuggingOn()

    /** The port adbd listens on for Wireless debugging, looked for on this phone. */
    private suspend fun adbdPort(): Int? =
        runCatching { LoopbackAdb.connectPort(LoopbackAdb.openPorts()) }.getOrNull()

    /** [adbdPort], waited for after Wireless debugging was turned on. */
    private suspend fun awaitAdbdPort(): Int? = withTimeoutOrNull(ADBD_START_MS) {
        var port = adbdPort()
        while (port == null) {
            delay(ADBD_LOOK_MS)
            port = adbdPort()
        }
        port
    }

    /** Whether the user set Elevated up by pairing Wireless debugging, with G7 Link or a PC (trusted networks apply). */
    fun pairedWithWirelessDebugging(): Boolean = paired() || throughPc()

    /** Trusts the Wi-Fi network the phone is on, and starts there. */
    fun trustCurrentNetwork() {
        val network = TrustedNetworks.current(context)?.takeIf { it.identifiable } ?: return
        TrustedNetworks.trust(context, network)
        NetworkPausedNotification.dismiss(context)
        onNetworkChanged()
    }

    /** Stops trusting [network]; Elevated pauses if the phone is on it. */
    fun untrust(network: WifiNetwork) {
        TrustedNetworks.remove(context, network)
        scope.launch { pauseIfUntrusted() }
    }

    /**
     * Stops a helper started through this phone's Wireless debugging when the
     * phone is on a Wi-Fi network the user doesn't trust, and turns Wireless
     * debugging off if G7 Link turned it on. Root, Shizuku and a PC's adb
     * don't go through it, and carry on.
     */
    private suspend fun pauseIfUntrusted() = lock.withLock {
        if (shell == null) return@withLock
        val network = TrustedNetworks.current(context)?.takeIf { it.identifiable } ?: return@withLock
        if (TrustedNetworks.isTrusted(context, network)) return@withLock
        Log.i(TAG, "paused: this Wi-Fi network isn't trusted")
        stopLocked()
        turnOffWirelessDebugging()
        _state.value = State.Paused(network)
    }

    private fun watchDebugging() = DebuggingSettings.watch(context) { setting, ours ->
        input?.let { send(it, DebuggingSettings.REQUEST) }
        if (setting == DebuggingSettings.Setting.Wireless) onWirelessDebuggingChanged(ours)
    }

    private var wirelessChange: Job? = null

    /** Wireless debugging was turned on or off, by G7 Link if [ours]. */
    private fun onWirelessDebuggingChanged(ours: Boolean) {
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

    /** Tries again later, while it can still work: set up, not running, on Wi-Fi (or through root or Shizuku). */
    private fun scheduleRetry() {
        if (held || !isSetUp() || running || BankingPause.isPaused(context)) {
            Log.i(TAG, "not trying again: held $held, set up ${isSetUp()}, running $running, paused ${BankingPause.isPaused(context)}")
            return
        }
        val withoutWifi = usesRoot() || (usesShizuku() && ShizukuElevated.allowed())
        if (!withoutWifi && !onWifi()) {
            Log.i(TAG, "not trying again until there's Wi-Fi")
            return
        }
        val wait = RETRY_MS[retryAttempt.coerceAtMost(RETRY_MS.lastIndex)]
        retryAttempt++
        retryJob?.cancel()
        retryJob = scope.launch {
            delay(wait)
            // So the attempt can schedule the next one without cancelling itself.
            retryJob = null
            if (!held) start()
        }
    }

    private fun cancelRetry() {
        retryJob?.cancel()
        retryJob = null
        retryAttempt = 0
    }

    private fun onWifi(): Boolean = runCatching {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        connectivity.getNetworkCapabilities(connectivity.activeNetwork)
            ?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
    }.getOrDefault(false)

    /** Drops the connection to adbd; the next start makes a fresh one. */
    private fun discardConnection() {
        runCatching { adb?.close() }
        adb = null
    }

    private fun paired() = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(PAIRED, false)

    /** Whether it starts through a PC's adb over Wi-Fi, since this phone isn't paired with itself. */
    private fun throughPc() = !paired() && prefs().getBoolean(THROUGH_PC, false)

    /** The phone's own adbd, as G7 Link. */
    private class Connection(context: Context) : AbsAdbConnectionManager() {
        private val key = AdbKey.load(context.noBackupFilesDir.resolve("adb"))

        init {
            setApi(Build.VERSION.SDK_INT)
            setHostAddress("127.0.0.1")
        }

        override fun getPrivateKey() = key.privateKey
        override fun getCertificate() = key.certificate
        override fun getDeviceName() = "G7Link"
    }

    // ---- Pairing ----

    /**
     * Pairs with the code wireless debugging shows ("Pair device with
     * pairing code"; that box must still be open), then starts.
     */
    suspend fun pair(code: String): Boolean = withContext(Dispatchers.IO) {
        lock.withLock {
            _state.value = State.Starting
            val outcome = pairWithCodeBox(code)
            Log.i(TAG, "pairing with Wireless debugging: $outcome")
            val problem = when (outcome) {
                CodeBoxPairing.Outcome.Paired -> null
                CodeBoxPairing.Outcome.WrongCode -> Reason.WrongCode
                CodeBoxPairing.Outcome.NoCodeBox -> Reason.NoPairingDialog
                CodeBoxPairing.Outcome.Failed -> Reason.Other
            }
            if (problem != null) {
                _state.value = State.Failed(problem)
                return@withContext false
            }
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit { putBoolean(PAIRED, true) }
            // Paired here, with Wireless debugging the user just turned on: this network is theirs.
            TrustedNetworks.current(context)?.takeIf { it.identifiable }?.let { TrustedNetworks.trust(context, it) }
        }
        start()
    }

    /** The port [connectOverLoopback] took for Wireless debugging last. */
    private var loopbackPort: Int? = null

    /**
     * Connects to wireless debugging found on 127.0.0.1 (Android 17 and later,
     * see [LoopbackAdb], and earlier when mDNS finds nothing), waiting a moment
     * for it to start listening.
     */
    private suspend fun connectOverLoopback(adb: Connection): Boolean {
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
    private suspend fun connectFoundOrLoopback(adb: Connection): Boolean =
        LoopbackAdb.foundOrLoopback(
            found = { adb.connectTls(context, CONNECT_MS) },
            loopback = { connectOverLoopback(adb) },
            onMissed = { Log.i(TAG, "wireless debugging wasn't found on the network; trying this phone directly", it) },
        )

    /**
     * Pairs with the code box open on the screen: the one this phone
     * announces, or (always, from Android 17) the one found on 127.0.0.1.
     */
    private suspend fun pairWithCodeBox(typed: String): CodeBoxPairing.Outcome {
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
    private fun pairOnPort(port: Int, code: String): Throwable? = runCatching {
        LoopbackAdb.limited(port, PAIR_MS) { Connection(context).pair(LoopbackAdb.HOST, it, code) }
    }.exceptionOrNull()?.also { Log.i(TAG, "no pairing on port $port", it) }

    /** The port a wireless debugging service is announced on, if it shows up soon. */
    private suspend fun discover(service: String): Int? {
        val found = CompletableDeferred<Int>()
        val mdns = AdbMdns(context, service) { _: InetAddress?, port: Int -> if (port > 0) found.complete(port) }
        mdns.start()
        return try {
            withTimeoutOrNull(DISCOVERY_MS) { found.await() }
        } finally {
            mdns.stop()
        }
    }

    private fun connection(): Connection = adb ?: Connection(context).also { adb = it }

    // ---- Starting ----

    /** Connects and starts the input helper (when set up; again after it stopped). */
    suspend fun start(): Boolean = withContext(Dispatchers.IO) {
        held = false
        // Paused for a banking app: debugging stays off until it's over
        // (BankingPause starts Elevated again then).
        if (BankingPause.isPaused(context)) {
            Log.i(TAG, "not starting: paused for a banking app")
            if (!running) _state.value = State.Waiting
            return@withContext false
        }
        val started = lock.withLock {
            if (running) return@withLock true
            _state.value = State.Starting
            if (usesRoot() && tryStartWithRootLocked()) {
                return@withLock true
            }
            if (usesShizuku() && tryStartWithShizukuLocked()) {
                return@withLock true
            }
            if (!paired()) {
                // No wireless debugging set up: a PC this phone is plugged into can start it.
                if (startOverUsbLocked()) return@withLock true
                Log.i(TAG, "not starting: not paired with this phone's Wireless debugging, and no PC started it")
                // Through Shizuku, the state says why it didn't start, or that it waits for Shizuku.
                if (!usesShizuku()) _state.value = if (throughPc()) State.Waiting else State.NotSetUp
                return@withLock false
            }
            // Wireless debugging only on a Wi-Fi network the user trusts.
            val network = TrustedNetworks.current(context)
            if (network == null || !network.identifiable) {
                // Off Wi-Fi, or its router isn't known yet: a cable still works.
                if (startOverUsbLocked()) return@withLock true
                Log.i(TAG, "not starting: not on a Wi-Fi network with a known router")
                _state.value = State.Waiting
                return@withLock false
            }
            if (!TrustedNetworks.isTrusted(context, network)) {
                turnOffWirelessDebugging()
                if (startOverUsbLocked()) return@withLock true
                Log.i(TAG, "not starting: this Wi-Fi network isn't trusted")
                _state.value = State.Paused(network)
                if (!prefs().getBoolean(PAUSED_NOTICE, false) && NetworkPausedNotification.show(context, network)) {
                    prefs().edit { putBoolean(PAUSED_NOTICE, true) }
                }
                return@withLock false
            }
            turnOnWirelessDebugging()
            // A connection from before is stale once the helper stopped
            // (wireless debugging went off with the old network): start fresh.
            discardConnection()
            val adb = connection()
            val connected = try {
                if (LoopbackAdb.preferred()) connectOverLoopback(adb) else connectFoundOrLoopback(adb)
            } catch (e: AdbPairingRequiredException) {
                Log.w(TAG, "not starting: this phone's Wireless debugging no longer knows G7 Link")
                // adbd forgot us (the user revoked the authorizations).
                context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit { putBoolean(PAIRED, false) }
                // It may still know a PC.
                if (startOverUsbLocked()) return@withLock true
                _state.value = State.Failed(Reason.NotPaired)
                return@withLock false
            } catch (e: Exception) {
                Log.i(TAG, "wireless debugging isn't reachable", e)
                false
            }
            if (!connected) {
                discardConnection()
                if (startOverUsbLocked()) return@withLock true
                Log.i(TAG, "not starting: couldn't reach this phone's Wireless debugging, and no PC started it")
                _state.value = State.Waiting
                return@withLock false
            }
            runCatching { launch(adb) }.onFailure {
                Log.w(TAG, "the input helper didn't start", it)
                // Perhaps not Wireless debugging at all: the next attempt tries any other port first.
                loopbackPort?.let(LoopbackAdb::doubt)
                stopLocked()
                discardConnection()
                _state.value = State.Failed(Reason.Other)
            }.isSuccess
        }
        when {
            started -> cancelRetry()
            _state.value.let { it == State.Waiting || it == State.Failed(Reason.Other) } -> scheduleRetry()
        }
        started
    }

    /**
     * Starts [InputServer] through `su` (Magisk, KernelSU, APatch), without
     * Wireless debugging. It runs as the shell user, as through Wireless
     * debugging: root only starts it. A root manager that can't switch to
     * that user fails here rather than run the helper as root.
     */
    private fun tryStartWithRootLocked(): Boolean {
        if (!isRootAvailable()) return false
        val uid = asShell("id -u")?.trim()
        if (uid != SHELL_UID) {
            Log.i(TAG, "root can't start the helper as the shell user (got ${uid ?: "nothing"})")
            return false
        }
        grants().forEach { asShell(it) }
        return runCatching {
            val token = ByteArray(24).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
            val apk = context.applicationInfo.sourceDir
            val cmd = "CLASSPATH=$apk app_process /system/bin ${InputServer::class.java.name} $token"
            val proc = ProcessBuilder("su", SHELL_UID, "-c", cmd).start()
            rootProcess = proc
            val output = proc.inputStream.bufferedReader()
            val first = output.readLine().orEmpty()
            val port = first.removePrefix("ready ").toIntOrNull()
            check(first.startsWith("ready ") && port != null) {
                "root helper said ${first.ifEmpty { "nothing" }}"
            }
            rootActive = true
            connectSocketLocked(port, token)
            Thread {
                runCatching { output.lineSequence().forEach { line -> Log.d(TAG, "root-helper: $line") } }
                if (rootProcess === proc) {
                    input = null
                    rootActive = false
                    runCatching { socket?.close() }
                    if (_state.value == State.Running) _state.value = State.Waiting
                    onChange()
                    scheduleRetry()
                }
            }.start()
            true
        }.onFailure {
            Log.i(TAG, "the helper didn't start through root", it)
            runCatching { rootProcess?.destroyForcibly() }
            rootProcess = null
            rootActive = false
        }.getOrDefault(false)
    }

    /**
     * Starts [InputServer] through Shizuku ([ShizukuElevated]). Leaves the
     * state saying why when it can't: Shizuku not running (it waits for it),
     * not allowed, or running as root.
     */
    private suspend fun tryStartWithShizukuLocked(): Boolean {
        val token = ByteArray(24).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        val port = ShizukuElevated.startHelper(context, grants(), token).getOrElse { e ->
            val problem = (e as? ShizukuElevated.ShizukuProblem)?.problem
            if (problem == null) Log.i(TAG, "the helper didn't start through Shizuku", e)
            _state.value = when (problem) {
                ShizukuElevated.Problem.NotRunning -> State.Waiting
                null -> State.Failed(Reason.Other)
                else -> State.Failed(reasonFor(problem))
            }
            return false
        }
        return runCatching {
            shizukuActive = true
            connectSocketLocked(port, token)
            Log.i(TAG, "started through Shizuku")
            true
        }.getOrElse {
            Log.w(TAG, "the helper started through Shizuku didn't answer", it)
            shizukuActive = false
            ShizukuElevated.stop()
            _state.value = State.Failed(Reason.Other)
            false
        }
    }

    private fun reasonFor(problem: ShizukuElevated.Problem) = when (problem) {
        ShizukuElevated.Problem.NotRunning -> Reason.ShizukuNotRunning
        ShizukuElevated.Problem.Denied -> Reason.ShizukuDenied
        ShizukuElevated.Problem.Root -> Reason.ShizukuRoot
    }

    /** Runs [command] as the shell user through `su`; its output, or null if it didn't run. */
    private fun asShell(command: String): String? = runCatching {
        val process = ProcessBuilder("su", SHELL_UID, "-c", command).redirectErrorStream(true).start()
        if (!process.waitFor(SU_WAIT_S, java.util.concurrent.TimeUnit.SECONDS)) {
            process.destroyForcibly()
            return null
        }
        process.inputStream.bufferedReader().readText().takeIf { process.exitValue() == 0 }
    }.getOrNull()

    /**
     * Wireless debugging back on, when G7 Link may (granted at the first start).
     * It stays on while the helper runs: the helper is a shell of adbd's, which
     * ends it when Wireless debugging goes off.
     */
    private suspend fun turnOnWirelessDebugging() {
        if (context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) != PackageManager.PERMISSION_GRANTED) return
        if (wirelessDebuggingAnswers()) return
        if (!DebuggingSettings.write(context, DebuggingSettings.Setting.Wireless, true)) return
        prefs().edit { putBoolean(TURNED_ON, true) }
        if (DebuggingSettings.hidden) awaitAdbdPort() else delay(1500) // adbd announces itself.
    }

    /** Wireless debugging off again, if G7 Link turned it on (one the user turned on stays on). */
    private fun turnOffWirelessDebugging() {
        if (!prefs().getBoolean(TURNED_ON, false)) return
        if (context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) != PackageManager.PERMISSION_GRANTED) return
        // Without looking first: Android 17 says it's off when it isn't.
        if (DebuggingSettings.write(context, DebuggingSettings.Setting.Wireless, false)) {
            prefs().edit { putBoolean(TURNED_ON, false) }
        }
    }

    /** What the shell grants G7 Link once, before the helper starts (however it starts). */
    private fun grants(): List<String> = buildList {
        val pkg = context.packageName
        // Turning wireless debugging back on later is G7 Link's to do.
        if (context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) != PackageManager.PERMISSION_GRANTED) {
            add("pm grant $pkg ${Manifest.permission.WRITE_SECURE_SETTINGS}")
        }
        // Lets Telecom bind the calling companion: mute, speaker, hold and
        // the keypad from a PC.
        if (!CallCompanion.allowed(context) && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            add("appops set $pkg ${CallCompanion.OP_NAME} allow")
        }
        // Lets the notification listener read one-time codes in notifications
        // Android 15+ marks sensitive, and refreshes the listener registration
        // so NotificationManagerService updates its trusted-listener UID set.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            if (!NotificationListener.canReadSensitive(context)) {
                add("appops set $pkg ${NotificationListener.OP_SENSITIVE_NAME} allow")
            }
            if (NotificationListener.hasAccess(context)) {
                add("cmd notification allow_listener $pkg/${NotificationListener::class.java.name}")
            }
        }
        // Lets PCs toggle Do Not Disturb / silent mode and screen brightness without extra prompts.
        if (context.getSystemService(android.app.NotificationManager::class.java)?.isNotificationPolicyAccessGranted == false) {
            add("cmd notification allow_dnd $pkg")
        }
        if (!Settings.System.canWrite(context)) {
            add("appops set $pkg WRITE_SETTINGS allow")
        }
        // Pause for banking apps sees which app is in front; only for those using it.
        if (BankingPause.apps(context).isNotEmpty() && !BankingPause.hasUsageAccess(context)) {
            add("appops set $pkg GET_USAGE_STATS allow")
        }
    }

    private fun launch(adb: Connection) {
        grants().forEach { run(adb, it) }
        val token = ByteArray(24).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        val apk = context.applicationInfo.sourceDir
        val command = "CLASSPATH=$apk app_process /system/bin ${InputServer::class.java.name} $token"
        val stream = adb.openStream("shell:$command")
        shell = stream
        // The helper says "ready <port>" once it listens on loopback.
        val output = stream.openInputStream().bufferedReader()
        val first = output.readLine().orEmpty()
        val port = first.removePrefix("ready ").toIntOrNull()
        check(first.startsWith("ready ") && port != null) { "the helper said ${first.ifEmpty { "nothing" }}" }
        connectSocketLocked(port, token)
        // Watches the helper: when its shell ends, Elevated stops.
        Thread {
            runCatching { output.lineSequence().forEach { line -> Log.d(TAG, "helper: $line") } }
            if (shell === stream) {
                input = null
                helper = null
                runCatching { socket?.close() }
                if (_state.value == State.Running) _state.value = if (isSetUp()) State.Waiting else State.NotSetUp
                onChange()
                scheduleRetry()
            }
        }.start()
    }

    /** Connects to the helper on [port], once it proved it runs as the shell ([HelperProof]). */
    private fun connectSocketLocked(port: Int, token: String) {
        check(HelperProof.await(port, token, PROOF_MS)) { "what listens on port $port didn't prove it is the helper" }
        helper = port to token
        val local = java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).apply { tcpNoDelay = true }
        socket = local
        val writer = OutputStreamWriter(local.outputStream, Charsets.UTF_8)
        writer.write("$token\nH\n${DebuggingSettings.REQUEST}\n")
        writer.flush()
        input = writer
        _state.value = State.Running
        if (screenOffRequested) send(writer, "P 0")
        compileIfUpdated()
        if (runsThroughAdb) AdbExpiry.onStarted()
        Thread {
            runCatching {
                local.inputStream.bufferedReader().lineSequence().forEach { line ->
                    if (line == "BLOCKED") onInputBlocked()
                    if (line == "CLIPIMG") onImageCopied()
                    DebuggingSettings.keep(context, line)
                    if (line.startsWith("CLIP\t")) {
                        val parts = line.split('\t')
                        val b64Text = parts.getOrNull(1).orEmpty()
                        val b64Html = parts.getOrNull(2).orEmpty()
                        val text = runCatching {
                            String(android.util.Base64.decode(b64Text, android.util.Base64.DEFAULT), Charsets.UTF_8)
                        }.getOrDefault("")
                        val html = if (b64Html.isNotEmpty()) {
                            runCatching {
                                String(android.util.Base64.decode(b64Html, android.util.Base64.DEFAULT), Charsets.UTF_8)
                            }.getOrNull()?.takeIf(String::isNotBlank)
                        } else {
                            null
                        }
                        if (text.isNotBlank()) {
                            if (parts.getOrNull(3) == "1") onSensitiveCopied(text) else onClipboardChanged(text, html)
                        }
                    }
                }
            }
            if (socket === local) {
                input = null
                helper = null
                shizukuActive = false
                runCatching { local.close() }
                if (_state.value == State.Running) _state.value = if (isSetUp()) State.Waiting else State.NotSetUp
                onChange()
                scheduleRetry()
            }
        }.start()
        onChange()
    }

    private var compileJob: Job? = null

    /**
     * A sideloaded app starts slowly after each install or update, about twice
     * as slowly, until Android compiles it during idle maintenance, often days
     * later. With the helper running, ask for that compile now, once per version.
     */
    private fun compileIfUpdated() {
        val version = app.g7link.android.BuildConfig.VERSION_CODE
        if (app.g7link.android.BuildConfig.DEBUG || compileJob?.isActive == true) return
        if (prefs().getInt(COMPILED_VERSION, -1) == version) return
        compileJob = scope.launch {
            delay(COMPILE_AFTER_MS)
            if (runCommand(COMPILE_APP_COMMAND)) prefs().edit { putInt(COMPILED_VERSION, version) }
        }
    }

    /** Whether [uid] is the shell (or root), which no app can run as. */
    internal fun isShell(uid: Int): Boolean =
        uid == android.os.Process.SHELL_UID || uid == android.os.Process.ROOT_UID

    /** Attaches to an [InputServer] started directly from `adb shell`. */
    suspend fun attachFromShell(appContext: Context, port: Int, token: String): Boolean = withContext(Dispatchers.IO) {
        if (port !in 1..65535 || !ShizukuShellRules.isToken(token)) return@withContext false
        if (!::context.isInitialized) init(appContext)
        lock.withLock {
            if (running) return@withLock true
            runCatching { socket?.close() }
            runCatching { connectSocketLocked(port, token) }.onFailure {
                Log.w(TAG, "couldn't attach to shell helper", it)
            }.isSuccess
        }
    }

    /** Receives the loopback port and token from an [InputServer] started via `adb shell`. */
    class AttachReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // Android 14+ may say who sent this. Where it doesn't, the helper's proof decides.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                if (sentFromUid != android.os.Process.INVALID_UID && !isShell(sentFromUid)) return
            }
            val port = intent.getIntExtra("port", 0)
            val token = intent.getStringExtra("token").orEmpty()
            if (port !in 1..65535 || !ShizukuShellRules.isToken(token)) return
            val pending = goAsync()
            val app = context.applicationContext
            scope.launch {
                try {
                    attachFromShell(app, port, token)
                } finally {
                    pending.finish()
                }
            }
        }
    }

    /** Runs a shell command to its end; returns what it printed. */
    private fun run(adb: Connection, command: String): String {
        val out = java.io.ByteArrayOutputStream()
        adb.openStream("shell:$command").use { stream ->
            val input = stream.openInputStream()
            val buffer = ByteArray(4096)
            // The library reports the end of a command's output as "Stream closed".
            try {
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    out.write(buffer, 0, n)
                }
            } catch (_: java.io.IOException) {
            }
        }
        return out.toString(Charsets.UTF_8.name())
    }

    /**
     * Starts through a PC this phone is plugged into with USB debugging allowed
     * (`docs/protocol/elevated-usb.md`), when Elevated isn't running. Called when
     * a PC connects, so plugging in is enough, and when its user asks to try again.
     */
    suspend fun startOverUsb(): Boolean = withContext(Dispatchers.IO) {
        if (held || running || BankingPause.isPaused(context)) return@withContext running
        lock.withLock { running || startOverUsbLocked() }
    }

    /**
     * Asks a PC to run the grants and start the helper through its adb, then
     * connects to it: the PC this phone is plugged into, or, without a cable,
     * one this phone's Wireless debugging has paired (it is told the port,
     * which changes each time Wireless debugging turns on). The helper runs
     * until the cable comes out or the network goes (its socket then closes,
     * see [connectSocketLocked]).
     */
    private suspend fun startOverUsbLocked(): Boolean {
        val app = context.applicationContext as? app.g7link.android.G7LinkApplication ?: return false
        val pcs = app.core.state.value.devices.filter { it.online }
        if (pcs.isEmpty()) return false
        // That PC's way in: it went off when the phone last left this network.
        if (throughPc() && TrustedNetworks.current(context)?.let { TrustedNetworks.isTrusted(context, it) } == true) {
            turnOnWirelessDebugging()
        }
        val token = ByteArray(24).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        val apk = context.applicationInfo.sourceDir
        // Found first: without it a PC searches all of the phone's ports.
        val wireless = wirelessDebuggingPort()
        val port = app.core.elevatedUsbStart(apk, token, grants(), wireless) ?: return false
        return runCatching {
            connectSocketLocked(port, token)
            Log.i(TAG, "started through a PC's adb")
            if (wireless != null) keepRememberingPc()
            cancelRetry()
            true
        }.getOrElse {
            Log.w(TAG, "the helper a PC started didn't answer", it)
            false
        }
    }

    /**
     * Whether a PC that started the helper with Wireless debugging on did so
     * over Wi-Fi: none of the PCs ([links]) has a cable, which it would have used.
     */
    internal fun isOverWifi(links: List<app.g7link.core.Link>): Boolean =
        links.none { it is app.g7link.core.Link.Online && it.usb }

    private var rememberJob: Job? = null

    /**
     * [rememberPc], now or a little later: right after the app starts, the
     * network or the PC's link may not be known yet. Only while that helper
     * runs, which ends with the network it was started over.
     */
    private fun keepRememberingPc() {
        rememberJob?.cancel()
        rememberJob = scope.launch { keepTrying(REMEMBER_MS, goOn = { running }, attempt = ::rememberPc) }
    }

    /** Makes an [attempt] after each of [waits], until one works or it shouldn't [goOn]; whether one worked. */
    internal suspend fun keepTrying(waits: LongArray, goOn: () -> Boolean, attempt: () -> Boolean): Boolean {
        for (wait in waits) {
            delay(wait)
            if (!goOn()) return false
            if (attempt()) return true
        }
        return false
    }

    /**
     * A PC started the helper through Wireless debugging, which the user turned
     * on and let that PC into: Elevated is set up, and this network is theirs.
     * False when that can't be told yet.
     */
    private fun rememberPc(): Boolean {
        if (isSetUp()) return true
        val app = context.applicationContext as? app.g7link.android.G7LinkApplication ?: return false
        val network = TrustedNetworks.current(context)
        val links = app.core.state.value.devices.filter { it.online }.map { it.link }
        if (network == null || !network.identifiable || !isOverWifi(links)) {
            Log.i(
                TAG,
                "a PC started it, not kept yet: Wi-Fi ${network != null}, router ${network?.identifiable == true}, " +
                    "PCs ${links.size}, by cable ${links.count { it is app.g7link.core.Link.Online && it.usb }}",
            )
            return false
        }
        TrustedNetworks.trust(context, network)
        prefs().edit { putBoolean(THROUGH_PC, true) }
        Log.i(TAG, "a PC starts it over this Wi-Fi: kept")
        return true
    }

    /**
     * The port this phone's Wireless debugging listens on, or null when it's
     * off, the phone isn't on Wi-Fi, or the port can't be found.
     */
    private suspend fun wirelessDebuggingPort(): Int? {
        if (!onWifi() || (!DebuggingSettings.hidden && !wirelessDebuggingOn())) return null
        return runCatching {
            if (LoopbackAdb.preferred()) {
                LoopbackAdb.connectPort(LoopbackAdb.openPorts())
            } else {
                discover(AdbMdns.SERVICE_TYPE_TLS_CONNECT)
            }
        }.getOrNull()
    }

    /** Stops the helper and disconnects, and keeps it stopped until [start]. */
    suspend fun stop() = withContext(Dispatchers.IO) {
        held = true
        cancelRetry()
        lock.withLock { stopLocked() }
    }

    /** Stops the helper while paused for a banking app; [onNetworkChanged] starts it again when resumed. */
    fun pauseForBanking() {
        cancelRetry()
        scope.launch(Dispatchers.IO) {
            lock.withLock { stopLocked() }
        }
    }

    private fun stopLocked() {
        val wasScreenOff = screenOffRequested
        screenOffRequested = false
        val writer = input
        input = null
        helper = null
        if (wasScreenOff && writer != null) {
            runCatching {
                synchronized(writer) {
                    writer.write("P 1\n")
                    writer.flush()
                }
            }
        }
        runCatching { socket?.close() }
        socket = null
        if (wasScreenOff) {
            // Let InputServer restore panel power and brightness before its process is torn down.
            runCatching { Thread.sleep(150) }
        }
        rootActive = false
        if (shizukuActive) ShizukuElevated.stop()
        shizukuActive = false
        runCatching { shell?.close() }
        runCatching {
            rootProcess?.let { proc ->
                if (!proc.waitFor(200, java.util.concurrent.TimeUnit.MILLISECONDS)) {
                    proc.destroyForcibly()
                }
            }
        }
        runCatching { adb?.disconnect() }
        shell = null
        rootProcess = null
        _state.value = if (isSetUp()) State.Waiting else State.NotSetUp
        onChange()
    }

    /** Forgets the pairing (the user turned Elevated off). */
    suspend fun forget() {
        cancelRetry()
        withContext(Dispatchers.IO) { AdbExpiry.onForget() }
        stop()
        prefs().edit {
            putBoolean(PAIRED, false)
            putBoolean(THROUGH_PC, false)
            putBoolean(ROOT, false)
            putBoolean(SHIZUKU, false)
        }
        runCatching { adb?.close() }
        adb = null
        AdbKey.delete(context.noBackupFilesDir.resolve("adb"))
        _state.value = State.NotSetUp
        onChange()
    }

    /** Told when Elevated starts or stops (what the phone offers changes). */
    @Volatile var onChange: () -> Unit = {}

    /** Told when the shell helper observes a primary clipboard change in the background: `(text, html)`. */
    @Volatile var onClipboardChanged: (String, String?) -> Unit = { _, _ -> }
    @Volatile var onSensitiveCopied: (String) -> Unit = {}

    /** A picture was copied; [readCopiedImage] has it. */
    @Volatile var onImageCopied: () -> Unit = {}

    /** The phone refuses the helper's taps and keys (Xiaomi, until USB debugging (Security settings) is on). */
    @Volatile var onInputBlocked: () -> Unit = {}

    // ---- Input ----

    /** The PC's input as real events; false if Elevated isn't running. */
    fun handle(event: MirrorInputEvent): Boolean {
        if (input == null) return false
        if (Thread.currentThread() === offMainThread) {
            val (w, h) = screen()
            return handleOn(null, w, h, event)
        }
        offMain.execute {
            val (w, h) = screen()
            handleOn(null, w, h, event)
        }
        return true
    }

    /**
     * The PC's input on display [display] (an app window's, [w] × [h]
     * pixels), or the screen when null.
     */
    fun handleOn(display: Int?, w: Float, h: Float, event: MirrorInputEvent): Boolean {
        val writer = input ?: return false
        val to = display?.let { "@$it " }.orEmpty()
        val line = to + when (event) {
            is MirrorInputEvent.Touch -> {
                val action = when (event.action) {
                    TouchPhase.DOWN -> "D"
                    TouchPhase.MOVE -> "M"
                    TouchPhase.UP -> "U"
                }
                "$action ${event.x * w} ${event.y * h}"
            }
            is MirrorInputEvent.Scroll -> "S ${event.x * w} ${event.y * h} ${event.dx} ${event.dy}"
            is MirrorInputEvent.Key -> keys[event.key]?.let { "K $it" } ?: when {
                // No key code selects all: Ctrl+A, which text fields take as a shortcut.
                event.key == "select_all" -> "Y ${KeyEvent.KEYCODE_A} ${KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON}"
                event.key == "notifications" && display == null -> "C cmd statusbar expand-notifications"
                else -> return true
            }
            // A key typed on the PC types; anything longer (a paste, a word from
            // an input method, an emoji) goes on the clipboard, quietly, and is
            // pasted at once: typing it out took a moment per letter, and a line
            // break typed as Enter sends a chat message early.
            is MirrorInputEvent.Text -> return when {
                event.text.isEmpty() -> true
                event.text == "\n" || event.text == "\r" || event.text == "\r\n" ->
                    send(writer, "${to}K ${KeyEvent.KEYCODE_ENTER}")
                event.text.length == 1 && event.text[0].code in 32..126 -> send(writer, "${to}T ${event.text}")
                // The clipboard is the phone's own, whichever display the text is for.
                else -> setClipboard(event.text, null) && send(writer, "${to}K ${KeyEvent.KEYCODE_PASTE}")
            }
            is MirrorInputEvent.Gamepad ->
                "G ${event.buttons} ${event.lx} ${event.ly} ${event.rx} ${event.ry} ${event.lt} ${event.rt}"
        }
        return send(writer, line)
    }

    /** Moves the music volume to this index through the helper, false if it isn't running. */
    fun setMusicVolume(index: Int): Boolean {
        val writer = input ?: return false
        return send(writer, "V $index")
    }

    /** Sends a gamepad state directly through the Elevated helper. */
    fun sendGamepad(buttons: Int, lx: Int, ly: Int, rx: Int, ry: Int, lt: Int, rt: Int): Boolean {
        val writer = input ?: return false
        return send(writer, "G $buttons $lx $ly $rx $ry $lt $rt")
    }

    /**
     * Opens a 48 kHz 16-bit stereo PCM audio stream from the Elevated helper
     * (`InputServer` command `"A"`): all the phone plays, or with [appsOnly]
     * what the apps in windows play. Returns null if Elevated isn't running.
     */
    fun openAudioStream(appsOnly: Boolean): java.net.Socket? {
        val (port, token) = helper ?: return null
        return runCatching {
            java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).apply {
                tcpNoDelay = true
                val out = OutputStreamWriter(getOutputStream(), Charsets.UTF_8)
                out.write("$token\n${if (appsOnly) "A apps" else "A"}\n")
                out.flush()
            }
        }.onFailure { Log.w(TAG, "can't open Elevated audio stream", it) }.getOrNull()
    }

    /**
     * The picture copied last, read by the helper (blocking; call off the main
     * thread): at most [limit] bytes. Null when there's none, it's larger or
     * Elevated isn't running.
     */
    fun readCopiedImage(limit: Int): ByteArray? {
        val (port, token) = helper ?: return null
        return runCatching {
            java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).use { socket ->
                socket.soTimeout = COPIED_IMAGE_TIMEOUT_MS
                val out = OutputStreamWriter(socket.getOutputStream(), Charsets.UTF_8)
                out.write("$token\nI\n")
                out.flush()
                val bytes = java.io.ByteArrayOutputStream()
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val n = socket.getInputStream().read(buffer)
                    if (n < 0) break
                    if (bytes.size() + n > limit) return null
                    bytes.write(buffer, 0, n)
                }
                bytes.toByteArray().takeIf { it.isNotEmpty() }
            }
        }.onFailure { Log.w(TAG, "can't read the copied image: ${it.javaClass.simpleName}") }.getOrNull()
    }

    /** Lets G7 Link see which app is in front (for Pause for banking apps); false if Elevated isn't running. */
    fun grantUsageAccess(): Boolean = runCommand("appops set ${context.packageName} GET_USAGE_STATS allow")

    /** Runs an allowed shell command through the Elevated helper. */
    fun runCommand(command: String): Boolean {
        val writer = input ?: return false
        return send(writer, "C $command")
    }

    /**
     * Puts a PC's text on the clipboard through the helper, so the phone
     * doesn't pop up "copied" for a copy made on the PC. False when the
     * helper isn't running (the app writes it then).
     */
    /** Has the helper empty the clipboard if `text` is still on it; false if it isn't running. */
    fun clearClipboard(text: String): Boolean {
        val writer = input ?: return false
        val b64 = android.util.Base64.encodeToString(text.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP)
        return send(writer, "X $b64")
    }

    fun setClipboard(text: String, html: String?, sensitive: Boolean = false): Boolean {
        val writer = input ?: return false
        val b64 = { value: String -> android.util.Base64.encodeToString(value.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP) }
        return send(writer, "B ${b64(text)} ${html?.let(b64).orEmpty()} ${if (sensitive) "1" else "0"}")
    }

    /**
     * Wakes the screen when it's off, as the power key would (the lock screen
     * shows if the phone is locked). Mirroring otherwise waits for someone to
     * turn the screen on by hand (#82).
     */
    fun wakeScreen(): Boolean {
        val writer = input ?: return false
        val power = context.getSystemService(android.os.PowerManager::class.java)
        if (power?.isInteractive != false) return true
        return send(writer, "K ${KeyEvent.KEYCODE_WAKEUP}")
    }

    /** Turns the physical screen panel off or back on while mirroring. */
    fun setScreenOff(off: Boolean): Boolean {
        screenOffRequested = off
        val writer = input ?: return false.also { Log.i(TAG, "screen ${if (off) "off" else "on"} asked, Elevated isn't running") }
        return send(writer, "P ${if (off) 0 else 1}")
    }

    /**
     * Opens an app window: the helper runs [pkg] on a display of its own of
     * [width] × [height] pixels at [dpi], and streams it on the returned
     * connection (packets as [AppDisplay] writes them). Null when Elevated
     * isn't running. Write "K\n" for a keyframe; close it to close the window.
     * With [agent], it also takes an agent's actions ([AgentScreen]).
     */
    fun openApp(
        pkg: String,
        width: Int,
        height: Int,
        dpi: Int,
        bitrate: Int,
        fps: Int,
        codec: String = "h264",
        agent: Boolean = false,
    ): java.net.Socket? {
        if (!PACKAGE.matches(pkg)) return null
        val (port, token) = helper ?: return null
        return runCatching {
            java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).apply {
                tcpNoDelay = true
                val out = OutputStreamWriter(getOutputStream(), Charsets.UTF_8)
                out.write("$token\nV $width $height $dpi $bitrate $fps $pkg $codec${if (agent) " agent" else ""}\n")
                out.flush()
            }
        }.onFailure { Log.w(TAG, "can't open an app window", it) }.getOrNull()
    }

    /**
     * The newest lines the app with [uid] logged itself, at most [maxBytes] of
     * them. Null when Elevated isn't running or Android doesn't say (blocking).
     */
    fun appLog(uid: Int, maxBytes: Int): String? {
        val (port, token) = helper ?: return null
        return runCatching {
            java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).use { socket ->
                socket.soTimeout = LOG_TIMEOUT_MS
                socket.getOutputStream().apply {
                    write("$token\nL $uid\n".toByteArray())
                    flush()
                }
                // The end is the newest, so only that much is kept.
                val kept = java.io.ByteArrayOutputStream()
                val buffer = ByteArray(16 * 1024)
                while (true) {
                    val read = socket.getInputStream().read(buffer)
                    if (read < 0) break
                    kept.write(buffer, 0, read)
                    if (kept.size() > maxBytes * 4) {
                        val all = kept.toByteArray()
                        kept.reset()
                        kept.write(all, all.size - maxBytes, maxBytes)
                    }
                }
                val all = kept.toByteArray()
                String(all, (all.size - maxBytes).coerceAtLeast(0), all.size.coerceAtMost(maxBytes), Charsets.UTF_8)
            }
        }.onFailure { Log.w(TAG, "can't read an app's log", it) }.getOrNull()
    }

    /**
     * Opens a full-screen mirror stream (`pkg == "-"`) via the Elevated shell
     * helper without requiring a MediaProjection consent prompt on the phone.
     */
    fun openScreen(
        width: Int,
        height: Int,
        dpi: Int,
        bitrate: Int,
        fps: Int,
        codec: String = "h264",
    ): java.net.Socket? {
        val (port, token) = helper ?: return null
        return runCatching {
            java.net.Socket(java.net.InetAddress.getLoopbackAddress(), port).apply {
                tcpNoDelay = true
                val out = OutputStreamWriter(getOutputStream(), Charsets.UTF_8)
                out.write("$token\nV $width $height $dpi $bitrate $fps - $codec\n")
                out.flush()
            }
        }.onFailure { Log.w(TAG, "can't open Elevated screen mirror", it) }.getOrNull()
    }

    /**
     * Writes [line] to the helper. Dispatched onto [offMain] in order unless
     * already running there, so neither Android's main thread nor the core's
     * Tokio worker threads block on loopback socket writes.
     */
    private fun send(writer: Writer, line: String): Boolean {
        if (Thread.currentThread() !== offMainThread) {
            offMain.execute { sendNow(writer, line) }
            return true
        }
        return sendNow(writer, line)
    }

    @Volatile private var offMainThread: Thread? = null

    private val offMain = java.util.concurrent.Executors.newSingleThreadExecutor { r ->
        Thread(r, "elevated-send").apply {
            isDaemon = true
            offMainThread = this
        }
    }

    private fun sendNow(writer: Writer, line: String): Boolean = try {
        require('\r' !in line && '\n' !in line)
        synchronized(writer) {
            writer.write(line + "\n")
            writer.flush()
        }
        true
    } catch (e: Exception) {
        Log.i(TAG, "the input helper went away", e)
        if (input === writer) input = null
        false
    }

    private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")

    private val keys = mapOf(
        "back" to KeyEvent.KEYCODE_BACK,
        "home" to KeyEvent.KEYCODE_HOME,
        "lock" to KeyEvent.KEYCODE_SLEEP,
        "recents" to KeyEvent.KEYCODE_APP_SWITCH,
        "enter" to KeyEvent.KEYCODE_ENTER,
        "backspace" to KeyEvent.KEYCODE_DEL,
        "delete" to KeyEvent.KEYCODE_FORWARD_DEL,
        "left" to KeyEvent.KEYCODE_DPAD_LEFT,
        "right" to KeyEvent.KEYCODE_DPAD_RIGHT,
        "up" to KeyEvent.KEYCODE_DPAD_UP,
        "down" to KeyEvent.KEYCODE_DPAD_DOWN,
        "tab" to KeyEvent.KEYCODE_TAB,
        // Text fields copy and cut on these, as on a keyboard's Copy and Cut keys.
        "copy" to KeyEvent.KEYCODE_COPY,
        "cut" to KeyEvent.KEYCODE_CUT,
    )

    /** The screen's size in pixels, as it's turned now. */
    private fun screen(): Pair<Float, Float> {
        val windows = context.getSystemService(WindowManager::class.java)
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            windows.maximumWindowMetrics.bounds.let { it.width().toFloat() to it.height().toFloat() }
        } else {
            val metrics = android.util.DisplayMetrics()
            @Suppress("DEPRECATION")
            windows.defaultDisplay.getRealMetrics(metrics)
            metrics.widthPixels.toFloat() to metrics.heightPixels.toFloat()
        }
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
    /** How long the helper's proof may take after it said "ready"; it is usually there before. */
    private const val PROOF_MS = 10_000L
    /** How long a `su` command may take; the first one waits for the root manager's prompt. */
    private const val SU_WAIT_S = 30L
    /** Waits before each attempt to keep a PC's way in, see [keepRememberingPc]. */
    private val REMEMBER_MS = longArrayOf(0L, 2_000L, 5_000L, 10_000L, 20_000L, 30_000L)
    /** Waits between attempts to start again; the last one repeats. */
    private val RETRY_MS = longArrayOf(2_000L, 5_000L, 10_000L, 20_000L, 40_000L, 60_000L, 120_000L, 300_000L)
}
