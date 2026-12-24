// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.notifications

/**
 * The rules a Live Update keeps beyond what one event says (Android's Live
 * Update guidance): a change of step updates it at most once every
 * [intervalMs] per notification, and one the user dismissed isn't posted again
 * until its turn ends. The clock is the caller's, so it can be tested.
 */
class LiveUpdateGate(private val intervalMs: Long = STEP_INTERVAL_MS) {
    sealed interface Admit {
        /** Post it now. */
        data object Now : Admit

        /** Dismissed this turn: don't post it, and take away whatever stands in its place. */
        data object Drop : Admit

        /** Updated too lately: post the newest after [delayMs]. */
        data class Later(val delayMs: Long) : Admit
    }

    private val lastPosted = HashMap<String, Long>()
    private val dismissedTags = HashSet<String>()

    @Synchronized
    fun admit(tag: String, nowMs: Long): Admit {
        if (tag in dismissedTags) return Admit.Drop
        val last = lastPosted[tag]
        if (last != null && nowMs - last in 0 until intervalMs) return Admit.Later(intervalMs - (nowMs - last))
        lastPosted[tag] = nowMs
        return Admit.Now
    }

    /** The user swiped it away: not again this turn. */
    @Synchronized
    fun dismissed(tag: String) {
        dismissedTags += tag
        lastPosted.remove(tag)
    }

    /** Something else took its place (a request): the next Live Update posts at once, unless it was dismissed. */
    @Synchronized
    fun replaced(tag: String) {
        lastPosted.remove(tag)
    }

    /** Its turn ended (done, stopped, idle, gone): a new turn may show again. */
    @Synchronized
    fun ended(tag: String) {
        dismissedTags -= tag
        lastPosted.remove(tag)
    }

    @Synchronized
    fun endedAll(prefix: String) {
        dismissedTags.removeAll { it.startsWith(prefix) }
        lastPosted.keys.removeAll { it.startsWith(prefix) }
    }

    @Synchronized
    fun isDismissed(tag: String): Boolean = tag in dismissedTags

    companion object {
        /** Android asks that a Live Update not change more often than this. */
        const val STEP_INTERVAL_MS = 3_000L
    }
}

/**
 * What the request and question notifications remember between posts
 * (contract §V3.1), in memory only: when a notification changed to a token
 * (taps on Allow, an option or Type within [guardMs] of that are ignored, as
 * they may have been meant for the one before), when the user last answered
 * from a thread's notification (the next one within [quietMs] doesn't sound),
 * and the run of tokens a thread showed since nothing waited there ("2 of 3").
 * The clock is the caller's (elapsed time), so it can be tested.
 */
class NoticeMemory(private val guardMs: Long = GUARD_MS, private val quietMs: Long = QUIET_MS) {
    /** What a request or question notification shows, and how it's posted. */
    data class Showing(
        /** It showed this token already: it doesn't sound again. */
        val again: Boolean,
        /** It replaces one the user answered from it moments ago: it doesn't sound either. */
        val quiet: Boolean,
    )

    private val shownTokens = HashMap<String, String>()
    private val changedAt = HashMap<String, Long>()
    private val answeredAt = HashMap<String, Long>()
    private val runs = HashMap<String, LinkedHashSet<String>>()

    /** [tag]'s notification is about to show [token]. */
    @Synchronized
    fun showing(tag: String, token: String, nowMs: Long): Showing {
        val before = shownTokens.put(tag, token)
        if (before == token) return Showing(again = true, quiet = false)
        changedAt.entries.removeAll { nowMs - it.value !in 0..KEEP_MS }
        changedAt[token] = nowMs
        val answered = answeredAt.remove(tag)
        val quiet = answered != null && nowMs - answered in 0..quietMs
        return Showing(again = false, quiet = quiet)
    }

    /** A tap on Allow, an option or Type for [token] is ignored: its notification changed to it moments ago. Unknown is old. */
    @Synchronized
    fun guarded(token: String, nowMs: Long): Boolean {
        val at = changedAt[token] ?: return false
        return nowMs - at in 0 until guardMs
    }

    /** The user answered from [tag]'s notification. */
    @Synchronized
    fun answered(tag: String, nowMs: Long) {
        answeredAt.entries.removeAll { nowMs - it.value !in 0..quietMs }
        answeredAt[tag] = nowMs
    }

    /**
     * Where the shown one is among [waiting] and those answered before it in
     * this run, as "position of total"; null when it's the only one. The run
     * ends when nothing waits.
     */
    @Synchronized
    fun count(tag: String, waiting: List<String>): Pair<Int, Int>? {
        if (waiting.isEmpty()) {
            runs.remove(tag)
            return null
        }
        val run = runs.getOrPut(tag) { LinkedHashSet() }
        // A run that never ends is bounded; it starts again from what waits.
        if (run.size > MAX_RUN) run.retainAll(waiting.toSet())
        val done = run.count { it !in waiting }
        run.addAll(waiting)
        val total = done + waiting.size
        return if (total > 1) (done + 1) to total else null
    }

    /** Nothing waits in [tag]'s thread any more, or its notification went. */
    @Synchronized
    fun ended(tag: String) {
        shownTokens.remove(tag)
        runs.remove(tag)
    }

    @Synchronized
    fun endedAll(prefix: String) {
        shownTokens.keys.removeAll { it.startsWith(prefix) }
        runs.keys.removeAll { it.startsWith(prefix) }
        answeredAt.keys.removeAll { it.startsWith(prefix) }
    }

    companion object {
        /** The same as the dock's typing guard. */
        const val GUARD_MS = 1_500L
        const val QUIET_MS = 10_000L
        private const val KEEP_MS = 60_000L
        private const val MAX_RUN = 64
    }
}

/**
 * Notices kept back while their thread is on screen on the PC (contract
 * §V4.4), by tag, in memory only: after a restart the first plan posts
 * whatever is current.
 */
class HeldNotices {
    private val held = LinkedHashMap<String, AgentNotice>()

    @Synchronized
    fun hold(tag: String, notice: AgentNotice) {
        held[tag] = notice
    }

    @Synchronized
    fun drop(tag: String) {
        held.remove(tag)
    }

    @Synchronized
    fun dropAll(prefix: String) {
        held.keys.removeAll { it.startsWith(prefix) }
    }

    @Synchronized
    fun has(tag: String): Boolean = tag in held

    /** The notices under [prefix] that no longer [holds], taken out to be posted if they're still true. */
    @Synchronized
    fun release(prefix: String, holds: (AgentNotice) -> Boolean): List<AgentNotice> {
        val out = held.filter { (tag, notice) -> tag.startsWith(prefix) && !holds(notice) }
        out.keys.forEach(held::remove)
        return out.values.toList()
    }
}
