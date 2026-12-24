// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.InputServer.PKG
import app.g7link.android.elevated.InputServer.controlOut
import app.g7link.android.elevated.InputServer.isReadableImageUri
import java.lang.reflect.Method

/** The clipboard as the shell sees it: what's copied goes to the app, and what a PC sends goes on it. */
internal object ShellClipboard {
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
    internal fun clearClipboard(rest: String) {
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

    internal fun setClipboard(rest: String) {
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
    internal fun startClipboardWatcher() {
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

    /** Streams the image copied last, read as the shell (`content read`). */
    internal fun streamCopiedImage(out: java.io.OutputStream) {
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
}
