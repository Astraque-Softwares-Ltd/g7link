// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.R
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.agents.FfiTranscriptRules
import app.g7link.android.ui.agents.Transcript
import app.g7link.core.AgentItem
import app.g7link.core.AgentThreadState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Steps asked for at once; the PC sends fewer when they're long. */
private const val STEPS_PAGE = 200

/** Enough steps for one tap, and the most reads made for them. */
private const val STEPS_WANTED = 100
private const val STEP_READS = 3

/** An open transcript: thread [id]'s on PC [pcId], or a [session]'s. */
data class OpenTranscript(val pcId: String, val id: String, val session: Boolean = false)

private fun Core.transcriptOf(open: OpenTranscript): Transcript? =
    _agents.value[open.pcId]?.let { AgentsModel.transcript(it, open.id, open.session) }

/** Reads the exchanges before the oldest here; says so when they can't be. */
suspend fun Core.agentReadEarlier(open: OpenTranscript): Boolean {
    val before = transcriptOf(open)?.oldest ?: return false
    val result = if (open.session) agentSessionRead(open.pcId, open.id, before) else agentRead(open.pcId, open.id, before)
    return !transcriptFailed(open, result)
}

private fun Core.transcriptFailed(open: OpenTranscript, result: AgentCall<*>): Boolean {
    val failure = (result as? AgentCall.Failed)?.failure ?: return false
    say(
        when (failure) {
            AgentFailure.OFFLINE, AgentFailure.TIMEOUT -> context.getString(R.string.agents_unreachable_title, agentPcName(open.pcId))
            else -> context.getString(R.string.agents_failed_generic)
        },
    )
    return true
}

/**
 * Reads steps the transcript was shown without: the newest of the run
 * [from] that aren't here yet, as many as a tap brings in, all at once.
 * False when they couldn't be.
 */
suspend fun Core.agentReadSteps(open: OpenTranscript, from: ULong): Boolean {
    val held = transcriptOf(open) ?: return true
    val before = held.unreadBefore(from) ?: return true
    if (from in held.reading) return true
    val change = { edit: (Transcript) -> Transcript -> updateAgents(open.pcId) { AgentsModel.withTranscript(it, open.id, open.session, edit) } }
    change { it.copy(reading = it.reading + from) }
    var steps = emptyList<AgentItem>()
    var more = true
    try {
        for (read in 1..STEP_READS) {
            val next = steps.firstOrNull()?.seq ?: before
            val result = agentStepsBefore(open, next)
            if (transcriptFailed(open, result)) return false
            val (items, moreBefore) = (result as AgentCall.Ok).value
            steps = items.filter { it.seq < next }.sortedBy { it.seq } + steps
            more = moreBefore && items.isNotEmpty()
            if (!more || steps.first().seq <= from || steps.size >= STEPS_WANTED) break
        }
    } finally {
        change { now ->
            val read = if (steps.isEmpty() && more) now else now.withSteps(from, before, steps, more)
            read.copy(reading = read.reading - from)
        }
    }
    return true
}

private suspend fun Core.agentStepsBefore(open: OpenTranscript, before: ULong): AgentCall<Pair<List<AgentItem>, Boolean>> = agentCall { node ->
    if (open.session) {
        node.agentSessionRead(open.pcId, open.id, before, STEPS_PAGE.toUInt()).let { it.items to it.moreBefore }
    } else {
        node.agentRead(open.pcId, open.id, before, STEPS_PAGE.toUInt()).let { it.items to it.moreBefore }
    }
}

/** A transcript that got long: its steps are left out again, but for those of the rows in [openKeys]. */
suspend fun Core.agentShorten(open: OpenTranscript, state: AgentThreadState, openKeys: Set<String>) {
    val was = transcriptOf(open) ?: return
    if (was.items.size <= Transcript.LONG || was.reading.isNotEmpty()) return
    val kept = withContext(Dispatchers.Default) { FfiTranscriptRules.shorten(was.items, was.leftOut, state, openKeys.toList()) }
    updateAgents(open.pcId) { AgentsModel.withTranscript(it, open.id, open.session) { now -> now.shortened(was, kept) } }
}
