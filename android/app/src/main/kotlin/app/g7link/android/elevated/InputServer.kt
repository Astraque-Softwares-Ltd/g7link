// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.os.SystemClock
import android.view.InputDevice
import android.view.InputEvent
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import java.lang.reflect.Method
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest
import kotlin.concurrent.thread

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
    private const val POWER_MODE_OFF = 0
    private const val POWER_MODE_NORMAL = 2
    private const val STREAM_MUSIC = 3
    private const val DEVICE_OUT_REMOTE_SUBMIX = 0x8000
    private const val SUBMIX_POLL_MS = 500L
    private const val SHELL_PACKAGE = "com.android.shell"

    /** `AudioDeviceAttributes.ROLE_OUTPUT`. */
    private const val ROLE_OUTPUT = 2

    /** `AudioDeviceInfo.TYPE_REMOTE_SUBMIX`. */
    private const val TYPE_REMOTE_SUBMIX = 25

    /** `AudioManager.DEVICE_VOLUME_BEHAVIOR_FULL`: always at full volume, whatever the media volume. */
    private const val DEVICE_VOLUME_BEHAVIOR_FULL = 1
    private const val VOLUME_POLL_MS = 30L
    private const val VOLUME_SETTLE_MS = 600L
    private const val MAX_VOLUME_PRESSES = 200
    private const val AUTH_TIMEOUT_MS = 2_000
    internal const val MAX_TOKEN_CHARS = 128
    internal const val MAX_LINE_CHARS = 256 * 1024
    private const val MAX_CLIENTS = 48
    private const val MAX_UNPROVEN = 16
    // The installed package, so a build with an applicationIdSuffix (".dev")
    // grants itself and gets the attach broadcast, not the release app.
    private const val PKG = app.g7link.android.BuildConfig.APPLICATION_ID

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
    private val openApps = OpenApps()
    @Volatile private var serverSocket: ServerSocket? = null
    @Volatile private var controlOut: java.io.Writer? = null
    @Volatile private var displayTurnedOff = false
    @Volatile private var savedBrightness: Int? = null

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

    @Volatile private var clipListenerProxy: Any? = null

    /** The clipboard service and its setPrimaryClip, once the watcher found them. */
    @Volatile private var clipService: Pair<Any, Method>? = null
    @Volatile private var clipGet: Method? = null

    /**
     * Puts a PC's text on the clipboard as the shell, marked to suppress the
     * clipboard overlay: SystemUI (Samsung's copy toast too) honours that
     * only for clips the shell sets, so the copy doesn't pop up on the phone.
     */
    /** Empties the clipboard if the text (base64) is still what's on it. */
    private fun clearClipboard(rest: String) {
        val (service, set) = clipService ?: return
        val get = clipGet ?: return
        runCatching {
            val text = String(android.util.Base64.decode(rest, android.util.Base64.NO_WRAP), Charsets.UTF_8)
            val clip = get.invoke(service, *buildClipboardArgs(get.parameterTypes, null, null))
                as? android.content.ClipData ?: return
            if (clip.itemCount == 0 || clip.getItemAt(0).text?.toString() != text) return
            val empty = android.content.ClipData.newPlainText("G7Link", "")
            set.invoke(service, *buildClipboardArgs(set.parameterTypes, null, empty))
        }.onFailure { System.err.println("can't clear the clipboard: $it") }
    }

    private fun setClipboard(rest: String) {
        val (service, set) = clipService ?: return System.err.println("no clipboard to set")
        runCatching {
            val parts = rest.split(' ')
            val decode = { b64: String -> String(android.util.Base64.decode(b64, android.util.Base64.NO_WRAP), Charsets.UTF_8) }
            val text = decode(parts[0])
            val html = parts.getOrNull(1)?.takeIf(String::isNotEmpty)?.let(decode)
            val clip = if (html != null) {
                android.content.ClipData.newHtmlText("G7Link", text, html)
            } else {
                android.content.ClipData.newPlainText("G7Link", text)
            }
            clip.description.extras = android.os.PersistableBundle().apply {
                putBoolean("com.android.systemui.SUPPRESS_CLIPBOARD_OVERLAY", true)
                putBoolean("android.content.extra.IS_REMOTE_DEVICE", true)
                if (parts.getOrNull(2) == "1") putBoolean("android.content.extra.IS_SENSITIVE", true)
            }
            set.invoke(service, *buildClipboardArgs(set.parameterTypes, null, clip))
        }.onFailure { System.err.println("can't set the clipboard: $it") }
    }

    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun startClipboardWatcher() {
        runCatching {
            val sm = Class.forName("android.os.ServiceManager")
            val binder = sm.getMethod("getService", String::class.java).invoke(null, "clipboard") as? android.os.IBinder ?: return
            val stub = Class.forName("android.content.IClipboard\$Stub")
            val clipboard = stub.getMethod("asInterface", android.os.IBinder::class.java).invoke(null, binder) ?: return
            val getMethod = clipboard.javaClass.methods.firstOrNull { it.name == "getPrimaryClip" } ?: return
            clipGet = getMethod
            clipboard.javaClass.methods.firstOrNull { it.name == "setPrimaryClip" }?.let { clipService = clipboard to it }
            val addMethod = clipboard.javaClass.methods.firstOrNull { it.name == "addPrimaryClipChangedListener" } ?: return
            val listenerClass = Class.forName("android.content.IOnPrimaryClipChangedListener")
            val listenerBinder = object : android.os.Binder() {
                override fun onTransact(code: Int, data: android.os.Parcel, reply: android.os.Parcel?, flags: Int): Boolean {
                    if (code == FIRST_CALL_TRANSACTION) {
                        runCatching { data.enforceInterface("android.content.IOnPrimaryClipChangedListener") }
                        readAndSendPrimaryClip(clipboard, getMethod)
                        return true
                    }
                    return super.onTransact(code, data, reply, flags)
                }
            }
            var proxyRef: Any? = null
            val proxy = java.lang.reflect.Proxy.newProxyInstance(
                listenerClass.classLoader,
                arrayOf(listenerClass),
            ) { _, method, args ->
                when (method.name) {
                    "asBinder" -> listenerBinder
                    "dispatchPrimaryClipChanged" -> {
                        readAndSendPrimaryClip(clipboard, getMethod)
                        null
                    }
                    "hashCode" -> System.identityHashCode(listenerBinder)
                    "equals" -> args?.getOrNull(0) === proxyRef
                    "toString" -> "G7LinkClipListener"
                    else -> null
                }
            }
            proxyRef = proxy
            clipListenerProxy = proxy
            addMethod.invoke(clipboard, *buildClipboardArgs(addMethod.parameterTypes, proxy, null))
        }.onFailure {
            System.err.println("clipboard watcher unavailable: $it")
        }
    }

    private fun buildClipboardArgs(
        paramTypes: Array<Class<*>>,
        listener: Any?,
        clipData: android.content.ClipData?,
    ): Array<Any?> {
        var seenPkg = false
        return Array(paramTypes.size) { i ->
            val t = paramTypes[i]
            when {
                t.name == "android.content.IOnPrimaryClipChangedListener" -> listener
                t == android.content.ClipData::class.java -> clipData
                t == String::class.java -> if (!seenPkg) {
                    seenPkg = true
                    "com.android.shell"
                } else {
                    null
                }
                t == Int::class.javaPrimitiveType || t == Int::class.javaObjectType -> 0
                t == Boolean::class.javaPrimitiveType || t == Boolean::class.javaObjectType -> false
                else -> null
            }
        }
    }

    @Volatile private var lastSentClipKey: String? = null

    /** The image copied last, for the connection that asks for its bytes. */
    @Volatile private var copiedImage: android.net.Uri? = null

    /**
     * The picture in [clip], when an app copied one: another app's content on
     * this user's side of the phone. The shell may read it, since it was
     * handed the clip.
     */
    private fun imageIn(clip: android.content.ClipData): android.net.Uri? {
        val desc = clip.description ?: return null
        if ((0 until desc.mimeTypeCount).none { desc.getMimeType(it)?.startsWith("image/") == true }) return null
        return (0 until clip.itemCount).firstNotNullOfOrNull { i ->
            clip.getItemAt(i).uri?.takeIf { isReadableImageUri(it.scheme, it.encodedAuthority, PKG) }
        }
    }

    /** Whether the helper reads a copied picture at `scheme://authority`: not a file, another user's, or the app's own. */
    internal fun isReadableImageUri(scheme: String?, authority: String?, ownPackage: String): Boolean =
        scheme == "content" && !authority.isNullOrEmpty() && '@' !in authority &&
            authority != ownPackage && !authority.startsWith("$ownPackage.")

    /** Streams the image copied last, read as the shell (`content read`). */
    private fun streamCopiedImage(out: java.io.OutputStream) {
        val uri = copiedImage ?: return
        val reader = ProcessBuilder("content", "read", "--uri", uri.toString())
            .redirectError(java.io.File("/dev/null"))
            .start()
        try {
            reader.outputStream.close()
            reader.inputStream.copyTo(out, 64 * 1024)
            out.flush()
        } catch (_: java.io.IOException) {
            // The app had enough, or went away.
        } finally {
            reader.destroy()
        }
    }

    private val clipExecutor = java.util.concurrent.Executors.newSingleThreadExecutor { r ->
        Thread(r, "g7link-clip-watcher").apply { isDaemon = true }
    }

    private fun readAndSendPrimaryClip(clipboard: Any, getMethod: Method) {
        val out = controlOut ?: return
        clipExecutor.execute {
            runCatching {
                val clip = getMethod.invoke(clipboard, *buildClipboardArgs(getMethod.parameterTypes, null, null))
                    as? android.content.ClipData ?: return@runCatching
                val desc = clip.description
                val label = desc?.label?.toString()
                val extras = desc?.extras
                val isHostPipe = label == "host clipboard" ||
                    extras?.getBoolean("com.android.systemui.SUPPRESS_CLIPBOARD_OVERLAY") == true ||
                    extras?.getBoolean("android.content.extra.IS_REMOTE_DEVICE") == true
                val isSensitive = extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true
                if (isHostPipe || label == "G7Link") {
                    lastSentClipKey = null
                    return@runCatching
                }
                for (i in 0 until clip.itemCount) {
                    val item = clip.getItemAt(i)
                    val cs = item.text ?: continue
                    val text = cs.toString().takeIf(String::isNotBlank) ?: continue
                    val normalized = text.replace("\r\n", "\n").replace('\r', '\n')
                    val html = item.htmlText?.takeIf(String::isNotBlank) ?: run {
                        if (cs is android.text.Spanned &&
                            cs.getSpans(0, cs.length, android.text.style.CharacterStyle::class.java).isNotEmpty()
                        ) {
                            android.text.Html.toHtml(cs, android.text.Html.TO_HTML_PARAGRAPH_LINES_CONSECUTIVE)
                                .takeIf(String::isNotBlank)
                        } else {
                            null
                        }
                    }
                    val dedupKey = "$normalized\u0000${html.orEmpty()}"
                    if (dedupKey == lastSentClipKey) return@runCatching
                    lastSentClipKey = dedupKey
                    val b64Text = android.util.Base64.encodeToString(text.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP)
                    val b64Html = if (html != null) {
                        android.util.Base64.encodeToString(html.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP)
                    } else {
                        ""
                    }
                    synchronized(out) {
                        // The app drops a sensitive one unless the user chose to sync those.
                        out.write("CLIP\t$b64Text\t$b64Html\t${if (isSensitive) "1" else "0"}\n")
                        out.flush()
                    }
                    return@runCatching
                }
                if (isSensitive) return@runCatching
                val image = imageIn(clip) ?: return@runCatching
                // The same picture copied again is a new copy; the listener firing twice for one isn't.
                val key = "\u0000image ${desc?.timestamp} $image"
                if (key == lastSentClipKey) return@runCatching
                lastSentClipKey = key
                copiedImage = image
                synchronized(out) {
                    out.write("CLIPIMG\n")
                    out.flush()
                }
            }
        }
    }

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
    private fun reportDebugging() {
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

    private fun reportInputBlocked() {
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
     * Captures internal device audio at 48 kHz 16-bit stereo PCM in the
     * `shell` process (`CAPTURE_AUDIO_OUTPUT` / `REMOTE_SUBMIX`) without a
     * MediaProjection prompt and streams 10 ms (1920-byte) frames until the
     * socket closes.
     */
    @android.annotation.SuppressLint("MissingPermission", "PrivateApi", "DiscouragedPrivateApi")
    private fun streamDeviceAudio(out: java.io.OutputStream) {
        val rate = 48_000
        val channelMask = android.media.AudioFormat.CHANNEL_IN_STEREO
        val encoding = android.media.AudioFormat.ENCODING_PCM_16BIT
        val frameBytes = (rate / 100) * 2 * 2 // 1920 bytes = 10 ms
        val minBuf = maxOf(
            android.media.AudioRecord.getMinBufferSize(rate, channelMask, encoding),
            frameBytes * 4,
        )
        val format = android.media.AudioFormat.Builder()
            .setSampleRate(rate)
            .setChannelMask(channelMask)
            .setEncoding(encoding)
            .build()

        fun openRecorder(): android.media.AudioRecord? {
            // 1. Try AudioAttributes.Builder.setInternalCapturePreset(REMOTE_SUBMIX = 8) via reflection.
            runCatching<Unit> {
                val attrBuilder = android.media.AudioAttributes.Builder()
                val setPreset = attrBuilder.javaClass.getMethod(
                    "setInternalCapturePreset",
                    Int::class.javaPrimitiveType,
                )
                setPreset.invoke(attrBuilder, android.media.MediaRecorder.AudioSource.REMOTE_SUBMIX)
                val recBuilder = android.media.AudioRecord.Builder()
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(minBuf)
                val setAttrs = recBuilder.javaClass.getMethod(
                    "setAudioAttributes",
                    android.media.AudioAttributes::class.java,
                )
                setAttrs.invoke(recBuilder, attrBuilder.build())
                val rec = recBuilder.build()
                if (rec.state == android.media.AudioRecord.STATE_INITIALIZED) return rec
                rec.release()
            }
            // 2. Try standard AudioRecord with REMOTE_SUBMIX (8).
            runCatching {
                val rec = android.media.AudioRecord(
                    android.media.MediaRecorder.AudioSource.REMOTE_SUBMIX,
                    rate,
                    channelMask,
                    encoding,
                    minBuf,
                )
                if (rec.state == android.media.AudioRecord.STATE_INITIALIZED) return rec
                rec.release()
            }
            // Nothing else: any other source is the microphone, and the PC
            // asked for what the phone plays, not what it hears.
            return null
        }

        val recorder = openRecorder() ?: return
        try {
            recorder.startRecording()
            thread(isDaemon = true, name = "submix-level") {
                keepSubmixLevel { recorder.recordingState == android.media.AudioRecord.RECORDSTATE_RECORDING }
            }
            val buf = ByteArray(frameBytes)
            while (true) {
                val n = recorder.read(buf, 0, buf.size)
                if (n <= 0) break
                SubmixLevel.amplify(buf, n, submixGain)
                out.write(buf, 0, n)
                out.flush()
            }
        } catch (_: java.io.IOException) {
            // Client disconnected.
        } finally {
            runCatching { recorder.stop() }
            runCatching { recorder.release() }
        }
    }

    /**
     * The sound of the apps in windows, and nothing else the phone plays,
     * until the socket closes. Where Android can't tell apps apart (before
     * 13), all of it, as their sound couldn't be had otherwise.
     */
    private fun streamAppSound(out: java.io.OutputStream) {
        val had = try {
            AppSoundStream(openApps::now, PolicyCapture::open).run(out)
        } catch (_: java.io.IOException) {
            return // Client disconnected.
        }
        if (!had) streamDeviceAudio(out)
    }

    /** How much the captured sound is turned up to make up for the submix's volume (see [SubmixLevel]). */
    @Volatile private var submixGain = 1f

    /**
     * The remote submix has a media volume of its own, separate from the
     * speaker's and low by default, so the PC would barely hear anything.
     * It used to be raised with the volume key, which showed the volume
     * panel on the phone and turned up whatever Android took the key for.
     * Nothing the user hears or sees is touched now: the submix alone is
     * asked to play at full volume, where Android lets the shell say so, and
     * otherwise the captured samples are turned up by what Android turned
     * them down ([submixGain]). Both are undone when the capture ends.
     */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun keepSubmixLevel(recording: () -> Boolean) {
        var audio: Any? = null
        var submix: Any? = null
        // What the submix's volume did before, to put back; null when it was left alone.
        var before: Int? = null
        try {
            val service = audioService()
            audio = service
            val read = { method: String ->
                service.javaClass.getMethod(method, Int::class.javaPrimitiveType).invoke(service, STREAM_MUSIC) as Int
            }
            // The sound moves to the submix once something plays, which may be later.
            while (recording() && read("getDeviceMaskForStream") and DEVICE_OUT_REMOTE_SUBMIX == 0) {
                Thread.sleep(SUBMIX_POLL_MS)
            }
            if (!recording()) return
            val device = runCatching { submixDevice() }.getOrNull()
            submix = device
            val was = device?.let { submixBehavior(service, it) }
            if (device != null && was != null && was != DEVICE_VOLUME_BEHAVIOR_FULL &&
                setSubmixBehavior(service, device, DEVICE_VOLUME_BEHAVIOR_FULL)
            ) {
                before = was
            }
            while (recording()) {
                val onSubmix = read("getDeviceMaskForStream") and DEVICE_OUT_REMOTE_SUBMIX != 0
                val full = device != null && submixBehavior(service, device) == DEVICE_VOLUME_BEHAVIOR_FULL
                submixGain = if (!onSubmix || full) 1f else SubmixLevel.gainFor(submixVolumeDb(read("getStreamVolume")))
                Thread.sleep(SUBMIX_POLL_MS)
            }
        } catch (e: Exception) {
            System.err.println("can't keep the submix at full volume: $e")
        } finally {
            submixGain = 1f
            val (service, device, behavior) = Triple(audio, submix, before)
            if (service != null && device != null && behavior != null) setSubmixBehavior(service, device, behavior)
        }
    }

    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun audioService(): Any {
        val binder = Class.forName("android.os.ServiceManager")
            .getMethod("getService", String::class.java).invoke(null, "audio") as android.os.IBinder
        return Class.forName("android.media.IAudioService\$Stub")
            .getMethod("asInterface", android.os.IBinder::class.java).invoke(null, binder)!!
    }

    /** The remote submix as an `AudioDeviceAttributes` (output, address "0"). */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun submixDevice(): Any {
        val int = Int::class.javaPrimitiveType
        return Class.forName("android.media.AudioDeviceAttributes")
            .getConstructor(int, int, String::class.java)
            .newInstance(ROLE_OUTPUT, TYPE_REMOTE_SUBMIX, "0")
    }

    /** How the submix's volume behaves (variable, full...), or null when Android won't say. */
    private fun submixBehavior(audio: Any, submix: Any): Int? = runCatching {
        audio.javaClass.getMethod("getDeviceVolumeBehavior", submix.javaClass).invoke(audio, submix) as Int
    }.getOrNull()

    /**
     * Sets how the submix's volume behaves: full (always at full volume,
     * whatever the media volume) or back to what it was. Only the submix: no
     * other device's volume changes, and no volume panel shows. False when
     * Android refuses (it takes MODIFY_AUDIO_ROUTING, which the shell has on
     * stock Android).
     */
    private fun setSubmixBehavior(audio: Any, submix: Any, behavior: Int): Boolean = runCatching {
        audio.javaClass
            .getMethod("setDeviceVolumeBehavior", submix.javaClass, Int::class.javaPrimitiveType, String::class.java)
            .invoke(audio, submix, behavior, SHELL_PACKAGE)
        submixBehavior(audio, submix) == behavior
    }.onFailure { System.err.println("the submix's volume stays as it is: ${it.cause ?: it}") }.getOrDefault(false)

    /** How far below full volume the submix plays media at volume [index], in dB (NaN when unknown). */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun submixVolumeDb(index: Int): Float = runCatching {
        val int = Int::class.javaPrimitiveType
        Class.forName("android.media.AudioSystem")
            .getMethod("getStreamVolumeDB", int, int, int)
            .invoke(null, STREAM_MUSIC, index, DEVICE_OUT_REMOTE_SUBMIX) as Float
    }.getOrDefault(Float.NaN)

    /** Brightness 0, remembering what it was, for a panel that can't be turned off. */
    private fun dimScreen() {
        if (savedBrightness == null) {
            savedBrightness = runCatching {
                val proc = Runtime.getRuntime().exec(arrayOf("settings", "get", "system", "screen_brightness"))
                val out = proc.inputStream.bufferedReader().use { it.readText().trim().toIntOrNull() }
                proc.waitFor()
                out
            }.getOrNull()
        }
        runCatching {
            Runtime.getRuntime().exec(arrayOf("settings", "put", "system", "screen_brightness", "0")).waitFor()
        }
    }

    /** Reads a value of the music stream from the audio service, by the method's name. */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun musicStreamReader(): (String) -> Int {
        val audio = audioService()
        return { method ->
            audio.javaClass.getMethod(method, Int::class.javaPrimitiveType).invoke(audio, STREAM_MUSIC) as Int
        }
    }

    @Volatile private var volumeTarget = -1
    private val steppingVolume = java.util.concurrent.atomic.AtomicBoolean(false)

    /**
     * Moves the music volume to [target] with the volume keys, for phones that
     * ignore the app's own request (FuntouchOS, unless the screen is being
     * touched). A slider sends many values, so the newest one is what it heads for.
     */
    private fun stepVolumeTo(target: Int, injector: Injector) {
        volumeTarget = target
        if (!steppingVolume.compareAndSet(false, true)) return
        thread(isDaemon = true, name = "volume-keys") {
            try {
                val read = musicStreamReader()
                var presses = 0
                var unchanged = 0
                while (presses++ < MAX_VOLUME_PRESSES) {
                    val now = read("getStreamVolume")
                    val wanted = volumeTarget
                    if (now == wanted) break
                    injector.pressKey(if (now < wanted) KeyEvent.KEYCODE_VOLUME_UP else KeyEvent.KEYCODE_VOLUME_DOWN)
                    // The key lands a moment later, so wait for it instead of
                    // reading straight away and pressing again on top of it.
                    var moved = false
                    var waited = 0L
                    while (!moved && waited < VOLUME_SETTLE_MS) {
                        Thread.sleep(VOLUME_POLL_MS)
                        waited += VOLUME_POLL_MS
                        moved = read("getStreamVolume") != now
                    }
                    // A first press can just show the volume panel. Keys that keep
                    // changing nothing: stop, don't press forever.
                    unchanged = if (moved) 0 else unchanged + 1
                    if (unchanged >= 3) break
                }
            } catch (e: Exception) {
                System.err.println("can't step the volume: $e")
            } finally {
                steppingVolume.set(false)
            }
        }
    }

    /** Turns the physical screen panel on or off while keeping the display pipeline alive for capture. */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi")
    private fun setDisplayPower(on: Boolean) {
        displayTurnedOff = !on
        // Android 15 has a call for this; before it, SurfaceControl. Either
        // failing used to leave only the brightness at 0, a dim but lit panel (#122).
        val how = when {
            requestDisplayPower(on) -> "requestDisplayPower"
            setPanelPowerMode(on) -> "setDisplayPowerMode"
            else -> null
        }
        System.err.println(
            if (how != null) "screen ${if (on) "on" else "off"} through $how"
            else "can't turn the phone's screen ${if (on) "on" else "off"}",
        )
        if (!on) {
            // Only when the panel is still on: on Android 16 this write wakes
            // a panel that just went off, leaving it dim but lit (#217).
            if (how == null) dimScreen()
        } else {
            val saved = savedBrightness
            if (saved != null) {
                savedBrightness = null
                runCatching {
                    Runtime.getRuntime().exec(arrayOf("settings", "put", "system", "screen_brightness", saved.toString())).waitFor()
                }
            }
        }
    }

    /**
     * Android 15+: `IDisplayManager.requestDisplayPower` for the built-in
     * display, which turns the panel off while other displays (app windows)
     * keep running. False when it isn't there or didn't work.
     */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi")
    private fun requestDisplayPower(on: Boolean): Boolean {
        if (android.os.Build.VERSION.SDK_INT < 35) return false
        return runCatching {
            val binder = Class.forName("android.os.ServiceManager")
                .getMethod("getService", String::class.java).invoke(null, "display") as android.os.IBinder
            val manager = Class.forName("android.hardware.display.IDisplayManager\$Stub")
                .getMethod("asInterface", android.os.IBinder::class.java).invoke(null, binder)
            val method = manager.javaClass.methods.first {
                it.name == "requestDisplayPower" && it.parameterTypes.size == 2 &&
                    it.parameterTypes[0] == Int::class.javaPrimitiveType
            }
            // On or off; some releases take a display state instead (STATE_ON 2, STATE_OFF 1).
            val power: Any = if (method.parameterTypes[1] == Boolean::class.javaPrimitiveType) on else if (on) 2 else 1
            (method.invoke(manager, android.view.Display.DEFAULT_DISPLAY, power) as? Boolean) != false
        }.onFailure { System.err.println("requestDisplayPower: $it") }.getOrDefault(false)
    }

    /**
     * Before Android 15: each built-in panel's power mode through
     * SurfaceControl. Newer releases keep the panels' tokens in
     * `DisplayControl`, a class of `services.jar` whose native half lives in
     * `libandroid_servers`, which has to be loaded first.
     */
    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi")
    private fun setPanelPowerMode(on: Boolean): Boolean = runCatching {
        val sc = Class.forName("android.view.SurfaceControl")
        val tokens = runCatching {
            listOfNotNull(sc.getMethod("getInternalDisplayToken").invoke(null) as? android.os.IBinder)
        }.getOrNull().orEmpty().ifEmpty {
            val dc = displayControl()
            val ids = dc.getMethod("getPhysicalDisplayIds").invoke(null) as? LongArray ?: LongArray(0)
            val token = dc.getMethod("getPhysicalDisplayToken", Long::class.javaPrimitiveType)
            buildList { for (id in ids) (token.invoke(null, id) as? android.os.IBinder)?.let(::add) }
        }
        check(tokens.isNotEmpty()) { "no display token" }
        val setMode = sc.getMethod("setDisplayPowerMode", android.os.IBinder::class.java, Int::class.javaPrimitiveType)
        tokens.forEach { setMode.invoke(null, it, if (on) POWER_MODE_NORMAL else POWER_MODE_OFF) }
        true
    }.onFailure { System.err.println("setDisplayPowerMode: $it") }.getOrDefault(false)

    @android.annotation.SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi")
    private fun displayControl(): Class<*> {
        val factory = Class.forName("com.android.internal.os.ClassLoaderFactory")
        val create = factory.getDeclaredMethod(
            "createClassLoader",
            String::class.java, String::class.java, String::class.java, ClassLoader::class.java,
            Int::class.javaPrimitiveType, Boolean::class.javaPrimitiveType, String::class.java,
        )
        val loader = create.invoke(
            null, "/system/framework/services.jar", null, null, ClassLoader.getSystemClassLoader(), 0, true, null,
        ) as ClassLoader
        val dc = loader.loadClass("com.android.server.display.DisplayControl")
        Runtime::class.java.getDeclaredMethod("loadLibrary0", Class::class.java, String::class.java)
            .apply { isAccessible = true }
            .invoke(Runtime.getRuntime(), dc, "android_servers")
        return dc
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

    private class Injector {
        private val manager: Any
        private val inject: Method
        private var downTime = 0L
        private var lastGamepadButtons = 0
        /**The display the line being handled is for (-1: the screen's own). */
        private var display = -1
        private val setDisplayId: Method? = runCatching {
            InputEvent::class.java.getMethod("setDisplayId", Int::class.javaPrimitiveType)
        }.getOrNull()

        init {
            // Android 14 moved injection to InputManagerGlobal.
            val global = runCatching { Class.forName("android.hardware.input.InputManagerGlobal") }.getOrNull()
            val owner = global ?: Class.forName("android.hardware.input.InputManager")
            manager = checkNotNull(owner.getDeclaredMethod("getInstance").invoke(null)) { "InputManager instance is null" }
            inject = owner.getMethod("injectInputEvent", InputEvent::class.java, Int::class.javaPrimitiveType)
        }

        fun handle(full: String) {
            var line = full
            display = -1
            if (line.startsWith("@")) {
                val space = line.indexOf(' ')
                display = line.substring(1, space).toInt()
                line = line.substring(space + 1)
            }
            val parts = line.split(' ', limit = 2)
            val rest = parts.getOrElse(1) { "" }
            when (parts[0]) {
                "D", "M", "U" -> {
                    val (x, y) = rest.split(' ').map { it.toFloat() }
                    touch(parts[0], x, y)
                }
                "S" -> {
                    val (x, y, dx, dy) = rest.split(' ').map { it.toFloat() }
                    scroll(x, y, dx, dy)
                }
                "K" -> key(rest.toInt())
                "V" -> if (display < 0) stepVolumeTo(rest.toInt(), this)
                "Y" -> {
                    val (code, meta) = rest.split(' ').map { it.toInt() }
                    shortcut(code, meta)
                }
                "T" -> type(rest)
                "G" -> gamepad(rest)
                "C" -> if (allowedCommand(rest) && display < 0) {
                    when (rest) {
                        "hotspot on" -> setHotspot(true)
                        "hotspot off" -> setHotspot(false)
                        // Takes up to a minute: off this thread, which also carries input.
                        COMPILE_APP_COMMAND -> Thread { runCatching { Runtime.getRuntime().exec(rest.split(' ').toTypedArray()).waitFor() } }.start()
                        else -> Runtime.getRuntime().exec(rest.split(' ').toTypedArray()).waitFor()
                    }
                }
                "P" -> if (display < 0) setDisplayPower(rest.trim() != "0")
                "B" -> if (display < 0) setClipboard(rest)
                "X" -> if (display < 0) clearClipboard(rest)
                DebuggingSettings.REQUEST -> if (display < 0) reportDebugging()
            }
        }

        private fun send(event: InputEvent) {
            if (display >= 0) setDisplayId?.invoke(event, display)
            // 0: asynchronous; the app doesn't wait for the target app.
            try {
                inject.invoke(manager, event, 0)
            } catch (e: java.lang.reflect.InvocationTargetException) {
                // Xiaomi, Redmi and POCO refuse it until USB debugging
                // (Security settings) is on: the app tells the PC what to do.
                if (e.cause is SecurityException) reportInputBlocked()
                throw e
            }
        }

        private fun touch(action: String, x: Float, y: Float) {
            val now = SystemClock.uptimeMillis()
            val kind = when (action) {
                "D" -> { downTime = now; MotionEvent.ACTION_DOWN }
                "M" -> MotionEvent.ACTION_MOVE
                else -> MotionEvent.ACTION_UP
            }
            // A finger, as a real touch is: a launcher's double tap, say, can look for one.
            val properties = arrayOf(
                MotionEvent.PointerProperties().apply {
                    id = 0
                    toolType = MotionEvent.TOOL_TYPE_FINGER
                },
            )
            val coords = arrayOf(
                MotionEvent.PointerCoords().apply {
                    this.x = x
                    this.y = y
                    pressure = if (kind == MotionEvent.ACTION_UP) 0f else 1f
                    size = 1f
                },
            )
            val event = MotionEvent.obtain(
                downTime, now, kind, 1, properties, coords, 0, 0, 1f, 1f, 0, 0,
                InputDevice.SOURCE_TOUCHSCREEN, 0,
            )
            send(event)
            event.recycle()
        }

        private fun scroll(x: Float, y: Float, dx: Float, dy: Float) {
            val now = SystemClock.uptimeMillis()
            val properties = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE })
            val coords = arrayOf(
                MotionEvent.PointerCoords().apply {
                    this.x = x
                    this.y = y
                    // Wheel down is a negative vertical scroll on Android.
                    setAxisValue(MotionEvent.AXIS_VSCROLL, -dy)
                    setAxisValue(MotionEvent.AXIS_HSCROLL, dx)
                },
            )
            val event = MotionEvent.obtain(
                now, now, MotionEvent.ACTION_SCROLL, 1, properties, coords, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0,
            )
            send(event)
            event.recycle()
        }

        fun pressKey(code: Int) = key(code)

        private fun key(code: Int) {
            // Injected, not through a virtual keyboard: adding one changes the phone's
            // configuration, which restarts apps that don't handle that (Snapchat).
            val now = SystemClock.uptimeMillis()
            for (action in intArrayOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
                send(KeyEvent(now, now, action, code, 0, 0, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD))
            }
        }

        /**
         * A key with modifiers (`Y <code> <meta>`), Ctrl+A say. A helper from
         * before this ignores the line.
         */
        private fun shortcut(code: Int, meta: Int) {
            val now = SystemClock.uptimeMillis()
            for (action in intArrayOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
                send(KeyEvent(now, now, action, code, 0, meta, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD))
            }
        }

        private fun type(text: String) {
            val map = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD)
            // What the keyboard map can't type (most non-Latin letters, emoji) is skipped.
            for (c in text) {
                map.getEvents(charArrayOf(c))?.forEach { send(it) }
            }
        }

        /**
         * Forwards a PC gamepad state (`G <buttons> <lx> <ly> <rx> <ry> <lt> <rt>`)
         * through `/dev/uhid` when writable and injects Android gamepad/joystick
         * events (`SOURCE_GAMEPAD` + `SOURCE_JOYSTICK`).
         */
        private fun gamepad(rest: String) {
            val tokens = rest.trim().split(' ')
            if (tokens.size < 7) return
            val buttons = tokens[0].toIntOrNull() ?: return
            val lx = tokens[1].toIntOrNull() ?: return
            val ly = tokens[2].toIntOrNull() ?: return
            val rx = tokens[3].toIntOrNull() ?: return
            val ry = tokens[4].toIntOrNull() ?: return
            val lt = tokens[5].toIntOrNull() ?: return
            val rt = tokens[6].toIntOrNull() ?: return

            if (display < 0 && UhidBridge.sendGamepadReport(buttons, lx, ly, rx, ry, lt, rt)) {
                lastGamepadButtons = buttons
                return
            }

            val now = SystemClock.uptimeMillis()
            val changed = buttons xor lastGamepadButtons
            lastGamepadButtons = buttons

            for ((bit, keyCode) in GAMEPAD_BUTTON_KEYCODES) {
                val mask = 1 shl bit
                if ((changed and mask) != 0) {
                    val action = if ((buttons and mask) != 0) KeyEvent.ACTION_DOWN else KeyEvent.ACTION_UP
                    send(
                        KeyEvent(
                            now,
                            now,
                            action,
                            keyCode,
                            0,
                            0,
                            KeyCharacterMap.VIRTUAL_KEYBOARD,
                            0,
                            0,
                            InputDevice.SOURCE_GAMEPAD or InputDevice.SOURCE_DPAD,
                        ),
                    )
                }
            }

            fun normAxis(v: Int): Float = (v.coerceIn(-32767, 32767) / 32767f)
            fun normTrigger(v: Int): Float = (v.coerceIn(0, 255) / 255f)
            val hatX = when {
                (buttons and (1 shl 13)) != 0 -> 1f
                (buttons and (1 shl 12)) != 0 -> -1f
                else -> 0f
            }
            val hatY = when {
                (buttons and (1 shl 11)) != 0 -> 1f
                (buttons and (1 shl 10)) != 0 -> -1f
                else -> 0f
            }

            val properties = arrayOf(
                MotionEvent.PointerProperties().apply {
                    id = 0
                    toolType = MotionEvent.TOOL_TYPE_UNKNOWN
                },
            )
            val coords = arrayOf(
                MotionEvent.PointerCoords().apply {
                    setAxisValue(MotionEvent.AXIS_X, normAxis(lx))
                    setAxisValue(MotionEvent.AXIS_Y, normAxis(ly))
                    setAxisValue(MotionEvent.AXIS_Z, normAxis(rx))
                    setAxisValue(MotionEvent.AXIS_RZ, normAxis(ry))
                    setAxisValue(MotionEvent.AXIS_LTRIGGER, normTrigger(lt))
                    setAxisValue(MotionEvent.AXIS_RTRIGGER, normTrigger(rt))
                    setAxisValue(MotionEvent.AXIS_HAT_X, hatX)
                    setAxisValue(MotionEvent.AXIS_HAT_Y, hatY)
                },
            )
            val motion = MotionEvent.obtain(
                now,
                now,
                MotionEvent.ACTION_MOVE,
                1,
                properties,
                coords,
                0,
                0,
                1f,
                1f,
                0,
                0,
                InputDevice.SOURCE_JOYSTICK or InputDevice.SOURCE_GAMEPAD,
                0,
            )
            send(motion)
            motion.recycle()
        }

        /**
         * Starts or stops the Wi-Fi hotspot through the tethering service, which
         * the shell user may use (TETHER_PRIVILEGED): what Settings does. False
         * when it isn't there or refuses. By reflection: it's a system API.
         */
        private fun tetherOverBinder(enable: Boolean): Boolean = runCatching {
            val manager = ShellContext.get().getSystemService("tethering") ?: return false
            val managerClass = manager.javaClass
            if (!enable) {
                managerClass.getMethod("stopTethering", Int::class.javaPrimitiveType).invoke(manager, TETHERING_WIFI)
                return true
            }
            val builderClass = Class.forName("android.net.TetheringManager\$TetheringRequest\$Builder")
            val builder = builderClass.getConstructor(Int::class.javaPrimitiveType).newInstance(TETHERING_WIFI)
            for (setter in listOf("setShouldShowEntitlementUi" to false, "setExemptFromEntitlementCheck" to true)) {
                runCatching {
                    builderClass.getMethod(setter.first, Boolean::class.javaPrimitiveType).invoke(builder, setter.second)
                }
            }
            val request = builderClass.getMethod("build").invoke(builder)
            val callbackType = Class.forName("android.net.TetheringManager\$StartTetheringCallback")
            val result = java.util.concurrent.LinkedBlockingQueue<Boolean>(1)
            val callback = java.lang.reflect.Proxy.newProxyInstance(callbackType.classLoader, arrayOf(callbackType)) { _, method, _ ->
                when (method.name) {
                    "onTetheringStarted" -> result.offer(true)
                    "onTetheringFailed" -> result.offer(false)
                }
                null
            }
            val start = managerClass.methods.first { it.name == "startTethering" && it.parameterTypes.size == 3 }
            start.invoke(manager, request, java.util.concurrent.Executor { it.run() }, callback)
            result.poll(TETHER_WAIT_S, java.util.concurrent.TimeUnit.SECONDS) == true
        }.getOrElse {
            System.err.println("G7Link: the tethering service refused the hotspot: $it")
            false
        }

        private fun setHotspot(enable: Boolean) {
            if (tetherOverBinder(enable)) return
            val candidates = if (enable) {
                listOf(
                    arrayOf("cmd", "connectivity", "start-tethering", "wifi"),
                    arrayOf("cmd", "wifi", "start-softap"),
                    arrayOf("svc", "wifi", "tether", "enable"),
                )
            } else {
                listOf(
                    arrayOf("cmd", "connectivity", "stop-tethering", "wifi"),
                    arrayOf("cmd", "wifi", "stop-softap"),
                    arrayOf("svc", "wifi", "tether", "disable"),
                )
            }
            for (cmd in candidates) {
                val ok = runCatching {
                    val proc = Runtime.getRuntime().exec(cmd)
                    proc.waitFor() == 0
                }.getOrDefault(false)
                if (ok) break
            }
        }

        private fun allowedCommand(cmd: String): Boolean {
            if (cmd in allowed) return true
            if (cmd.startsWith(BRIGHTNESS_PREFIX)) {
                val v = cmd.removePrefix(BRIGHTNESS_PREFIX).toIntOrNull()
                return v != null && v in 0..255
            }
            return isAdbExpiryCommand(cmd)
        }

        /** The only shell commands the app may run through this. */
        private val allowed = setOf(
            "cmd statusbar expand-notifications",
            "svc wifi enable",
            "svc wifi disable",
            "svc bluetooth enable",
            "svc bluetooth disable",
            "hotspot on",
            "hotspot off",
            "cmd wifi start-softap",
            "cmd wifi stop-softap",
            // Pause for banking apps: seeing which app is in front.
            "appops set $PKG GET_USAGE_STATS allow",
            // Fast starts right after an install or update.
            COMPILE_APP_COMMAND,
            // Start without asking: the camera or microphone a chosen PC asked for.
            app.g7link.android.service.PcAutoStart.OPEN_COMMAND,
        )

        private companion object {
            const val BRIGHTNESS_PREFIX = "settings put system screen_brightness "
            /** `TetheringManager.TETHERING_WIFI`. */
            const val TETHERING_WIFI = 0
            /** How long the tethering service has to say the hotspot started. */
            const val TETHER_WAIT_S = 10L

            val GAMEPAD_BUTTON_KEYCODES = listOf(
                0 to KeyEvent.KEYCODE_BUTTON_A,
                1 to KeyEvent.KEYCODE_BUTTON_B,
                2 to KeyEvent.KEYCODE_BUTTON_X,
                3 to KeyEvent.KEYCODE_BUTTON_Y,
                4 to KeyEvent.KEYCODE_BUTTON_L1,
                5 to KeyEvent.KEYCODE_BUTTON_R1,
                6 to KeyEvent.KEYCODE_BUTTON_SELECT,
                7 to KeyEvent.KEYCODE_BUTTON_START,
                8 to KeyEvent.KEYCODE_BUTTON_THUMBL,
                9 to KeyEvent.KEYCODE_BUTTON_THUMBR,
                10 to KeyEvent.KEYCODE_DPAD_UP,
                11 to KeyEvent.KEYCODE_DPAD_DOWN,
                12 to KeyEvent.KEYCODE_DPAD_LEFT,
                13 to KeyEvent.KEYCODE_DPAD_RIGHT,
                14 to KeyEvent.KEYCODE_BUTTON_MODE,
            )
        }
    }

    /**
     * Kernel `/dev/uhid` bridge for registering a virtual USB HID gamepad in
     * the `shell` user context (which belongs to GID `uhid` / `input` on stock
     * Android). Falls back gracefully to
     * `InputManager.injectInputEvent` if `/dev/uhid` is restricted by SELinux.
     */
    private object UhidBridge {
        private const val UHID_DESTROY = 1
        private const val UHID_CREATE2 = 11
        private const val UHID_INPUT2 = 12
        private const val UHID_EVENT_SIZE = 4380
        private const val BUS_USB = 0x03

        // 12-byte HID gamepad report descriptor:
        // [buttonsLo, buttonsHi, lxLo, lxHi, lyLo, lyHi, rxLo, rxHi, ryLo, ryHi, lt, rt]
        private val GAMEPAD_RD = byteArrayOf(
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x05, // Usage (Game Pad)
            0xA1.toByte(), 0x01, // Collection (Application)
            0x05, 0x09, //   Usage Page (Button)
            0x19, 0x01, //   Usage Minimum (Button 1)
            0x29, 0x10, //   Usage Maximum (Button 16)
            0x15, 0x00, //   Logical Minimum (0)
            0x25, 0x01, //   Logical Maximum (1)
            0x75, 0x01, //   Report Size (1)
            0x95.toByte(), 0x10, //   Report Count (16)
            0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
            0x05, 0x01, //   Usage Page (Generic Desktop)
            0x09, 0x30, //   Usage (X)
            0x09, 0x31, //   Usage (Y)
            0x09, 0x32, //   Usage (Z)
            0x09, 0x35, //   Usage (Rz)
            0x16, 0x01, 0x80.toByte(), // Logical Minimum (-32767)
            0x26, 0xFF.toByte(), 0x7F, // Logical Maximum (32767)
            0x75, 0x10, //   Report Size (16)
            0x95.toByte(), 0x04, //   Report Count (4)
            0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
            0x05, 0x02, //   Usage Page (Simulation Controls)
            0x09, 0xC5.toByte(), // Usage (Brake / LT)
            0x09, 0xC4.toByte(), // Usage (Accelerator / RT)
            0x15, 0x00, //   Logical Minimum (0)
            0x26, 0xFF.toByte(), 0x00, // Logical Maximum (255)
            0x75, 0x08, //   Report Size (8)
            0x95.toByte(), 0x02, //   Report Count (2)
            0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
            0xC0.toByte(), // End Collection
        )

        @Volatile private var gamepadFd: java.io.RandomAccessFile? = null
        @Volatile private var gamepadAttempted = false

        private fun openDevice(name: String, product: Int, rd: ByteArray): java.io.RandomAccessFile? = runCatching {
            val raf = java.io.RandomAccessFile("/dev/uhid", "rw")
            val buf = java.nio.ByteBuffer.allocate(UHID_EVENT_SIZE).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(UHID_CREATE2)
            val nameBytes = name.toByteArray(Charsets.UTF_8)
            buf.position(4)
            buf.put(nameBytes, 0, minOf(nameBytes.size, 127))
            val physBytes = "g7link/uhid".toByteArray(Charsets.UTF_8)
            buf.position(4 + 128)
            buf.put(physBytes, 0, minOf(physBytes.size, 63))
            val uniqBytes = "g7link-$product".toByteArray(Charsets.UTF_8)
            buf.position(4 + 128 + 64)
            buf.put(uniqBytes, 0, minOf(uniqBytes.size, 63))
            buf.position(4 + 128 + 64 + 64)
            buf.putShort(rd.size.toShort())
            buf.putShort(BUS_USB.toShort())
            buf.putInt(0x18D1) // Google vendor ID
            buf.putInt(product)
            buf.putInt(1)
            buf.putInt(0)
            buf.put(rd)
            raf.write(buf.array())
            raf
        }.getOrNull()

        private fun writeInputReport(raf: java.io.RandomAccessFile, report: ByteArray): Boolean = runCatching {
            val buf = java.nio.ByteBuffer.allocate(4 + 2 + report.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(UHID_INPUT2)
            buf.putShort(report.size.toShort())
            buf.put(report)
            raf.write(buf.array())
            true
        }.getOrDefault(false)

        private fun destroy(fd: java.io.RandomAccessFile) {
            runCatching {
                val buf = java.nio.ByteBuffer.allocate(4).order(java.nio.ByteOrder.LITTLE_ENDIAN)
                buf.putInt(UHID_DESTROY)
                fd.write(buf.array())
                fd.close()
            }
        }

        @Synchronized
        fun sendGamepadReport(buttons: Int, lx: Int, ly: Int, rx: Int, ry: Int, lt: Int, rt: Int): Boolean {
            if (!gamepadAttempted) {
                gamepadAttempted = true
                gamepadFd = openDevice("G7 Link Virtual Gamepad", 0x4EE8, GAMEPAD_RD)
            }
            val fd = gamepadFd ?: return false
            val report = java.nio.ByteBuffer.allocate(12).order(java.nio.ByteOrder.LITTLE_ENDIAN).apply {
                putShort(buttons.toShort())
                putShort(lx.coerceIn(-32767, 32767).toShort())
                putShort(ly.coerceIn(-32767, 32767).toShort())
                putShort(rx.coerceIn(-32767, 32767).toShort())
                putShort(ry.coerceIn(-32767, 32767).toShort())
                put(lt.coerceIn(0, 255).toByte())
                put(rt.coerceIn(0, 255).toByte())
            }.array()
            return writeInputReport(fd, report)
        }

        @Synchronized
        fun closeAll() {
            gamepadFd?.let(::destroy)
            gamepadFd = null
        }
    }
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
