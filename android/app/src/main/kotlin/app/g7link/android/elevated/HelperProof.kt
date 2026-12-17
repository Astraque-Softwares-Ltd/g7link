// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Binder
import android.os.Bundle
import android.util.Log
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Proof that what listens on a port is [InputServer], run as the shell user.
 *
 * G7 Link is only told a port: by adbd, which it looks for among the ports of
 * this phone, or by a PC. Another app can listen there and answer as adbd
 * does, and would then get what PCs copy and type. So the helper also calls
 * [HelperProofProvider], and Android says which user the call comes from: no
 * app can call as the shell. Nothing goes to a port before that.
 */
internal object HelperProof {
    const val METHOD = "ready"
    const val ACCEPTED = "accepted"

    /** How much of the token says which start a proof is for; the rest of it stays secret. */
    private const val START_CHARS = 16
    private const val KEPT = 8

    private val lock = ReentrantLock()
    private val came = lock.newCondition()

    /** The newest proofs, by port. Only the shell adds any. */
    private val proofs = LinkedHashMap<Int, String>()

    /** What the helper listening on [port], started with [token], sends. */
    fun of(port: Int, token: String): String = "$port:${token.take(START_CHARS)}"

    /** Keeps what the shell sent; false when it isn't a proof. */
    fun offer(proof: String): Boolean {
        val port = proof.substringBefore(':').toIntOrNull()?.takeIf { it in 1..65535 } ?: return false
        val start = proof.substringAfter(':', "")
        if (start.length != START_CHARS) return false
        lock.withLock {
            proofs.remove(port)
            proofs[port] = start
            while (proofs.size > KEPT) proofs.remove(proofs.keys.first())
            came.signalAll()
        }
        return true
    }

    /** Waits up to [ms] for the proof for [port] and [token]. */
    fun await(port: Int, token: String, ms: Long): Boolean = lock.withLock {
        val start = token.take(START_CHARS)
        if (start.length != START_CHARS) return false
        var left = TimeUnit.MILLISECONDS.toNanos(ms)
        while (proofs[port] != start) {
            if (left <= 0) return false
            left = came.awaitNanos(left)
        }
        // Once: the port may be another app's after this helper.
        proofs.remove(port)
        true
    }
}

/** Where the helper sends its [HelperProof], with Android's `content call`. Holds no content. */
class HelperProofProvider : ContentProvider() {
    override fun call(method: String, arg: String?, extras: Bundle?): Bundle? {
        val uid = Binder.getCallingUid()
        if (!Elevated.isShell(uid)) {
            Log.w("Elevated", "refusing a helper's proof from uid $uid")
            return null
        }
        if (method != HelperProof.METHOD || arg == null || !HelperProof.offer(arg)) return null
        return Bundle().apply { putBoolean(HelperProof.ACCEPTED, true) }
    }

    override fun onCreate(): Boolean = true
    override fun query(uri: Uri, p: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor? = null
    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?): Int = 0
    override fun update(uri: Uri, values: ContentValues?, s: String?, a: Array<String>?): Int = 0
}
