// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import android.app.Notification
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.os.Build
import android.util.Log
import android.view.WindowManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import app.g7link.android.R
import app.g7link.android.elevated.AgentScreen
import app.g7link.android.elevated.AppDisplay
import app.g7link.android.elevated.Elevated
import app.g7link.android.ui.MainActivity
import app.g7link.core.AppAct
import app.g7link.core.AppActed
import app.g7link.core.AppElement
import app.g7link.core.MirrorAgent
import app.g7link.core.MirrorInputEvent
import app.g7link.core.MirrorOptions
import app.g7link.core.MirrorSendResult
import app.g7link.core.MirrorStream
import app.g7link.core.PhoneApp
import app.g7link.core.VideoPacketKind
import app.g7link.core.mirrorConfig
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.EOFException
import java.net.Socket
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Phone apps in windows of their own on a PC (Elevated): each runs on a
 * display the shell-side helper makes for it, whose video goes to the PC
 * as a mirroring session of its own. A notification says so while any are
 * open, with a button to close them; an app that an agent on the PC uses has
 * its own, which names them and has Stop.
 */
class AppWindows(
    context: Context,
    private val scope: CoroutineScope,
    /** Opens a video stream to a PC. */
    private val open: suspend (String) -> MirrorStream,
    /** A PC's name. */
    private val nameOf: (String) -> String,
    /** Tells a PC that the user stopped the agent using one of its windows. */
    private val agentStopped: suspend (String, UInt) -> Unit,
) {
    private val context = context.applicationContext

    private class Window(
        val pc: String,
        val session: UInt,
        val socket: Socket,
        @Volatile var width: Int,
        @Volatile var height: Int,
        @Volatile var dpi: Int,
        val maxSize: Int,
        /** The agent on the PC that uses it, if one does. */
        val agent: MirrorAgent?,
        /** The app's name. */
        val label: String,
    ) {
        @Volatile var display: Int = -1

        /** The user stopped its agent: nothing more is done in it. */
        @Volatile var stopped: Boolean = false

        /** Names it in its notification. */
        val tag: String get() = "$pc/$session"

        /** The agent's actions waiting for the helper's answer. */
        val acts = ConcurrentHashMap<Int, CompletableFuture<AppActed>>()
        private val nextAct = AtomicInteger(1)
        fun newAct(): Pair<Int, CompletableFuture<AppActed>> =
            nextAct.getAndIncrement().let { id -> id to CompletableFuture<AppActed>().also { acts[id] = it } }
    }

    private val windows = ConcurrentHashMap<Pair<String, UInt>, Window>()

    /** What each PC asks of the phone while its windows are open: (stay awake, screen off). */
    private val power = ConcurrentHashMap<String, Pair<Boolean, Boolean>>()

    init {
        instance = this
    }

    /** Runs the PC's app on a display of its own and streams it; false if it can't. */
    fun open(pc: String, options: MirrorOptions): Boolean {
        val pkg = options.app ?: return false
        if (pkg == context.packageName) return false
        // Checked here, whatever the PC found: only what the user is building.
        val agent = options.agent
        if (agent != null && !AgentApps.mayUse(context, pkg)) return false
        val maxSize = options.maxSize.toInt().coerceIn(320, 1920)
        val (width, height, dpi) = size(maxSize)
        // A window's display starts asleep while the phone is, and its app
        // never draws (#152); a display that's awake stays so while the
        // window is open. Mirroring wakes the screen the same way.
        Elevated.wakeScreen()
        // Straight off when it's meant to stay off, so it barely lights up.
        if (options.screenOff) Elevated.setScreenOff(true)
        val socket = Elevated.openApp(pkg, width, height, dpi, options.bitrate.toInt(), options.fps.toInt(), agent = agent != null) ?: run {
            if (options.screenOff && windows.isEmpty()) Elevated.setScreenOff(false)
            return false
        }
        val window = Window(pc, options.session, socket, width, height, dpi, maxSize, agent, labelOf(pkg))
        power[pc] = options.stayAwake to options.screenOff
        windows.put(pc to options.session, window)?.let { runCatching { it.socket.close() } }
        changed()
        scope.launch(Dispatchers.IO) {
            val stream = runCatching { open(pc) }.getOrElse {
                Log.w(TAG, "can't stream an app window", it)
                close(window)
                return@launch
            }
            Thread({ forward(window, stream) }, "app-window").start()
        }
        return true
    }

    /** The helper's packets to the PC, until either side closes. */
    private fun forward(window: Window, stream: MirrorStream) {
        try {
            val input = DataInputStream(window.socket.getInputStream().buffered(1 shl 16))
            while (true) {
                val length = input.readInt()
                if (length < 9 || length > MAX_PACKET) return
                val kind = input.readUnsignedByte()
                val time = input.readLong().toULong()
                val data = ByteArray(length - 9).also { input.readFully(it) }
                if (kind == AppDisplay.KIND_ACTED) {
                    acted(window, data)
                    continue
                }
                val result = when (kind) {
                    AppDisplay.KIND_CONFIG -> {
                        val fields = java.nio.ByteBuffer.wrap(data)
                        val (w, h) = fields.int to fields.int
                        window.width = w
                        window.height = h
                        window.display = fields.int
                        stream.send(VideoPacketKind.CONFIG, 0u, mirrorConfig(w.toUInt(), h.toUInt(), window.session))
                    }
                    AppDisplay.KIND_KEYFRAME -> stream.send(VideoPacketKind.KEYFRAME, time, data)
                    else -> stream.send(VideoPacketKind.FRAME, time, data)
                }
                when (result) {
                    MirrorSendResult.CLOSED -> return
                    MirrorSendResult.NEED_KEYFRAME, MirrorSendResult.DROPPED -> keyframe(window)
                    MirrorSendResult.QUEUED -> {}
                }
            }
        } catch (_: EOFException) {
        } catch (e: java.io.IOException) {
            Log.d(TAG, "an app window ended", e)
        } finally {
            stream.end()
            close(window)
        }
    }

    /** The PC closed a window. */
    fun close(pc: String, session: UInt) {
        windows[pc to session]?.let(::close)
    }

    private fun close(window: Window) {
        runCatching { window.socket.close() }
        window.acts.values.forEach { it.complete(AppActed.Closed) }
        if (windows.remove(window.pc to window.session, window)) changed()
    }

    fun closeAll() {
        windows.values.toList().forEach(::close)
    }

    /** The windows the notification's Close all is about: not the agents'. */
    private fun closeOwn() {
        windows.values.filter { it.agent == null }.forEach(::close)
    }

    /** The user stopped the agent that uses [window]: its PC hears why first, so the agent must ask again. */
    private fun stopAgent(window: Window) {
        window.stopped = true
        scope.launch(Dispatchers.IO) {
            withTimeoutOrNull(STOP_NOTICE_MS) {
                runCatching { agentStopped(window.pc, window.session) }
                    .onFailure { Log.i(TAG, "the PC wasn't told its agent was stopped", it) }
            }
            close(window)
        }
    }

    private fun labelOf(pkg: String): String = runCatching {
        val manager = context.packageManager
        manager.getApplicationLabel(manager.getApplicationInfo(pkg, 0)).toString().trim()
    }.getOrNull().orEmpty().ifEmpty { pkg }

    fun keyframe(pc: String, session: UInt) {
        windows[pc to session]?.let(::keyframe)
    }

    private fun keyframe(window: Window) {
        runCatching {
            synchronized(window) {
                window.socket.getOutputStream().apply {
                    write("K\n".toByteArray())
                    flush()
                }
            }
        }
    }

    /** The PC resized an app window: fit to encoder limits and tell the helper. */
    fun resize(pc: String, session: UInt, width: Int, height: Int) {
        val window = windows[pc to session] ?: return
        val (phoneW, phoneH) = screen()
        val (newW, newH) = WindowShape.fit(width, height, window.maxSize, phoneW, phoneH)
        // The density follows the size, so the app is laid out as on the phone
        // however big its window is. Keeping the first size's density made a
        // smaller window a smaller phone: everything too big, and cut.
        val newDpi = WindowShape.density(newW, newH, phoneW, phoneH, phoneDpi())
        if (newW == window.width && newH == window.height && newDpi == window.dpi) return
        window.width = newW
        window.height = newH
        window.dpi = newDpi
        runCatching {
            synchronized(window) {
                window.socket.getOutputStream().apply {
                    write("R $newW $newH $newDpi\n".toByteArray())
                    flush()
                }
            }
        }
    }

    /** The PC's mouse and keyboard on a window. */
    fun input(pc: String, session: UInt, event: MirrorInputEvent) {
        val window = windows[pc to session] ?: return
        if (window.display < 0) return
        Elevated.handleOn(window.display, window.width.toFloat(), window.height.toFloat(), event)
    }

    /**
     * An agent on the PC finds an app or uses the one in its window (blocking:
     * the helper answers once the app has settled).
     */
    fun act(pc: String, session: UInt, act: AppAct): AppActed {
        if (act is AppAct.Find) return AgentApps.find(context, act.app)
        if (act is AppAct.Log) return AgentApps.log(context, act.app)
        val window = windows[pc to session]?.takeIf { it.agent != null && !it.stopped } ?: return AppActed.Closed
        val line = when (act) {
            is AppAct.Find, is AppAct.Log -> return AppActed.Failed
            is AppAct.Look -> "look"
            is AppAct.Tap -> "tap ${act.x} ${act.y} ${if (act.long) 1 else 0}"
            is AppAct.Type -> "type " +
                java.util.Base64.getEncoder().encodeToString(act.text.toByteArray())
            is AppAct.Scroll -> "scroll ${act.x} ${act.y} ${act.dx} ${act.dy}"
            is AppAct.Back -> "back"
        }
        val (id, answer) = window.newAct()
        return try {
            synchronized(window) {
                window.socket.getOutputStream().apply {
                    write("A $id $line\n".toByteArray())
                    flush()
                }
            }
            // It may have closed before this was waiting.
            if (windows[pc to session] !== window) return AppActed.Closed
            answer.get(ACT_TIMEOUT_S, TimeUnit.SECONDS)
        } catch (e: java.io.IOException) {
            Log.d(TAG, "an agent's window went away", e)
            AppActed.Closed
        } catch (_: java.util.concurrent.TimeoutException) {
            AppActed.Failed
        } finally {
            window.acts.remove(id)
        }
    }

    /** The helper's answer to an agent: the request, how it went, the picture. */
    private fun acted(window: Window, data: ByteArray) {
        if (data.size < 5) return
        val id = java.nio.ByteBuffer.wrap(data).int
        val outcome = when (AgentScreen.Outcome.entries.getOrNull(data[4].toInt())) {
            AgentScreen.Outcome.PICTURE -> runCatching {
                val (elements, picture) = AgentScreen.unpack(data, 5)
                AppActed.Picture(picture, elements.map { AppElement(it.role, it.text, it.state, it.x, it.y, it.w, it.h) })
            }.getOrElse { AppActed.Failed }
            AgentScreen.Outcome.OTHER_APP -> AppActed.OtherApp
            AgentScreen.Outcome.CLOSED -> AppActed.Closed
            AgentScreen.Outcome.FAILED, null -> AppActed.Failed
        }
        window.acts.remove(id)?.complete(outcome)
    }

    /** The phone's screen, in pixels. */
    private fun screen(): Pair<Int, Int> {
        val windows = context.getSystemService(WindowManager::class.java)
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            windows.maximumWindowMetrics.bounds.let { it.width() to it.height() }
        } else {
            val metrics = android.util.DisplayMetrics()
            @Suppress("DEPRECATION")
            windows.defaultDisplay.getRealMetrics(metrics)
            metrics.widthPixels to metrics.heightPixels
        }
    }

    /** The phone's screen shape scaled to fit [maxSize] (see [WindowShape]), upright, and its density likewise. */
    private fun size(maxSize: Int): Triple<Int, Int, Int> {
        val (w, h) = screen()
        val (shortSide, longSide) = minOf(w, h) to maxOf(w, h)
        val (fitW, fitH) = WindowShape.fit(shortSide, longSide, maxSize.coerceAtLeast(320), w, h)
        return Triple(fitW, fitH, WindowShape.density(fitW, fitH, w, h, phoneDpi()))
    }

    /** The phone's own density, as the user set it (Display size). */
    private fun phoneDpi(): Int = context.resources.displayMetrics.densityDpi

    /** The PC turned keeping the phone awake, or its screen off, on or off. */
    fun setPower(pc: String, stayAwake: Boolean, screenOff: Boolean) {
        if (windows.values.none { it.pc == pc }) return
        power[pc] = stayAwake to screenOff
        applyPower()
    }

    private fun applyPower() {
        val open = windows.values.map { it.pc }.toSet()
        power.keys.retainAll(open)
        val wants = power.values
        StreamPower.set(context, StreamPower.APPS, open.isNotEmpty(), wants.any { it.first }, wants.any { it.second })
    }

    private fun changed() {
        applyPower()
        synchronized(said) { say() }
    }

    /** The notifications of agents' windows that show, by [Window.tag]. */
    private val said = mutableSetOf<String>()

    /** Says which windows are open, and takes back what's no longer true. */
    private fun say() {
        val manager = NotificationManagerCompat.from(context)
        val (agents, own) = windows.values.partition { it.agent != null }
        val open = agents.map { it.tag }.toSet()
        said.filter { it !in open }.forEach {
            manager.cancel(it, NOTIFICATION_ID)
            said -= it
        }
        if (own.isEmpty()) manager.cancel(NOTIFICATION_ID)
        if (windows.isEmpty()) return
        val allowed = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        if (!allowed) return
        MirrorService.createChannel(context)
        try {
            agents.forEach { window ->
                manager.notify(window.tag, NOTIFICATION_ID, agentNotification(window))
                said += window.tag
            }
            if (own.isNotEmpty()) manager.notify(NOTIFICATION_ID, ownNotification(own))
        } catch (e: SecurityException) {
            Log.i(TAG, "can't say the app windows are open", e)
        }
    }

    /** "Claude is using Habits": Stop, and a tap opens the agent's chat. */
    private fun agentNotification(window: Window): Notification {
        val agent = window.agent ?: MirrorAgent("", "")
        val data = Uri.Builder().scheme("g7link-agent-app").authority(window.pc).appendPath(window.session.toString()).build()
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val stop = PendingIntent.getBroadcast(
            context, 2,
            Intent(context, CloseReceiver::class.java).setAction(ACTION_STOP_AGENT).setData(data).putExtra(EXTRA_WINDOW, window.tag),
            flags,
        )
        val chat = PendingIntent.getActivity(
            context, 3,
            Intent(context, MainActivity::class.java)
                .setData(data)
                .putExtra(MainActivity.EXTRA_OPEN_AGENT_PC, window.pc)
                .putExtra(MainActivity.EXTRA_OPEN_AGENT_THREAD, agent.thread)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            flags,
        )
        return NotificationCompat.Builder(context, MirrorService.CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(context.getString(R.string.agent_app_title, agent.name, window.label))
            .setContentText(context.getString(R.string.agent_app_text))
            .setSubText(nameOf(window.pc).ifEmpty { null })
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setContentIntent(chat)
            .setDeleteIntent(repost())
            .addAction(0, context.getString(R.string.action_stop), stop)
            .build()
    }

    /** Swiped away while windows are open (Android 14 allows it): back it comes. */
    private fun repost(): PendingIntent = PendingIntent.getBroadcast(
        context, 1, Intent(context, CloseReceiver::class.java).setAction(ACTION_REPOST),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** The windows the user opened on their PCs. */
    private fun ownNotification(own: List<Window>): Notification {
        val pcs = own.map { it.pc }.distinct().map(nameOf).filter { it.isNotEmpty() }
        val closeAll = PendingIntent.getBroadcast(
            context, 0, Intent(context, CloseReceiver::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(context, MirrorService.CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(
                context.getString(R.string.mirror_controlling, pcs.joinToString().ifEmpty { context.getString(R.string.your_pc) }),
            )
            .setContentText(
                context.resources.getQuantityString(R.plurals.app_windows_title, own.size, own.size),
            )
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setDeleteIntent(repost())
            .addAction(0, context.getString(R.string.action_close_all), closeAll)
            .build()
    }

    /** Close all, an agent's Stop, and the notifications coming back when swiped away. */
    class CloseReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val apps = instance ?: return
            when (intent.action) {
                ACTION_REPOST -> apps.changed()
                ACTION_STOP_AGENT -> {
                    val tag = intent.getStringExtra(EXTRA_WINDOW)
                    apps.windows.values.filter { it.agent != null && it.tag == tag }.forEach(apps::stopAgent)
                }
                else -> apps.closeOwn()
            }
        }
    }

    companion object {
        private const val TAG = "AppWindows"
        private const val ACTION_REPOST = "app.g7link.android.mirror.APP_WINDOWS_REPOST"
        private const val ACTION_STOP_AGENT = "app.g7link.android.mirror.APP_WINDOWS_STOP_AGENT"
        private const val EXTRA_WINDOW = "window"
        private const val NOTIFICATION_ID = 10
        /** Stop waits this long for the PC to hear it. */
        private const val STOP_NOTICE_MS = 1_000L
        /** The PC waits a little longer (`ACT_TIMEOUT` in mirror.rs). */
        private const val ACT_TIMEOUT_S = 22L
        /** Packets from the helper, at most. */
        private const val MAX_PACKET = 8 shl 20

        @Volatile private var instance: AppWindows? = null

        fun closeAllCurrent() {
            instance?.closeAll()
        }

        /** The user no longer lets [pc]'s agents use apps here. */
        fun stopAgents(pc: String) {
            val apps = instance ?: return
            apps.windows.values.filter { it.agent != null && it.pc == pc }.forEach(apps::stopAgent)
        }

        /** The apps a PC may open in windows: launchable ones, by name, with small icons. */
        fun list(context: Context): List<PhoneApp> {
            val manager = context.packageManager
            val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            val found = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                manager.queryIntentActivities(launcher, PackageManager.ResolveInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                manager.queryIntentActivities(launcher, 0)
            }
            val started = android.os.SystemClock.elapsedRealtime()
            val used: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()
            // Each app's name and icon come from its own package, and drawing
            // and compressing an icon takes a while: over a hundred of them one
            // after another kept the PC's Apps page waiting for seconds the first
            // time. They are made on every core at once.
            val apps = found
                .map { it.activityInfo }
                .filter { it.packageName != context.packageName }
                .distinctBy { it.packageName }
                .parallelStream()
                .map { info ->
                    PhoneApp(
                        pkg = info.packageName,
                        label = info.loadLabel(manager).toString().trim().ifEmpty { info.packageName },
                        icon = cachedIcon(info, manager, used),
                    )
                }
                .collect(java.util.stream.Collectors.toList())
                .sortedBy { it.label.lowercase() }
            // Forget uninstalled and updated apps' icons.
            icons.keys.retainAll(used)
            Log.i(TAG, "listed ${apps.size} apps in ${android.os.SystemClock.elapsedRealtime() - started} ms")
            return apps
        }

        /**
         * Icons drawn for an earlier list, by package and its installed APK
         * (a new path after every update) and icon: drawing and compressing
         * every icon again made every list slow to arrive.
         */
        private val icons = java.util.concurrent.ConcurrentHashMap<String, ByteArray>()
        private val NO_ICON = ByteArray(0)

        private fun cachedIcon(
            info: android.content.pm.ActivityInfo,
            manager: PackageManager,
            used: MutableSet<String>,
        ): ByteArray? {
            val key = "${info.packageName}|${info.applicationInfo?.sourceDir}|${info.iconResource}"
            used += key
            val png = icons.getOrPut(key) { runCatching { icon(info.loadIcon(manager)) }.getOrNull() ?: NO_ICON }
            return png.takeIf { it.isNotEmpty() }
        }

        /** A PNG of the icon: 64 pixels, or 48 when that's too big. */
        private fun icon(drawable: android.graphics.drawable.Drawable): ByteArray? {
            for (size in intArrayOf(64, 48)) {
                val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
                drawable.setBounds(0, 0, size, size)
                drawable.draw(Canvas(bitmap))
                val png = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
                bitmap.recycle()
                if (png.size <= MAX_ICON_BYTES) return png
            }
            return null
        }

        private const val MAX_ICON_BYTES = 8 * 1024
    }
}
