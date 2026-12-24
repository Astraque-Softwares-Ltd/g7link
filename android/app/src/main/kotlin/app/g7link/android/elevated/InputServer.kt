// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.ShellClipboard.startClipboardWatcher
import app.g7link.android.elevated.ShellClipboard.streamCopiedImage
import app.g7link.android.elevated.ShellDisplayPower.displayTurnedOff
import app.g7link.android.elevated.ShellDisplayPower.setDisplayPower
import app.g7link.android.elevated.ShellSound.streamAppSound
import app.g7link.android.elevated.ShellSound.streamDeviceAudio
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest

/**
 * Elevated input: runs as the shell user (started through the phone's own
 * wireless debugging with `app_process`, like scrcpy's server) and injects
 * real touch, scroll and key events for the app. It listens on loopback
 * (apps may not connect to the shell's Unix sockets) and serves only a
 * client that first sends the random token it was started with, which only
 * the app knows. The app in turn sends that token to no port before this has
 * proved, as the shell, that the port is its own ([HelperProof]). It ends when
 * the shell that started it goes (the app went away).
 *
 * Lines from the app, positions in pixels:
 *   D x y / M x y / U x y   finger down, moved, up
 *   S x y dx dy             wheel, in notches
 *   K keycode               a key, pressed and released
 *   T text                  typed text (what the keyboard map can type)
 *   C command...            a shell command of a fixed set (see `allowed`)
 *   P 0 / P 1               physical screen power off (0) or normal (1)
 * Any of these after `@display ` goes to that display (an app window's).
 *
 * A connection whose first line (after the token) is
 *   V width height dpi bitrate fps package
 * is an app window instead: the helper makes it a display of its own, runs
 * the app there and streams the display's video back on that connection
 * (see [AppDisplay]); a `K` line asks for a keyframe; closing the
 * connection closes the window.
 *
 * One whose first line is `A` gets what the phone plays, off its speaker, as
 * raw sound; `A apps` only what the apps in windows play (see [AppSoundStream]).
 *
 * One whose first line is `I` gets the bytes of the image copied last, after
 * the control connection was told `CLIPIMG`, and ends with them.
 */
/**
 * Compiles G7 Link ahead of time from its startup profile, as Android does
 * on its own only during idle maintenance. Asked once per version by
 * [Elevated]; allowed by name in the helper.
 */
internal const val COMPILE_APP_COMMAND = "cmd package compile -m speed-profile ${app.g7link.android.BuildConfig.APPLICATION_ID}"

object InputServer {
    private const val AUTH_TIMEOUT_MS = 2_000
    internal const val MAX_TOKEN_CHARS = 128
    internal const val MAX_LINE_CHARS = 256 * 1024
    private const val MAX_CLIENTS = 48
    private const val MAX_UNPROVEN = 16
    // The installed package, so a build with an applicationIdSuffix (".dev")
    // grants itself and gets the attach broadcast, not the release app.
    internal const val PKG = app.g7link.android.BuildConfig.APPLICATION_ID

    /** A user in what `pm list users` prints: `UserInfo{0:Owner:c13} running`. */
    private val USER = Regex("""UserInfo\{(\d+):""")

    private val clientPool = java.util.concurrent.ThreadPoolExecutor(
        0,
        MAX_CLIENTS,
        60L,
        java.util.concurrent.TimeUnit.SECONDS,
        java.util.concurrent.SynchronousQueue(),
    ) { r -> Thread(r, "g7link-input-client") }

    /** The connections that haven't given the token yet. */
    private val unproven = Unproven<Socket>(MAX_UNPROVEN)

    private val windows = java.util.Collections.synchronizedSet(LinkedHashSet<AppDisplay>())
    /** The apps in those windows, for their sound. */
    internal val openApps = OpenApps()
    @Volatile private var serverSocket: ServerSocket? = null
    @Volatile internal var controlOut: java.io.Writer? = null

    @JvmStatic
    fun main(args: Array<String>) {
        val rawArg = args.getOrNull(0)
        val attach = rawArg == null || rawArg == "--attach"
        val token = if (attach) {
            ByteArray(24).also(java.security.SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        } else {
            rawArg
        }
        val server = runCatching { ServerSocket(0, 8, InetAddress.getLoopbackAddress()) }.getOrElse { return fail("can't listen: $it") }
        serverSocket = server
        // Takes a moment, so it runs next to the rest.
        Thread({ prove(server.localPort, token) }, "proof").apply { isDaemon = true }.start()
        grantAppOps()
        startClipboardWatcher()
        val injector = runCatching { Injector() }.getOrElse {
            runCatching { server.close() }
            return fail("can't inject input: $it")
        }
        println("ready ${server.localPort}")
        System.out.flush()
        // Making the system context takes a few hundred milliseconds. Made
        // now, the first app window doesn't wait for it.
        Thread({ runCatching { ShellContext.get() } }, "warm-up").apply { isDaemon = true }.start()
        if (attach) {
            runCatching {
                Runtime.getRuntime().exec(
                    arrayOf(
                        "am",
                        "broadcast",
                        "--include-stopped-packages",
                        "-n",
                        "$PKG/${Elevated.AttachReceiver::class.java.name}",
                        "--ei",
                        "port",
                        server.localPort.toString(),
                        "--es",
                        "token",
                        token,
                    ),
                ).waitFor()
            }
        }
        while (!server.isClosed) {
            val client = runCatching { server.accept() }.getOrNull() ?: continue
            // Any app may connect: one that only holds connections open can't keep the app out.
            unproven.add(client)?.let { oldest -> runCatching { oldest.close() } }
            try {
                clientPool.execute { serve(client, token, injector) }
            } catch (_: java.util.concurrent.RejectedExecutionException) {
                unproven.remove(client)
                runCatching { client.close() }
            }
        }
    }

    /**
     * Tells the app that this port is the helper's ([HelperProof]): in the
     * main user, or else in the one the app is in.
     */
    private fun prove(port: Int, token: String) {
        val proof = HelperProof.of(port, token)
        if (prove(proof, user = 0)) return
        val users = output("pm", "list", "users")
        if (USER.findAll(users).map { it.groupValues[1].toInt() }.filter { it != 0 }.none { prove(proof, it) }) {
            System.err.println("the app didn't take the helper's proof")
        }
    }

    private fun prove(proof: String, user: Int): Boolean = output(
        "content", "call", "--user", "$user", "--uri", "content://$PKG.helper",
        "--method", HelperProof.METHOD, "--arg", proof,
    ).contains("${HelperProof.ACCEPTED}=true")

    /** What [command] printed, "" when it didn't run. */
    private fun output(vararg command: String): String = runCatching {
        val process = ProcessBuilder(*command).redirectErrorStream(true).start()
        process.outputStream.close()
        process.inputStream.bufferedReader().use { it.readText() }.also { process.waitFor() }
    }.getOrDefault("")

    private fun grantAppOps() {
        val commands = buildList {
            add(arrayOf("pm", "grant", PKG, "android.permission.WRITE_SECURE_SETTINGS"))
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.S) {
                add(arrayOf("appops", "set", PKG, "MANAGE_ONGOING_CALLS", "allow"))
            }
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                add(arrayOf("appops", "set", PKG, "RECEIVE_SENSITIVE_NOTIFICATIONS", "allow"))
            }
            add(arrayOf("cmd", "notification", "allow_dnd", PKG))
            add(arrayOf("appops", "set", PKG, "WRITE_SETTINGS", "allow"))
            add(arrayOf("appops", "set", PKG, "READ_CLIPBOARD_IN_BACKGROUND", "allow"))
            add(arrayOf("appops", "set", PKG, "PROJECT_MEDIA", "allow"))
        }
        for (cmd in commands) {
            runCatching { Runtime.getRuntime().exec(cmd).waitFor() }
        }
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            runCatching {
                val proc = Runtime.getRuntime().exec(arrayOf("settings", "get", "secure", "enabled_notification_listeners"))
                val enabled = proc.inputStream.bufferedReader().readText()
                proc.waitFor()
                if (enabled.contains("$PKG/")) {
                    Runtime.getRuntime().exec(
                        arrayOf("cmd", "notification", "allow_listener", "$PKG/app.g7link.android.notifications.NotificationListener"),
                    ).waitFor()
                }
            }
        }
    }

    /** Whether the helper reads a copied picture at `scheme://authority`: not a file, another user's, or the app's own. */
    internal fun isReadableImageUri(scheme: String?, authority: String?, ownPackage: String): Boolean =
        scheme == "content" && !authority.isNullOrEmpty() && '@' !in authority &&
            authority != ownPackage && !authority.startsWith("$ownPackage.")

    private fun fail(why: String) {
        System.err.println(why)
    }

    private fun shutdown() {
        runCatching { serverSocket?.close() }
        runCatching { UhidBridge.closeAll() }
        val open = synchronized(windows) { windows.toList().also { windows.clear() } }
        open.forEach { runCatching { it.stop() } }
        kotlin.system.exitProcess(0)
    }

    private val debuggingReports = Any()

    /** Tells the app which debugging settings are on, which Android doesn't ([DebuggingSettings]). */
    internal fun reportDebugging() {
        val out = controlOut ?: return
        Thread {
            // One at a time, so the last one sent is the last one read.
            synchronized(debuggingReports) {
                val read = DebuggingSettings.Setting.entries.map { setting ->
                    runCatching {
                        val get = Runtime.getRuntime().exec(arrayOf("settings", "get", "global", setting.key))
                        get.inputStream.bufferedReader().readText().takeIf { get.waitFor() == 0 }
                    }.getOrNull()
                }
                runCatching {
                    synchronized(out) {
                        out.write(DebuggingSettings.report(read) + "\n")
                        out.flush()
                    }
                }
            }
        }.start()
    }

    /** Whether this connection was told its input is refused, so it's said once. */
    @Volatile private var blockedReported = false

    internal fun reportInputBlocked() {
        if (blockedReported) return
        val out = controlOut ?: return
        blockedReported = true
        runCatching {
            synchronized(out) {
                out.write("BLOCKED\n")
                out.flush()
            }
        }
    }

    private fun serve(client: Socket, token: String, injector: Injector) {
        client.use {
            client.tcpNoDelay = true
            client.soTimeout = AUTH_TIMEOUT_MS
            val reader = client.inputStream.bufferedReader()
            // Compared in constant time: the token is the only key.
            val given = runCatching { reader.nextLine(MAX_TOKEN_CHARS) }.getOrNull()
            unproven.remove(client)
            if (given == null || !MessageDigest.isEqual(given.toByteArray(), token.toByteArray())) return
            val first = runCatching { reader.nextLine(MAX_LINE_CHARS) }.getOrNull()
            client.soTimeout = 0
            if (first != null && first.startsWith("V ")) return appWindow(client, first, reader)
            if (first == "A") return streamDeviceAudio(client.getOutputStream())
            if (first == "A apps") return streamAppSound(client.getOutputStream())
            if (first == "I") return streamCopiedImage(client.getOutputStream())
            if (first != null && first.startsWith("L ")) return appLog(client.getOutputStream(), first)
            val writer = java.io.OutputStreamWriter(client.getOutputStream(), Charsets.UTF_8)
            controlOut = writer
            blockedReported = false
            try {
                var line: String? = if (first == "H") runCatching { reader.nextLine(MAX_LINE_CHARS) }.getOrNull() else first
                while (line != null) {
                    val input = line
                    if (input != "H") {
                        runCatching { injector.handle(input) }.onFailure { System.err.println("input failed: $it") }
                    }
                    line = runCatching { reader.nextLine(MAX_LINE_CHARS) }.getOrNull()
                }
            } finally {
                // A newer control connection owns the display and the helper now.
                if (controlOut === writer) {
                    controlOut = null
                    if (displayTurnedOff) runCatching { setDisplayPower(true) }
                    shutdown()
                }
            }
        }
    }

    /**
     * `L <uid>`: what that app logged itself, the newest last, then the end of
     * the connection. All that Android still has: `-t` would count the lines of
     * every app. [AgentApps][app.g7link.android.mirror.AgentApps] asks only
     * for an app its user is building.
     */
    private fun appLog(out: java.io.OutputStream, request: String) {
        val uid = request.removePrefix("L ").trim().toIntOrNull()?.takeIf { it >= FIRST_APP_UID } ?: return
        val command = listOf("logcat", "-d", "-v", "time", "-b", "main,crash", "--uid=$uid")
        runCatching {
            val log = ProcessBuilder(command).redirectErrorStream(true).start()
            log.outputStream.close()
            try {
                log.inputStream.copyTo(out)
                out.flush()
            } finally {
                log.destroy()
            }
        }.onFailure { System.err.println("the app's log wasn't read: $it") }
    }

    /**
     * Reads until `\n` (ignoring bare `\r` as a line break so embedded `\r`
     * in typed text can never start a second command), capped at [maxChars].
     */
    internal fun java.io.Reader.nextLine(maxChars: Int = MAX_LINE_CHARS): String? {
        val sb = StringBuilder()
        while (true) {
            val ch = read()
            if (ch < 0) return if (sb.isEmpty()) null else sb.toString()
            if (ch == '\n'.code) return sb.toString()
            if (ch != '\r'.code) {
                if (sb.length >= maxChars) throw java.io.IOException("line too long")
                sb.append(ch.toChar())
            }
        }
    }

    /** An app window (or full-screen mirror when `pkg == "-"`) on this connection, until it closes. */
    private fun appWindow(client: Socket, request: String, reader: java.io.BufferedReader) {
        val parts = request.split(' ')
        if (parts.size < 7) return
        val numbers = parts.subList(1, 6).map { it.toIntOrNull() ?: return }
        val (width, height, dpi, bitrate, fps) = numbers
        val pkg = parts.getOrNull(6)?.takeIf { it == "-" || PACKAGE.matches(it) } ?: return
        val codec = parts.getOrNull(7)?.takeIf { it in setOf("h264", "h265", "av1") } ?: "h264"
        if (width !in 16..4096 || height !in 16..4096 || dpi !in 72..1000) return
        // Its own injector: the other one is the control connection's.
        val agentInput = if (parts.getOrNull(8) == "agent" && pkg != "-") {
            val injector = runCatching { Injector() }.getOrNull() ?: return
            { display: Int, line: String -> injector.handle("@$display $line") }
        } else {
            null
        }
        val window = AppDisplay(
            width, height, dpi, bitrate.coerceIn(500_000, 40_000_000), fps.coerceIn(1, 120), codec, agentInput,
        )
        windows.add(window)
        // Before the app opens, so nothing it plays starts on the phone's speaker.
        val uid = if (pkg == "-") null else uidOf(pkg)
        uid?.let(openApps::opened)
        // Further lines: keyframe or resize requests; the end of them closes the window.
        Thread {
            try {
                while (true) {
                    val line = reader.nextLine() ?: break
                    when {
                        line == "K" -> window.requestKeyframe()
                        line.startsWith("A ") -> window.act(line)
                        line.startsWith("R ") -> {
                            val r = line.split(' ')
                            val rw = r.getOrNull(1)?.toIntOrNull()
                            val rh = r.getOrNull(2)?.toIntOrNull()
                            val rdpi = r.getOrNull(3)?.toIntOrNull()
                            if (rw != null && rh != null && rdpi != null &&
                                rw in 16..4096 && rh in 16..4096 && rdpi in 72..1000
                            ) {
                                window.resize(rw, rh, rdpi)
                            }
                        }
                    }
                }
            } catch (_: java.io.IOException) {
            }
            window.stop()
        }.start()
        try {
            runCatching { window.run(pkg, client.getOutputStream()) }.onFailure { e ->
                // Reflection wraps the real failure; report the innermost one, with where it happened.
                var cause: Throwable = e
                while (cause.cause != null && cause.cause !== cause) cause = cause.cause!!
                System.err.println("app window ended: $cause")
                cause.stackTrace.take(8).forEach { System.err.println("  at $it") }
            }
        } finally {
            windows.remove(window)
            uid?.let(openApps::closed)
            window.stop()
        }
    }

    /** [pkg]'s user ID, or null when Android doesn't say. */
    private fun uidOf(pkg: String): Int? = runCatching {
        ShellContext.get().packageManager.getPackageUid(pkg, 0).takeIf { it >= FIRST_APP_UID }
    }.onFailure { System.err.println("no user ID for $pkg: $it") }.getOrNull()

    /** Process.FIRST_APPLICATION_UID: everything under it is Android's own. */
    private const val FIRST_APP_UID = 10_000

    private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
}

/** The newest [max] that haven't proved themselves yet: one more takes the oldest's place. */
internal class Unproven<T : Any>(private val max: Int) {
    private val waiting = LinkedHashSet<T>()

    /** Adds [one], and gives back the one that made room for it. */
    @Synchronized
    fun add(one: T): T? {
        waiting.add(one)
        if (waiting.size <= max) return null
        val oldest = waiting.first()
        waiting.remove(oldest)
        return oldest
    }

    @Synchronized
    fun remove(one: T) {
        waiting.remove(one)
    }
}
