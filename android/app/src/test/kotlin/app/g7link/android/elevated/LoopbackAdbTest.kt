// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.DataInputStream
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.security.KeyStore
import java.util.concurrent.atomic.AtomicInteger
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import kotlin.concurrent.thread

class LoopbackAdbTest {
    /** Nothing of the last test listens any more, so its code boxes are forgotten. */
    @Before
    fun startAfresh() {
        runBlocking { LoopbackAdb.openPorts() }
    }

    private fun header(command: Int, magic: Int = command.inv()): ByteArray =
        ByteBuffer.allocate(24).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(command).putInt(0).putInt(0).putInt(0).putInt(0).putInt(magic)
            .array()

    @Test
    fun helloIsAnAdbConnectMessage() {
        val hello = LoopbackAdb.hello()
        val fields = ByteBuffer.wrap(hello).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("CNXN", String(hello, 0, 4, Charsets.US_ASCII))
        assertEquals(fields.getInt(0).inv(), fields.getInt(20))
        assertEquals(hello.size - 24, fields.getInt(12))
        assertEquals("host::\u0000", String(hello, 24, hello.size - 24, Charsets.US_ASCII))
    }

    @Test
    fun onlyAdbRepliesCount() {
        assertTrue(LoopbackAdb.isAdbReply(header(0x534c5453))) // STLS: wireless debugging wants TLS
        assertTrue(LoopbackAdb.isAdbReply(header(0x48545541))) // AUTH
        assertFalse(LoopbackAdb.isAdbReply(header(0x534c5453, magic = 0)))
        assertFalse(LoopbackAdb.isAdbReply("HTTP/1.1 400 Bad Request\r\n".toByteArray()))
        assertFalse(LoopbackAdb.isAdbReply(ByteArray(3)))
    }

    /** A loopback server on a port in the range adbd uses, which handles each client with [serve]. */
    private fun serving(serve: (Socket) -> Unit): ServerSocket {
        val socket = (40_000..50_000).asSequence()
            .mapNotNull { runCatching { ServerSocket(it, 4, InetAddress.getByName(LoopbackAdb.HOST)) }.getOrNull() }
            .first()
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { client.use { runCatching { serve(it) } } }
            }
        }
        return socket
    }

    /** One that answers like adbd: [reply] to adb's hello, and nothing to anything else. */
    private fun server(reply: ByteArray): ServerSocket = serving {
        val hello = ByteArray(24)
        DataInputStream(it.getInputStream()).readFully(hello)
        if (String(hello, 0, 4, Charsets.US_ASCII) == "CNXN") {
            it.getOutputStream().write(reply)
            it.getOutputStream().flush()
        }
    }

    /** A TLS server whose certificate says it's [name]; [connections] counts who came. */
    private fun tlsServer(name: String, connections: AtomicInteger = AtomicInteger()): ServerSocket {
        val folder = Files.createTempDirectory("g7link-codebox").toFile()
        val context = try {
            val store = folder.resolve("store.p12")
            val made = ProcessBuilder(
                System.getProperty("java.home") + "/bin/keytool", "-genkeypair", "-keyalg", "EC", "-dname", name,
                "-alias", "box", "-storetype", "PKCS12", "-storepass", PASSWORD, "-keystore", store.path,
            ).redirectErrorStream(true).start()
            made.inputStream.readBytes()
            check(made.waitFor() == 0)
            val keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            keys.init(
                KeyStore.getInstance("PKCS12").apply { store.inputStream().use { load(it, PASSWORD.toCharArray()) } },
                PASSWORD.toCharArray(),
            )
            SSLContext.getInstance("TLS").apply { init(keys.keyManagers, null, null) }
        } finally {
            folder.deleteRecursively()
        }
        return serving {
            connections.incrementAndGet()
            val tls = context.socketFactory.createSocket(it, LoopbackAdb.HOST, it.port, true) as SSLSocket
            tls.useClientMode = false
            tls.startHandshake()
            tls.inputStream.read()
        }
    }

    @Test
    fun findsTheServerThatAnswersLikeAdbd() = runBlocking {
        server(header(0x534c5453)).use { adbd ->
            server("HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n".toByteArray()).use { other ->
                assertEquals(adbd.localPort, LoopbackAdb.connectPort(listOf(other.localPort, adbd.localPort)))
                assertNull(LoopbackAdb.connectPort(listOf(other.localPort)))
                assertTrue(LoopbackAdb.openPorts().containsAll(listOf(adbd.localPort, other.localPort)))
            }
        }
    }

    @Test
    fun `a port that didn't start the helper is tried last`() = runBlocking {
        server(header(0x534c5453)).use { first ->
            server(header(0x534c5453)).use { second ->
                LoopbackAdb.doubt(first.localPort)
                assertEquals(second.localPort, LoopbackAdb.connectPort(listOf(first.localPort, second.localPort)))
                LoopbackAdb.doubt(first.localPort)
                assertEquals("the only one there", first.localPort, LoopbackAdb.connectPort(listOf(first.localPort)))
            }
        }
    }

    @Test
    fun `the code box is known by its certificate`() = runBlocking {
        server(header(0x534c5453)).use { adbd ->
            tlsServer(CODE_BOX).use { box ->
                tlsServer("CN=localhost, O=Someone").use { other ->
                    val ports = listOf(adbd.localPort, other.localPort, box.localPort)
                    assertEquals(box.localPort, LoopbackAdb.codeBoxPort(ports))
                    assertEquals(adbd.localPort, LoopbackAdb.connectPort(ports))
                    assertNull(LoopbackAdb.codeBoxPort(listOf(adbd.localPort, other.localPort)))
                    assertEquals(LoopbackAdb.Listener.Other, LoopbackAdb.what(other.localPort))
                }
            }
        }
    }

    @Test
    fun `a search for adbd leaves a known code box alone`() = runBlocking {
        val connections = AtomicInteger()
        tlsServer(CODE_BOX, connections).use { box ->
            assertEquals(box.localPort, LoopbackAdb.codeBoxPort(LoopbackAdb.openPorts()))
            val before = connections.get()
            assertNull(LoopbackAdb.connectPort(listOf(box.localPort)))
            assertEquals(before, connections.get())
        }
        // Once it's gone, its port is like any other.
        LoopbackAdb.openPorts()
        server(header(0x534c5453)).use { adbd ->
            assertEquals(adbd.localPort, LoopbackAdb.connectPort(listOf(adbd.localPort)))
        }
    }

    @Test
    fun `a port nobody listens on has no listener`() {
        // Bound but not listening: the port is refused and nothing else can take it meanwhile.
        Socket().use {
            it.bind(InetSocketAddress(LoopbackAdb.HOST, 0))
            assertNull(LoopbackAdb.what(it.localPort))
        }
    }

    @Test
    fun `a port that never answers is something else, and soon`() {
        serving { it.getInputStream().copyTo(java.io.OutputStream.nullOutputStream()) }.use { silent ->
            val started = System.nanoTime()
            assertEquals(LoopbackAdb.Listener.Other, LoopbackAdb.what(silent.localPort))
            assertTrue((System.nanoTime() - started) / 1_000_000 < 5_000)
        }
    }

    private fun connected(port: Int): Socket =
        Socket().apply { connect(InetSocketAddress(LoopbackAdb.HOST, port), 1_000) }

    @Test
    fun `an attempt reaches the port it's for`() {
        serving { it.getInputStream().copyTo(it.getOutputStream()) }.use { echo ->
            val answer = LoopbackAdb.limited(echo.localPort, 5_000) { port ->
                connected(port).use {
                    it.getOutputStream().write("hello".toByteArray())
                    it.shutdownOutput()
                    String(it.getInputStream().readBytes())
                }
            }
            assertEquals("hello", answer)
        }
    }

    @Test
    fun `an attempt without an answer ends at its limit`() {
        serving { Thread.sleep(20_000) }.use { silent ->
            val started = System.nanoTime()
            val problem = runCatching {
                LoopbackAdb.limited(silent.localPort, 300) { port ->
                    // As the adb library waits: with no limit of its own.
                    connected(port).use { DataInputStream(it.getInputStream()).readFully(ByteArray(1)) }
                }
            }.exceptionOrNull()
            assertTrue("$problem", problem is SocketTimeoutException)
            assertTrue((System.nanoTime() - started) / 1_000_000 < 5_000)
        }
    }

    @Test
    fun `an attempt the other side hangs up on fails as that`() {
        serving {}.use { closing ->
            val problem = runCatching {
                LoopbackAdb.limited(closing.localPort, 5_000) { port ->
                    connected(port).use { DataInputStream(it.getInputStream()).readFully(ByteArray(1)) }
                }
            }.exceptionOrNull()
            assertTrue("$problem", problem is IOException && problem !is SocketTimeoutException)
        }
    }

    private companion object {
        /** As Android makes it for every code box. */
        const val CODE_BOX = "C=US, O=Android, CN=Adb"
        const val PASSWORD = "only-for-this-test"
    }
}
