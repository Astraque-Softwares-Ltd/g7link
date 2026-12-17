// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class AppSoundTest {
    private val log = mutableListOf<String>()
    private val apps = OpenApps()

    /** Sound that is [level] all through; it fails after [reads] of them. */
    private inner class Fake(uids: Set<Int>, private val level: Byte = 7, private var reads: Int = Int.MAX_VALUE) : AppCapture {
        init {
            log += "open $uids"
        }

        override fun read(into: ByteArray): Int {
            if (reads-- <= 0) return -1
            into.fill(level)
            return into.size
        }

        override fun follow(uids: Set<Int>) {
            log += "follow $uids"
        }

        override fun close() {
            log += "close"
        }
    }

    /** The PC: does [steps] in turn after each packet, then stops listening. */
    private inner class Pc(private vararg val steps: () -> Unit) : OutputStream() {
        val heard = mutableListOf<Byte>()

        override fun write(b: Int) = fail("a byte at a time")

        override fun write(b: ByteArray, off: Int, len: Int) {
            assertEquals(AppSoundStream.PACKET_BYTES, len)
            if (heard.size > steps.size) throw IOException("the PC stopped listening")
            heard += b[off]
            steps.getOrNull(heard.size - 1)?.invoke()
        }
    }

    private fun stream(pc: Pc, open: (Set<Int>) -> AppCapture? = { Fake(it) }) {
        try {
            AppSoundStream(apps::now, open) {}.run(pc)
            fail("it ends when the PC stops listening")
        } catch (_: IOException) {
        }
    }

    @Test
    fun `the same app in two windows stays until both close`() {
        apps.opened(10_001)
        apps.opened(10_001)
        apps.opened(10_002)
        apps.closed(10_001)
        assertEquals(setOf(10_001, 10_002), apps.now)
        apps.closed(10_001)
        assertEquals(setOf(10_002), apps.now)
        apps.closed(10_001)
        assertEquals(setOf(10_002), apps.now)
    }

    @Test
    fun `nothing is captured before an app is open, and after the last one closed`() {
        val pc = Pc({}, { apps.opened(10_001) }, {}, { apps.closed(10_001) }, {})
        stream(pc)
        assertEquals(listOf<Byte>(0, 0, 7, 7, 0, 0), pc.heard)
        assertEquals(listOf("open [10001]", "close"), log)
    }

    @Test
    fun `an app that opens or closes changes the same capture`() {
        apps.opened(10_001)
        stream(Pc({ apps.opened(10_002) }, {}, { apps.closed(10_001) }, {}))
        assertEquals(
            listOf("open [10001]", "follow [10001, 10002]", "follow [10002]", "close"),
            log,
        )
    }

    @Test
    fun `it's opened again for the apps of that moment when it can't change`() {
        apps.opened(10_001)
        var opened = 0
        val pc = Pc({}, { apps.opened(10_002) }, {})
        stream(pc) { uids -> Fake(uids, reads = if (opened++ == 0) 2 else Int.MAX_VALUE) }
        assertEquals("open [10001]", log.first())
        assertTrue(log.contains("open [10001, 10002]"))
        assertEquals("close", log.last())
        assertEquals(log.count { it.startsWith("open") }, log.count { it == "close" })
    }

    @Test
    fun `it says when Android can't, so the sound can come another way`() {
        apps.opened(10_001)
        val out = ByteArrayOutputStream()
        assertFalse(AppSoundStream(apps::now, { null }) {}.run(out))
        assertFalse("never heard, however often", AppSoundStream(apps::now, { Fake(it, reads = 0) }) {}.run(out))
        assertEquals(0, out.size())
        assertTrue("it worked once", AppSoundStream(apps::now, { Fake(it, reads = 1).takeIf { log.count { l -> l.startsWith("open") } < 5 } }) {}.run(out))
    }

    @Test
    fun `the set only changes when an app does`() {
        apps.opened(10_001)
        val before = apps.now
        apps.closed(10_777)
        assertSame(before, apps.now)
    }
}
