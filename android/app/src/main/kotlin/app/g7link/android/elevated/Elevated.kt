// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.util.Log
import android.view.KeyEvent
import android.view.WindowManager
import androidx.core.content.edit
import app.g7link.android.banking.BankingPause
import app.g7link.core.MirrorInputEvent
import app.g7link.core.TouchPhase
import io.github.muntashirakon.adb.AdbPairingRequiredException
import io.github.muntashirakon.adb.AdbStream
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
import java.io.OutputStreamWriter
import java.io.Writer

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

    internal const val TAG = "Elevated"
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
    /** For the helper to start giving a copied picture's bytes, and between them. */
    private const val COPIED_IMAGE_TIMEOUT_MS = 10_000
    /** G7 Link turned Wireless debugging on (not the user), so it may turn it off again. */
    internal const val TURNED_ON = "turned_on_wireless_debugging"
    /** The notification saying Elevated is paused on a network was shown (once). */
    private const val PAUSED_NOTICE = "paused_notice_shown"

    internal val _state = MutableStateFlow<State>(State.NotSetUp)
    val state: StateFlow<State> = _state.asStateFlow()

    internal lateinit var context: Context
    internal val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    internal val lock = Mutex()
    internal var adb: Connection? = null
    internal var shell: AdbStream? = null
    internal var rootProcess: Process? = null
    @Volatile internal var input: Writer? = null
    internal var socket: java.net.Socket? = null
    /** Where the helper listens, and the token it wants, while it runs. */
    @Volatile internal var helper: Pair<Int, String>? = null
    @Volatile internal var screenOffRequested = false

    /** True when the running helper was started through root (`su`), not Wireless debugging. */
    @Volatile var rootActive: Boolean = false
        internal set

    /** True when the running helper was started through Shizuku. */
    @Volatile var shizukuActive: Boolean = false
        internal set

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
    internal fun isSetUp() = paired() || throughPc() || usesRoot() || usesShizuku()

    internal fun prefs() = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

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

    /** Tries again later, while it can still work: set up, not running, on Wi-Fi (or through root or Shizuku). */
    internal fun scheduleRetry() {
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

    internal fun cancelRetry() {
        retryJob?.cancel()
        retryJob = null
        retryAttempt = 0
    }

    internal fun onWifi(): Boolean = runCatching {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        connectivity.getNetworkCapabilities(connectivity.activeNetwork)
            ?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
    }.getOrDefault(false)

    private fun paired() = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(PAIRED, false)

    /** Whether it starts through a PC's adb over Wi-Fi, since this phone isn't paired with itself. */
    internal fun throughPc() = !paired() && prefs().getBoolean(THROUGH_PC, false)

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
    internal var loopbackPort: Int? = null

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
    internal fun keepRememberingPc() {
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

    internal fun stopLocked() {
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

    /** Has the helper empty the clipboard if `text` is still on it; false if it isn't running. */
    fun clearClipboard(text: String): Boolean {
        val writer = input ?: return false
        val b64 = android.util.Base64.encodeToString(text.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP)
        return send(writer, "X $b64")
    }

    /**
     * Puts a PC's text on the clipboard through the helper, so the phone
     * doesn't pop up "copied" for a copy made on the PC. False when the
     * helper isn't running (the app writes it then).
     */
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
    internal fun send(writer: Writer, line: String): Boolean {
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

    /** Waits before each attempt to keep a PC's way in, see [keepRememberingPc]. */
    private val REMEMBER_MS = longArrayOf(0L, 2_000L, 5_000L, 10_000L, 20_000L, 30_000L)
    /** Waits between attempts to start again; the last one repeats. */
    private val RETRY_MS = longArrayOf(2_000L, 5_000L, 10_000L, 20_000L, 40_000L, 60_000L, 120_000L, 300_000L)
}
