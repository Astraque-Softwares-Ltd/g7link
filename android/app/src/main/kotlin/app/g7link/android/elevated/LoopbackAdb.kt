// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.annotation.SuppressLint
import android.os.Build
import io.github.muntashirakon.adb.AdbPairingRequiredException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import java.io.Closeable
import java.io.DataInputStream
import java.net.BindException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import javax.security.auth.x500.X500Principal
import kotlin.concurrent.thread

/**
 * Finds wireless debugging's ports on this phone without searching the
 * network. adbd listens on random ports in Linux's ephemeral range, which
 * the usual mDNS lookup finds; from Android 17 that lookup makes the system
 * ask the user to choose a device each time (local network protection), even
 * though the ports are on this phone. So the ports on 127.0.0.1 are tried
 * instead, which isn't the local network and asks nobody.
 *
 * While the user pairs a device, the code box on the screen listens on one
 * more port. It takes every connection that isn't a pairing for a wrong code
 * and closes after 20 of them, so each port is looked at once, by its
 * certificate, before adb's hello goes to any ([what]).
 */
internal object LoopbackAdb {
    const val HOST = "127.0.0.1"

    /** Where Linux picks listening ports nobody asked a number for. */
    private val EPHEMERAL = 32768..60999

    /** G7 Link's own fixed ports (LocalSend, USB), never adbd's. */
    private val OWN = 53317..53322

    private const val OPEN_MS = 50
    private const val ANSWER_MS = 500
    /** For a whole look at a port, however slowly it answers. */
    private const val LOOK_MS = 2_000L
    private const val SCANNERS = 32

    /** Whether to use this instead of mDNS: Android 17 and later (API 37). */
    fun preferred(): Boolean = Build.VERSION.SDK_INT >= 37

    /** What listens on a port of this phone. */
    enum class Listener {
        /** Wireless debugging, to connect to. */
        Debugging,
        /** Wireless debugging's open code box, to pair with. */
        CodeBox,
        Other,
    }

    /**
     * Ports that had a code box, and when ([System.nanoTime]). A search for
     * adbd, which repeats, leaves those alone for [CODE_BOX_MS], or until
     * nothing is there: something else may have the port by then.
     */
    private val codeBoxes = ConcurrentHashMap<Int, Long>()
    private const val CODE_BOX_MS = 60_000L

    private fun hadCodeBox(port: Int): Boolean =
        codeBoxes[port]?.let { System.nanoTime() - it < CODE_BOX_MS * 1_000_000 } == true

    /** The ports taken on 127.0.0.1 in the ephemeral range, except G7 Link's own. */
    suspend fun openPorts(): List<Int> = withContext(Dispatchers.IO) {
        val ports = EPHEMERAL.filterNot { it in OWN }
        coroutineScope {
            ports.chunked(ports.size / SCANNERS + 1)
                .map { chunk -> async { chunk.filter { isTaken(it) } } }
                .awaitAll()
                .flatten()
                .also { codeBoxes.keys.removeIf { !isTaken(it, whileListening = true) } }
        }
    }

    /**
     * Connects the usual way ([found], through mDNS), or else on 127.0.0.1
     * ([loopback]). adbd saying it no longer knows this phone isn't a miss:
     * it goes to the caller, so the user is asked to pair again.
     */
    suspend fun foundOrLoopback(
        found: suspend () -> Boolean,
        loopback: suspend () -> Boolean,
        onMissed: (Exception) -> Unit = {},
    ): Boolean {
        val connected = try {
            found()
        } catch (e: AdbPairingRequiredException) {
            throw e
        } catch (e: Exception) {
            onMissed(e)
            false
        }
        return connected || loopback()
    }

    /** Ports that answered as adbd does and then didn't start the helper. */
    private val doubted = ConcurrentHashMap.newKeySet<Int>()

    /** Tries [port] only after any other from now on: another app may be answering there. */
    fun doubt(port: Int) {
        doubted += port
    }

    /** adbd's port for connecting, among [open]. */
    suspend fun connectPort(open: List<Int>): Int? {
        doubted.retainAll(open.toSet())
        val (last, first) = open.filterNot(::hadCodeBox).partition { it in doubted }
        return find(first, Listener.Debugging) ?: find(last, Listener.Debugging)
    }

    /** The port of the code box on the screen, among [open]; null when none is open. */
    suspend fun codeBoxPort(open: List<Int>): Int? = find(open, Listener.CodeBox)

    private suspend fun find(ports: List<Int>, wanted: Listener): Int? = withContext(Dispatchers.IO) {
        coroutineScope {
            ports.map { port -> async { port.takeIf { what(it) == wanted } } }.awaitAll().firstNotNullOfOrNull { it }
        }
    }

    /**
     * What listens on [port]; null when nothing does. A code box speaks TLS
     * from the first byte, with a certificate of its own, and adbd speaks adb.
     * So TLS comes first, and adb's hello only goes where there is none.
     */
    fun what(port: Int): Listener? {
        val certificate = try {
            certificateAt(port)
        } catch (_: java.io.IOException) {
            return null
        }
        return when {
            certificate == null -> if (answersLikeAdbd(port)) Listener.Debugging else Listener.Other
            isCodeBox(certificate) -> Listener.CodeBox.also { codeBoxes[port] = System.nanoTime() }
            else -> Listener.Other
        }
    }

    /**
     * The certificate a TLS server on [port] shows, or null when it isn't one.
     * The greeting ends there. Throws when nothing accepts the connection.
     */
    private fun certificateAt(port: Int): X509Certificate? {
        val look = Look()
        val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(look), null) }
        Socket().use { socket ->
            socket.connect(InetSocketAddress(HOST, port), OPEN_MS)
            socket.soTimeout = ANSWER_MS
            closingAfter(LOOK_MS, socket) {
                runCatching {
                    (tls.socketFactory.createSocket(socket, HOST, port, true) as SSLSocket).startHandshake()
                }
            }
        }
        return look.certificate
    }

    /** Keeps the certificate it is shown, and trusts none. */
    @SuppressLint("CustomX509TrustManager")
    private class Look : X509TrustManager {
        @Volatile var certificate: X509Certificate? = null

        override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
            certificate = chain?.firstOrNull()
            throw CertificateException("only looking")
        }

        override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
            throw CertificateException("only looking")
        }

        override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
    }

    /** Whether [certificate] is the one Android makes for each code box, on every phone. */
    private fun isCodeBox(certificate: X509Certificate): Boolean {
        val names = certificate.subjectX500Principal.getName(X500Principal.RFC2253).split(',')
        return "CN=Adb" in names && "O=Android" in names
    }

    private val closer = ScheduledThreadPoolExecutor(1) { run ->
        Thread(run, "adb-close").apply { isDaemon = true }
    }

    /** Runs [block], closing [socket] under it after [timeoutMs]: a read that waits on it ends then. */
    private fun <T> closingAfter(timeoutMs: Long, socket: Socket, block: () -> T): T {
        val close = closer.schedule({ runCatching { socket.close() } }, timeoutMs, TimeUnit.MILLISECONDS)
        try {
            return block()
        } finally {
            close.cancel(false)
        }
    }

    /**
     * Runs [attempt] with a port of its own that passes everything on to
     * [port], and ends it after [timeoutMs] by closing that: the adb library
     * opens its own socket, waits on it without a limit, and would keep its
     * thread until the other side goes away. Throws [SocketTimeoutException] then.
     */
    fun <T> limited(port: Int, timeoutMs: Long, attempt: (Int) -> T): T {
        val relay = Relay(port)
        val end = closer.schedule({ relay.timeOut() }, timeoutMs, TimeUnit.MILLISECONDS)
        try {
            return attempt(relay.port)
        } catch (e: Exception) {
            if (relay.timedOut) throw SocketTimeoutException("no answer in $timeoutMs ms").apply { initCause(e) }
            throw e
        } finally {
            end.cancel(false)
            relay.close()
        }
    }

    /** Passes the one connection made to [port] on to [to]. */
    private class Relay(private val to: Int) : Closeable {
        private val door = ServerSocket(0, 1, InetAddress.getByName(HOST))
        private val open = mutableListOf<Closeable>(door)
        private var closed = false
        @Volatile var timedOut = false
            private set
        val port: Int get() = door.localPort

        init {
            thread(isDaemon = true, name = "adb-relay") {
                runCatching {
                    val here = keep(door.accept())
                    val there = keep(Socket())
                    there.connect(InetSocketAddress(HOST, to), OPEN_MS)
                    thread(isDaemon = true, name = "adb-relay-back") { pass(there, here) }
                    pass(here, there)
                }.onFailure { close() }
            }
        }

        /** [socket], closed with the rest; at once when they are already. */
        private fun keep(socket: Socket): Socket {
            synchronized(open) {
                open.add(socket)
                if (closed) socket.close()
            }
            return socket
        }

        /** Copies until [from] ends, however it does, then says so to [to]. */
        private fun pass(from: Socket, to: Socket) {
            runCatching { from.getInputStream().copyTo(to.getOutputStream()) }
            runCatching { to.shutdownOutput() }
        }

        fun timeOut() {
            timedOut = true
            close()
        }

        override fun close() {
            synchronized(open) {
                closed = true
                open.forEach { runCatching { it.close() } }
            }
        }
    }

    /**
     * Whether something holds [port], by trying to take it. Android reports
     * every connect() to the system, so connecting to the whole range floods
     * its binder and other apps start failing. Binding reports nothing.
     * [whileListening] leaves out a port that only has old connections left.
     */
    private fun isTaken(port: Int, whileListening: Boolean = false): Boolean = try {
        ServerSocket().use {
            it.reuseAddress = whileListening
            it.bind(InetSocketAddress(HOST, port), 1)
        }
        false
    } catch (_: BindException) {
        true
    } catch (_: java.io.IOException) {
        false
    }

    /** Sends adb's opening CNXN message and checks the reply is adb's. */
    private fun answersLikeAdbd(port: Int): Boolean = runCatching {
        Socket().use { socket ->
            socket.connect(InetSocketAddress(HOST, port), ANSWER_MS)
            socket.soTimeout = ANSWER_MS
            closingAfter(LOOK_MS, socket) {
                socket.getOutputStream().apply {
                    write(hello())
                    flush()
                }
                val header = ByteArray(HEADER_BYTES)
                DataInputStream(socket.getInputStream()).readFully(header)
                isAdbReply(header)
            }
        }
    }.getOrDefault(false)

    private const val HEADER_BYTES = 24
    private const val A_CNXN = 0x4e584e43
    private const val A_AUTH = 0x48545541
    private const val A_STLS = 0x534c5453
    private const val VERSION = 0x01000001
    private const val MAX_DATA = 256 * 1024

    /** adb's CNXN message (`host::`), as a client sends it first. */
    internal fun hello(): ByteArray {
        val payload = "host::\u0000".toByteArray(Charsets.US_ASCII)
        val checksum = payload.sumOf { it.toInt() and 0xff }
        return ByteBuffer.allocate(HEADER_BYTES + payload.size).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(A_CNXN)
            .putInt(VERSION)
            .putInt(MAX_DATA)
            .putInt(payload.size)
            .putInt(checksum)
            .putInt(A_CNXN.inv())
            .put(payload)
            .array()
    }

    /** Whether a 24-byte message header is adbd answering a hello. */
    internal fun isAdbReply(header: ByteArray): Boolean {
        if (header.size < HEADER_BYTES) return false
        val fields = ByteBuffer.wrap(header).order(ByteOrder.LITTLE_ENDIAN)
        val command = fields.getInt(0)
        val magic = fields.getInt(20)
        return command in setOf(A_STLS, A_AUTH, A_CNXN) && magic == command.inv()
    }
}
