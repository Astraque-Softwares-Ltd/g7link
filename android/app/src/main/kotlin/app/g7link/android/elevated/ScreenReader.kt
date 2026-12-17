// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.accessibilityservice.AccessibilityServiceInfo
import android.annotation.SuppressLint
import android.app.UiAutomation
import android.graphics.Rect
import android.os.Build
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo

/** Something on an app's window an agent can tap or read. Places are fractions of the window. */
internal data class ScreenElement(
    val role: String,
    val text: String,
    val state: String,
    val x: Float,
    val y: Float,
    val w: Float,
    val h: Float,
)

/** A view, as Android describes it to accessibility services, with what's in it. */
internal class ScreenNode(
    /** The class it says it is: "android.widget.Button". */
    val kind: String = "",
    val text: String = "",
    val description: String = "",
    val hint: String = "",
    val left: Int = 0,
    val top: Int = 0,
    val right: Int = 0,
    val bottom: Int = 0,
    /** It takes taps. */
    val taps: Boolean = false,
    val edits: Boolean = false,
    val scrolls: Boolean = false,
    /** Null when it isn't one to check. */
    val checked: Boolean? = null,
    val selected: Boolean = false,
    val focused: Boolean = false,
    val enabled: Boolean = true,
    /** Its text is never told. */
    val password: Boolean = false,
    val children: List<ScreenNode> = emptyList(),
)

/** A window on a display; [pkg] is null when nobody says whose. */
internal class ScreenWindow(val pkg: String?, val layer: Int, val place: Cover) {
    companion object {
        /** The places of the windows over [pkg]'s lowest that aren't its own. */
        fun covers(windows: List<ScreenWindow>, pkg: String): List<Cover> {
            val app = windows.filter { it.pkg == pkg }.minOfOrNull { it.layer } ?: return emptyList()
            return windows.filter { it.pkg != pkg && it.layer > app }.map { it.place }
        }
    }
}

/** Turns views into what's worth telling: what can be used, and what can be read. */
internal object ScreenElements {
    const val MAX = 120
    private const val MAX_TEXT = 120

    /** Of [roots], the app's windows of [w] × [h] pixels, in the app's own order. */
    fun of(roots: List<ScreenNode>, w: Int, h: Int): List<ScreenElement> {
        val found = ArrayList<ScreenElement>()
        if (w > 0 && h > 0) roots.forEach { walk(it, said = "", w, h, found) }
        return found
    }

    /** [said]: the name of what [node] is in, which its own words may be part of. */
    private fun walk(node: ScreenNode, said: String, w: Int, h: Int, found: MutableList<ScreenElement>) {
        if (found.size >= MAX) return
        val used = node.taps || node.edits || node.checked != null
        // A card or a row is named by the words in it, which then aren't told again.
        val text = ownText(node).ifEmpty { if (used && !node.edits) words(node) else "" }
        if (used || node.scrolls || (text.isNotEmpty() && text !in said)) {
            element(node, text, w, h)?.let { found += it }
        }
        val name = if (used && text.isNotEmpty()) text else said
        node.children.forEach { walk(it, name, w, h, found) }
    }

    private fun ownText(node: ScreenNode): String = when {
        // What was typed is the field's, whatever it's called; a password stays there.
        node.password -> node.hint.ifBlank { node.description }
        node.edits -> node.text.ifBlank { node.hint.ifBlank { node.description } }
        else -> node.text.ifBlank { node.description }
    }.trim()

    /** The words inside [node], but not those of something in it that can be used by itself. */
    private fun words(node: ScreenNode): String {
        val words = StringBuilder()
        fun gather(at: ScreenNode) {
            for (child in at.children) {
                if (words.length >= MAX_TEXT) return
                if (child.taps || child.edits || child.checked != null) continue
                val text = ownText(child)
                if (text.isNotEmpty()) words.append(if (words.isEmpty()) "" else ", ").append(text)
                gather(child)
            }
        }
        gather(node)
        return words.toString()
    }

    private fun element(node: ScreenNode, text: String, w: Int, h: Int): ScreenElement? {
        val left = node.left.coerceIn(0, w)
        val top = node.top.coerceIn(0, h)
        val width = node.right.coerceIn(0, w) - left
        val height = node.bottom.coerceIn(0, h) - top
        if (width <= 0 || height <= 0) return null
        val state = listOfNotNull(
            "empty".takeIf { node.edits && !node.password && node.text.isBlank() },
            "password".takeIf { node.password },
            node.checked?.let { if (it) "checked" else "not checked" },
            "selected".takeIf { node.selected },
            "focused".takeIf { node.focused },
            "disabled".takeIf { !node.enabled },
        )
        return ScreenElement(
            role(node), cut(text), state.joinToString(", "),
            left.toFloat() / w, top.toFloat() / h, width.toFloat() / w, height.toFloat() / h,
        )
    }

    private fun role(node: ScreenNode): String {
        val name = node.kind.substringAfterLast('.')
        return when {
            node.edits -> "field"
            name.endsWith("Switch") || name.endsWith("SwitchCompat") || name.endsWith("ToggleButton") -> "switch"
            name.endsWith("RadioButton") -> "radio"
            node.checked != null -> "checkbox"
            name.endsWith("SeekBar") -> "slider"
            node.taps -> "button"
            node.scrolls -> "list"
            name.endsWith("Image") || name.endsWith("ImageView") -> "image"
            else -> "text"
        }
    }

    /** At most [MAX_TEXT] characters of valid text: half of a pair (an emoji cut in two) can't be sent. */
    private fun cut(text: String): String {
        val short = text.take(MAX_TEXT).let { if (it.lastOrNull()?.isHighSurrogate() == true) it.dropLast(1) else it }
        return String(short.toByteArray(Charsets.UTF_8), Charsets.UTF_8)
    }
}

/**
 * Reads what's on an app window, in the shell-side helper, the way Android's
 * own `uiautomator` does. Connected while an agent uses a window and no
 * longer, beside the phone's accessibility services, which keep running.
 * Only one program can be at a time: while another is, or if Android refuses,
 * there's no list and the agent has the picture alone.
 */
@SuppressLint("PrivateApi", "DiscouragedPrivateApi", "BlockedPrivateApi", "SoonBlockedPrivateApi")
internal class ScreenReader {
    private val looper = HandlerThread("agent-reader").apply { start() }
    private val lock = Any()
    private var connected: UiAutomation? = null
    private var closed = false

    init {
        // Off the agent's thread: its first look doesn't wait for this.
        Thread({
            runCatching { connect() }.onFailure {
                System.err.println("what's on the app can't be read: ${it.cause ?: it}")
            }
        }, "agent-reader-connect").apply { isDaemon = true }.start()
    }

    private fun connect() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val made = UiAutomation::class.java
            .getDeclaredConstructor(Looper::class.java, Class.forName("android.app.IUiAutomationConnection"))
            .apply { isAccessible = true }
            .newInstance(looper.looper, Class.forName("android.app.UiAutomationConnection").getDeclaredConstructor().newInstance())
        UiAutomation::class.java.getMethod("connect", Int::class.javaPrimitiveType)
            .invoke(made, UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        made.serviceInfo = made.serviceInfo.apply {
            // Told of no app's events but those that keep what's read here up to date.
            eventTypes = 0
            flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
        }
        val late = synchronized(lock) {
            if (!closed) connected = made
            closed
        }
        if (late) disconnect(made)
    }

    fun close() {
        val was = synchronized(lock) {
            closed = true
            connected.also { connected = null }
        }
        was?.let(::disconnect)
        looper.quitSafely()
    }

    private fun disconnect(automation: UiAutomation) {
        runCatching { UiAutomation::class.java.getMethod("disconnect").invoke(automation) }
            .onFailure { System.err.println("the reader didn't stop: ${it.cause ?: it}") }
    }

    /** The windows on [display] as they are now, not as they were last read. */
    private fun windows(automation: UiAutomation, display: Int): List<AccessibilityWindowInfo> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.windowsOnAllDisplays.get(display).orEmpty()
    }

    /** What covers [pkg] on [display] and isn't its own. Empty when that can't be read. */
    fun covers(display: Int, pkg: String): List<Cover> {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return emptyList()
        val automation = synchronized(lock) { connected } ?: return emptyList()
        return runCatching {
            ScreenWindow.covers(
                windows(automation, display).map { window ->
                    val box = Rect().also(window::getBoundsInScreen)
                    ScreenWindow(
                        // A busy app's window may not answer: only Android's own kinds are another's then.
                        pkg = window.root?.packageName?.toString()
                            ?: pkg.takeIf { window.type == AccessibilityWindowInfo.TYPE_APPLICATION },
                        layer = window.layer,
                        place = Cover(box.left, box.top, box.right, box.bottom, window.isFocused),
                    )
                },
                pkg,
            )
        }.onFailure { System.err.println("what's over the app isn't known: $it") }.getOrDefault(emptyList())
    }

    /** What [pkg] shows on [display], of [w] × [h] pixels. Empty when that can't be read. */
    fun read(display: Int, pkg: String, w: Int, h: Int): List<ScreenElement> {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return emptyList()
        val automation = synchronized(lock) { connected } ?: return emptyList()
        return runCatching {
            val windows = windows(automation, display)
            // A dialog covers the window it's over: only what's on top can be used.
            val front = windows.filter { it.isFocused }.maxOfOrNull { it.layer } ?: Int.MIN_VALUE
            val budget = Budget(SystemClock.uptimeMillis() + READ_MS)
            val roots = windows
                .filter { it.layer >= front }
                .mapNotNull { it.root }
                .filter { it.packageName?.toString() == pkg }
                .mapNotNull { node(it, budget, depth = 0) }
            ScreenElements.of(roots, w, h)
        }.onFailure { System.err.println("what's on the app wasn't read: $it") }.getOrDefault(emptyList())
    }

    private class Budget(val until: Long, var nodes: Int = MAX_NODES)

    private fun node(from: AccessibilityNodeInfo, budget: Budget, depth: Int): ScreenNode? {
        if (!from.isVisibleToUser || depth > MAX_DEPTH) return null
        if (--budget.nodes < 0 || SystemClock.uptimeMillis() > budget.until) return null
        val box = Rect().also(from::getBoundsInScreen)
        val hinting = from.isShowingHintText
        @Suppress("DEPRECATION")
        return ScreenNode(
            kind = from.className?.toString().orEmpty(),
            text = if (hinting || from.isPassword) "" else from.text?.toString().orEmpty(),
            description = from.contentDescription?.toString().orEmpty(),
            hint = from.hintText?.toString().orEmpty(),
            left = box.left,
            top = box.top,
            right = box.right,
            bottom = box.bottom,
            taps = from.isClickable || from.isLongClickable,
            edits = from.isEditable,
            scrolls = from.isScrollable,
            checked = if (from.isCheckable) from.isChecked else null,
            selected = from.isSelected,
            focused = from.isFocused,
            enabled = from.isEnabled,
            password = from.isPassword,
            children = (0 until from.childCount).mapNotNull { at -> from.getChild(at)?.let { node(it, budget, depth + 1) } },
        )
    }

    private companion object {
        /** A page with a long list, say; what comes after isn't told. */
        const val MAX_NODES = 1_500
        const val MAX_DEPTH = 80
        const val READ_MS = 1_500L
    }
}
