// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import kotlinx.coroutines.delay
import java.io.IOException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLException

/** Pairing with the code box Wireless debugging has open on the screen. */
internal object CodeBoxPairing {
    private const val DIGITS = 6

    enum class Outcome {
        Paired,
        /** The box is open, and refused the code. */
        WrongCode,
        /** No box is open (any more): Android closes it when its screen is left. */
        NoCodeBox,
        Failed,
    }

    /** [typed]'s digits, in any script, when they are a whole code. */
    fun code(typed: CharSequence): String? =
        typed.map { Character.digit(it, 10) }.filter { it >= 0 }.joinToString("").takeIf { it.length == DIGITS }

    /**
     * Looks for the box with [find] until [withinMs] have passed, every
     * [everyMs], and pairs with it once. [attempt] gives what went wrong, or
     * null once paired. Other apps listen on ports too, and a code says
     * nothing to them: only a box that is still open after its refusal
     * ([isOpen]) makes the code wrong.
     */
    suspend fun pair(
        withinMs: Long,
        everyMs: Long,
        find: suspend () -> Int?,
        isOpen: (Int) -> Boolean,
        attempt: (Int) -> Throwable?,
    ): Outcome {
        val deadline = System.nanoTime() + withinMs * 1_000_000
        while (true) {
            val port = find()
            if (port != null) {
                val problem = attempt(port) ?: return Outcome.Paired
                return when {
                    !isOpen(port) -> Outcome.NoCodeBox
                    refusesCode(problem) -> Outcome.WrongCode
                    else -> Outcome.Failed
                }
            }
            if (System.nanoTime() >= deadline) return Outcome.NoCodeBox
            delay(everyMs)
        }
    }

    /**
     * Whether pairing failed on the code. The box just hangs up then, in the
     * middle of the exchange. TLS that doesn't come about, no answer and
     * anything the phone lacks have errors of their own.
     */
    private fun refusesCode(problem: Throwable): Boolean =
        problem is IOException && problem !is SSLException && problem !is SocketTimeoutException
}
