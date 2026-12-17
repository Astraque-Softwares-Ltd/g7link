// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.concurrent.thread

class HelperProofTest {
    private val token = "0123456789abcdef".repeat(3)
    private val later = "fedcba9876543210".repeat(3)

    @Test
    fun `a helper that proved itself is taken once`() {
        assertTrue(HelperProof.offer(HelperProof.of(40_001, token)))
        assertTrue(HelperProof.await(40_001, token, 0))
        // Its port may be another app's by now.
        assertFalse(HelperProof.await(40_001, token, 0))
    }

    @Test
    fun `a proof counts only for its own port and start`() {
        assertTrue(HelperProof.offer(HelperProof.of(40_002, token)))
        assertFalse(HelperProof.await(40_003, token, 0))
        assertFalse(HelperProof.await(40_002, later, 0))
        assertTrue(HelperProof.await(40_002, token, 0))
    }

    @Test
    fun `it is waited for`() {
        val helper = thread {
            Thread.sleep(50)
            HelperProof.offer(HelperProof.of(40_004, token))
        }
        assertTrue(HelperProof.await(40_004, token, 5_000))
        helper.join()
    }

    @Test
    fun `the secret part of the token isn't sent`() {
        val proof = HelperProof.of(40_005, "a".repeat(16) + "b".repeat(32))
        assertFalse(proof.contains('b'))
    }

    @Test
    fun `anything else isn't a proof`() {
        for (other in listOf("", "40006", "40006:", "40006:abc", "0:${token.take(16)}", "70000:${token.take(16)}", "x:${token.take(16)}")) {
            assertFalse(other, HelperProof.offer(other))
        }
        assertFalse(HelperProof.await(40_006, "", 0))
    }
}
