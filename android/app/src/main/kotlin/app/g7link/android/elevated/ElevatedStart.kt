// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.core.content.edit
import app.g7link.android.banking.BankingPause
import app.g7link.android.calls.CallCompanion
import app.g7link.android.core.elevatedUsbStart
import app.g7link.android.elevated.Elevated.Reason
import app.g7link.android.elevated.Elevated.State
import app.g7link.android.notifications.NotificationListener
import java.io.OutputStreamWriter
import java.security.SecureRandom
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The shell user, which the helper runs as however it's started. */
private const val SHELL_UID = "2000"
/** The version [compileIfUpdated] last asked Android to compile. */
private const val COMPILED_VERSION = "compiled_version"

/** How long after the helper starts the compile waits, so Android has recorded which code starting up uses. */
private const val COMPILE_AFTER_MS = 2 * 60_000L

/**
 * Starts [InputServer] through `su` (Magisk, KernelSU, APatch), without
 * Wireless debugging. It runs as the shell user, as through Wireless
 * debugging: root only starts it. A root manager that can't switch to
 * that user fails here rather than run the helper as root.
 */
internal fun Elevated.tryStartWithRootLocked(): Boolean {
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
internal suspend fun Elevated.tryStartWithShizukuLocked(): Boolean {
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

internal fun Elevated.reasonFor(problem: ShizukuElevated.Problem) = when (problem) {
    ShizukuElevated.Problem.NotRunning -> Reason.ShizukuNotRunning
    ShizukuElevated.Problem.Denied -> Reason.ShizukuDenied
    ShizukuElevated.Problem.Root -> Reason.ShizukuRoot
}

/** Runs [command] as the shell user through `su`; its output, or null if it didn't run. */
private fun Elevated.asShell(command: String): String? = runCatching {
    val process = ProcessBuilder("su", SHELL_UID, "-c", command).redirectErrorStream(true).start()
    if (!process.waitFor(SU_WAIT_S, java.util.concurrent.TimeUnit.SECONDS)) {
        process.destroyForcibly()
        return null
    }
    process.inputStream.bufferedReader().readText().takeIf { process.exitValue() == 0 }
}.getOrNull()

/** What the shell grants G7 Link once, before the helper starts (however it starts). */
private fun Elevated.grants(): List<String> = buildList {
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

internal fun Elevated.launch(adb: Connection) {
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
internal fun Elevated.connectSocketLocked(port: Int, token: String) {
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
private fun Elevated.compileIfUpdated() {
    val version = app.g7link.android.BuildConfig.VERSION_CODE
    if (app.g7link.android.BuildConfig.DEBUG || compileJob?.isActive == true) return
    if (prefs().getInt(COMPILED_VERSION, -1) == version) return
    compileJob = scope.launch {
        delay(COMPILE_AFTER_MS)
        if (runCommand(COMPILE_APP_COMMAND)) prefs().edit { putInt(COMPILED_VERSION, version) }
    }
}

/** Runs a shell command to its end; returns what it printed. */
private fun Elevated.run(adb: Connection, command: String): String {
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
 * Asks a PC to run the grants and start the helper through its adb, then
 * connects to it: the PC this phone is plugged into, or, without a cable,
 * one this phone's Wireless debugging has paired (it is told the port,
 * which changes each time Wireless debugging turns on). The helper runs
 * until the cable comes out or the network goes (its socket then closes,
 * see [connectSocketLocked]).
 */
internal suspend fun Elevated.startOverUsbLocked(): Boolean {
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

/** How long the helper's proof may take after it said "ready"; it is usually there before. */
private const val PROOF_MS = 10_000L
/** How long a `su` command may take; the first one waits for the root manager's prompt. */
private const val SU_WAIT_S = 30L
