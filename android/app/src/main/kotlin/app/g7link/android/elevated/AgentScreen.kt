// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.media.Image
import android.media.ImageReader
import android.view.Surface
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream

/** A window over an app that isn't the app's own, in pixels of the display. */
internal data class Cover(val left: Int, val top: Int, val right: Int, val bottom: Int, val focused: Boolean = false) {
    fun holds(x: Float, y: Float): Boolean = x >= left && x < right && y >= top && y < bottom

    /** Told with what's on the app, so the agent knows what the grey is. */
    fun element(w: Int, h: Int): ScreenElement {
        val x = left.coerceIn(0, w)
        val y = top.coerceIn(0, h)
        return ScreenElement(
            "hidden", "Not the app's: you can't see or touch it. Back may close it.", "",
            x.toFloat() / w, y.toFloat() / h,
            (right.coerceIn(0, w) - x).toFloat() / w, (bottom.coerceIn(0, h) - y).toFloat() / h,
        )
    }
}

/**
 * An app window an agent uses, in the shell-side helper: it shows the agent
 * the app and passes on its taps, while that app and nothing else is in
 * front. Anything over it (a permission request, a share sheet, another app)
 * is the user's: the agent neither sees nor touches it. Where only part is
 * covered (a password manager's suggestions), that part is painted over and
 * the rest is the agent's as before.
 *
 * Acts come as lines (`A <id> <what> …`, places as fractions) and are
 * answered with a [AppDisplay.KIND_ACTED] packet: the id, how it went
 * ([Outcome]), what's on the picture and the picture ([pack]).
 */
internal class AgentScreen(
    private val pkg: String,
    /** What isn't the app's but covers part of it now; empty when Android doesn't say. */
    private val covers: () -> List<Cover>,
    /** The package in front on the display, "" when nothing is, null when Android doesn't say. */
    private val front: () -> String?,
    /** Runs an input line on the display, as [InputServer] takes them. */
    private val input: (String) -> Unit,
    /** The display's size in pixels now. */
    private val size: () -> Pair<Int, Int>,
    /** The app's picture without what the given function finds once it's taken. */
    private val picture: (() -> List<Cover>) -> ByteArray?,
    /** What's on the window now; empty when Android doesn't say. */
    private val elements: () -> List<ScreenElement>,
    private val answer: (Int, Outcome, ByteArray) -> Unit,
    private val sleep: (Long) -> Unit = Thread::sleep,
) {
    enum class Outcome { PICTURE, OTHER_APP, CLOSED, FAILED }

    private val acts = java.util.concurrent.Executors.newSingleThreadExecutor { r ->
        Thread(r, "agent-screen").apply { isDaemon = true }
    }

    /** The app was in front once: an empty display means it closed, not that it's still opening. */
    private var seen = false

    fun line(line: String) {
        val parts = line.split(' ')
        val id = parts.getOrNull(1)?.toIntOrNull() ?: return
        acts.execute {
            val (outcome, picture, elements) = runCatching { act(parts.drop(2)) }.getOrElse {
                System.err.println("an agent's action failed: $it")
                nothing(Outcome.FAILED)
            }
            answer(id, outcome, if (picture == null) NOTHING else pack(elements, picture))
        }
    }

    fun stop() {
        acts.shutdownNow()
    }

    private fun nothing(why: Outcome): Triple<Outcome, ByteArray?, List<ScreenElement>> = Triple(why, null, emptyList())

    /** How it went, with the app's picture and what's on it when it did. */
    internal fun act(what: List<String>): Triple<Outcome, ByteArray?, List<ScreenElement>> {
        // Back gets out of what's in front, too; the rest needs the app there.
        val before = awaitFront()
        if (before != null && !(what.firstOrNull() == "back" && before == Outcome.OTHER_APP)) return nothing(before)
        when (what.firstOrNull()) {
            "look" -> {}
            "tap" -> {
                val (x, y) = place(what[1], what[2])
                if (covers().any { it.holds(x, y) }) return nothing(Outcome.OTHER_APP)
                input("D $x $y")
                sleep(if (what[3] == "1") LONG_PRESS_MS else TAP_MS)
                input("U $x $y")
            }
            "type" -> if (covers().any { it.focused }) {
                return nothing(Outcome.OTHER_APP)
            } else {
                input("T ${String(java.util.Base64.getDecoder().decode(what[1]), Charsets.UTF_8)}")
            }
            "scroll" -> {
                val (x, y) = place(what[1], what[2])
                if (covers().any { it.holds(x, y) }) return nothing(Outcome.OTHER_APP)
                input("S $x $y ${what[3].toFloat()} ${what[4].toFloat()}")
            }
            "back" -> input("K ${android.view.KeyEvent.KEYCODE_BACK}")
            else -> return nothing(Outcome.FAILED)
        }
        sleep(SETTLE_MS)
        awaitFront()?.let { return nothing(it) }
        // Before and after: something may come or go while it's taken.
        val hidden = covers().toMutableSet()
        val bytes = picture { hidden.apply { addAll(covers()) }.toList() } ?: return nothing(Outcome.FAILED)
        val on = elements()
        // Something came in front while it was taken: the picture may show it.
        if (front() != pkg) return nothing(awaitFront() ?: Outcome.OTHER_APP)
        val (w, h) = size()
        if (hidden.any { it.left <= 0 && it.top <= 0 && it.right >= w && it.bottom >= h }) return nothing(Outcome.OTHER_APP)
        return Triple(Outcome.PICTURE, bytes, (hidden.map { it.element(w, h) } + on).take(ScreenElements.MAX))
    }

    /** Null once the app has been in front for a moment; else why it isn't. */
    private fun awaitFront(): Outcome? {
        var steady = 0
        var other = 0
        var empty = 0
        repeat(OPEN_WAIT_MS / POLL_MS) {
            when (front()) {
                null -> return Outcome.FAILED
                pkg -> {
                    seen = true
                    other = 0
                    empty = 0
                    if (++steady >= STEADY_POLLS) return null
                }
                "" -> {
                    steady = 0
                    other = 0
                    if (seen && ++empty >= GONE_POLLS) return Outcome.CLOSED
                }
                else -> {
                    steady = 0
                    empty = 0
                    if (++other >= GONE_POLLS) return Outcome.OTHER_APP
                }
            }
            sleep(POLL_MS.toLong())
        }
        return if (seen) Outcome.OTHER_APP else Outcome.CLOSED
    }

    private fun place(x: String, y: String): Pair<Float, Float> {
        val (w, h) = size()
        return x.toFloat().coerceIn(0f, 1f) * (w - 1) to y.toFloat().coerceIn(0f, 1f) * (h - 1)
    }

    companion object {
        private val NOTHING = ByteArray(0)
        private const val TAP_MS = 60L
        private const val LONG_PRESS_MS = 700L

        /** What an action starts (a page sliding in, a list loading) has this long before the picture. */
        private const val SETTLE_MS = 700L
        private const val POLL_MS = 100
        private const val OPEN_WAIT_MS = 9_000
        private const val STEADY_POLLS = 3

        /** Something else in front, or nothing, for this long isn't a passing moment. */
        private const val GONE_POLLS = 10

        /** The picture's longer side: what the agents' models take without scaling it down themselves. */
        private const val MAX_SIDE = 1568

        /** Fits one frame to the PC (`mirror::MAX_PICTURE_BYTES`). */
        private const val MAX_BYTES = 900 * 1024
        private const val PICTURE_WAIT_MS = 2_000L
        private const val QUIET_MS = 150L

        /**
         * What a display of [w] × [h] shows, as a PNG (or a JPEG when that's
         * too big), with [hide]'s places painted over: [show] puts the display
         * on another surface, where its next frames come instead, and then back.
         */
        fun capture(w: Int, h: Int, hide: () -> List<Cover>, show: (Surface?) -> Unit): ByteArray? {
            val reader = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 3)
            var last: Image? = null
            try {
                show(reader.surface)
                val started = android.os.SystemClock.uptimeMillis()
                var changed = started
                while (true) {
                    val now = android.os.SystemClock.uptimeMillis()
                    val next = reader.acquireLatestImage()
                    if (next != null) {
                        last?.close()
                        last = next
                        changed = now
                    }
                    // The newest once it holds still, or after a while if it never does.
                    if (last != null && now - changed >= QUIET_MS) break
                    if (now - started >= PICTURE_WAIT_MS) break
                    Thread.sleep(10)
                }
                return last?.let { encode(it, w, h, hide()) }
            } finally {
                show(null)
                last?.close()
                reader.close()
            }
        }

        private fun encode(image: Image, w: Int, h: Int, hide: List<Cover>): ByteArray? {
            val plane = image.planes[0]
            val row = plane.rowStride / plane.pixelStride
            val whole = Bitmap.createBitmap(row, h, Bitmap.Config.ARGB_8888)
            whole.copyPixelsFromBuffer(plane.buffer)
            if (hide.isNotEmpty()) {
                val canvas = Canvas(whole)
                val paint = Paint().apply { color = Color.GRAY }
                for (c in hide) {
                    canvas.drawRect(c.left.toFloat(), c.top.toFloat(), c.right.toFloat(), c.bottom.toFloat(), paint)
                }
            }
            val (outW, outH) = fit(w, h)
            val cut = if (row == w) whole else Bitmap.createBitmap(whole, 0, 0, w, h)
            val small = if (outW == w && outH == h) cut else Bitmap.createScaledBitmap(cut, outW, outH, true)
            val formats = listOf(Bitmap.CompressFormat.PNG to 100) +
                listOf(85, 65, 45).map { Bitmap.CompressFormat.JPEG to it }
            return formats.firstNotNullOfOrNull { (format, quality) ->
                ByteArrayOutputStream().also { small.compress(format, quality, it) }.toByteArray()
                    .takeIf { it.size in 1..MAX_BYTES }
            }
        }

        /** [elements], then [picture], as they go to the app ([unpack]). */
        fun pack(elements: List<ScreenElement>, picture: ByteArray): ByteArray {
            val bytes = ByteArrayOutputStream(picture.size + 4096)
            DataOutputStream(bytes).apply {
                writeShort(elements.size)
                for (e in elements) {
                    writeUTF(e.role)
                    writeUTF(e.text)
                    writeUTF(e.state)
                    floatArrayOf(e.x, e.y, e.w, e.h).forEach { writeFloat(it) }
                }
                write(picture)
            }
            return bytes.toByteArray()
        }

        fun unpack(bytes: ByteArray, from: Int): Pair<List<ScreenElement>, ByteArray> {
            val input = DataInputStream(ByteArrayInputStream(bytes, from, bytes.size - from))
            val elements = List(input.readUnsignedShort()) {
                ScreenElement(
                    input.readUTF(), input.readUTF(), input.readUTF(),
                    input.readFloat(), input.readFloat(), input.readFloat(), input.readFloat(),
                )
            }
            return elements to input.readBytes()
        }

        internal fun fit(w: Int, h: Int): Pair<Int, Int> {
            val long = maxOf(w, h)
            if (long <= MAX_SIDE) return w to h
            return (w * MAX_SIDE / long).coerceAtLeast(1) to (h * MAX_SIDE / long).coerceAtLeast(1)
        }
    }
}
