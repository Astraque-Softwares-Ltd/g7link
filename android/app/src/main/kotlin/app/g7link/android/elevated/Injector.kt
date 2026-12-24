// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.os.SystemClock
import android.view.InputDevice
import android.view.InputEvent
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import app.g7link.android.elevated.InputServer.PKG
import app.g7link.android.elevated.InputServer.reportDebugging
import app.g7link.android.elevated.InputServer.reportInputBlocked
import app.g7link.android.elevated.ShellClipboard.clearClipboard
import app.g7link.android.elevated.ShellClipboard.setClipboard
import app.g7link.android.elevated.ShellDisplayPower.setDisplayPower
import app.g7link.android.elevated.ShellSound.stepVolumeTo
import java.lang.reflect.Method

internal class Injector {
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
