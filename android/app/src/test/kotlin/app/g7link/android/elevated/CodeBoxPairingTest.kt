// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.CodeBoxPairing.Outcome
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.EOFException
import java.io.IOException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLException

/** Which answer a typed code gets, whatever else listens on the phone. */
class CodeBoxPairingTest {
    private fun pair(
        withinMs: Long = 2_000,
        find: () -> Int? = { BOX },
        isOpen: (Int) -> Boolean = { true },
        attempt: (Int) -> Throwable? = { null },
    ): Outcome = runBlocking { CodeBoxPairing.pair(withinMs, everyMs = 5, find, isOpen, attempt) }

    @Test
    fun onlyAWholeCodeCounts() {
        assertEquals("012345", CodeBoxPairing.code("012345"))
        assertEquals("012345", CodeBoxPairing.code(" 012 345\n"))
        assertEquals("012345", CodeBoxPairing.code("\u0660\u0661\u0662\u0663\u0664\u0665"))
        assertNull(CodeBoxPairing.code("01234"))
        assertNull(CodeBoxPairing.code("0123456"))
        assertNull(CodeBoxPairing.code("abc"))
        assertNull(CodeBoxPairing.code(""))
    }

    @Test
    fun itKeepsLookingForTheBox() {
        var looked = 0
        val tried = mutableListOf<Int>()
        val outcome = pair(find = { if (++looked < 4) null else BOX }, attempt = { tried += it; null })
        assertEquals(Outcome.Paired, outcome)
        assertEquals(listOf(BOX), tried)
    }

    @Test
    fun withoutABoxTheCodeIsntWrong() {
        assertEquals(
            Outcome.NoCodeBox,
            pair(withinMs = 50, find = { null }, attempt = { error("nothing to pair with") }),
        )
    }

    @Test
    fun oneLookHappensEvenWithoutTime() {
        assertEquals(Outcome.Paired, pair(withinMs = 0))
    }

    @Test
    fun onlyAnOpenBoxRefusesACode() {
        assertEquals(Outcome.WrongCode, pair(attempt = { EOFException() }))
        assertEquals(Outcome.WrongCode, pair(attempt = { IOException("Exchanging message wasn't successful.") }))
        assertEquals(Outcome.NoCodeBox, pair(attempt = { EOFException() }, isOpen = { false }))
        assertEquals(Outcome.NoCodeBox, pair(attempt = { SocketTimeoutException() }, isOpen = { false }))
    }

    @Test
    fun otherTroubleIsntTheCodes() {
        for (problem in listOf(SSLException("no TLS"), SocketTimeoutException(), IllegalStateException(), NoSuchMethodError())) {
            assertEquals("$problem", Outcome.Failed, pair(attempt = { problem }))
        }
    }

    private companion object {
        const val BOX = 38_701
    }
}
