// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.core.AgentExport
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionPage
import app.g7link.core.AgentThread
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.android.notifications.AgentNotifications
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// ---- Sessions started on a PC outside G7 (docs/protocol/agents.md §3) ----

/**
 * The PC's sessions, unless asking could make the PC show its prompt
 * without the user having asked ([agentSessionsConsent]): then nothing is
 * sent and the list keeps its "Ask on <PC>" state.
 */
suspend fun Core.agentSessionsIfAllowed(pcId: String): AgentCall<List<AgentSession>>? =
    if (agentSessionsConsent.mayAskAutomatically(pcId)) agentSessions(pcId) else null

/** "Ask on <PC>": the user asks, so the PC may now show its prompt; asked again for the rest of this run. */
suspend fun Core.agentSessionsAsk(pcId: String): AgentCall<List<AgentSession>> {
    agentSessionsConsent.userAsked(pcId)
    return agentSessions(pcId)
}

/**
 * The PC's sessions. Denied means its switch for this phone is off (the
 * first refusal makes the PC prompt): remembered until asked again.
 * Unsupported: it doesn't list them. Only for a request the user asked
 * for, or one [agentSessionsConsent] allows, or while the PC already sends
 * sessions (it's allowed).
 */
internal suspend fun Core.agentSessions(pcId: String): AgentCall<List<AgentSession>> {
    val result = agentCall { it.agentSessions(pcId) }
    when (result) {
        is AgentCall.Ok -> {
            agentSessionsConsent.answered(pcId, app.g7link.android.ui.agents.SessionsConsent.Answer.LISTED)
            updateAgents(pcId) { AgentsModel.withSessions(it, result.value) }
        }
        is AgentCall.Failed -> agentSessionsRefused(pcId, result.failure)
    }
    return result
}

internal fun Core.agentSessionsRefused(pcId: String, failure: AgentFailure) {
    when (failure) {
        AgentFailure.DENIED -> {
            agentSessionsConsent.answered(pcId, app.g7link.android.ui.agents.SessionsConsent.Answer.REFUSED)
            updateAgents(pcId) { AgentsModel.sessionsOff(it) }
        }
        AgentFailure.UNSUPPORTED -> updateAgents(pcId) { AgentsModel.sessionsUnsupported(it) }
        AgentFailure.NOT_FOUND, AgentFailure.OFFLINE, AgentFailure.TIMEOUT, AgentFailure.OTHER -> Unit
    }
}

/** A session's newest exchanges, or those before [before], as [agentRead] reads a thread's; the open session takes them. */
suspend fun Core.agentSessionRead(pcId: String, sessionId: String, before: ULong?): AgentCall<AgentSessionPage> {
    val result = agentCall { it.agentSessionReadWhole(pcId, sessionId, before) }
    when (result) {
        is AgentCall.Ok -> withContext(Dispatchers.Default) {
            updateAgents(pcId) {
                if (before == null) AgentsModel.withSessionPage(it, result.value) else AgentsModel.withOlderSessionPage(it, result.value, before)
            }
        }
        // Turned off on the PC while followed.
        is AgentCall.Failed -> if (result.failure == AgentFailure.DENIED) agentSessionsRefused(pcId, result.failure)
    }
    return result
}

/** Asks the PC for the items of the session this phone shows now ([agentSessionWatchWanted]), in order. */
private suspend fun Core.agentSessionSyncWatch(pcId: String): AgentCall<Unit> = agentSessionWatchLock.withLock {
    val wanted = agentSessionWatchWanted[pcId]
    agentCall { it.agentSessionWatch(pcId, wanted) }
}

/**
 * A followed session's view came into view (opened, back from the
 * background, or the PC reconnected): its notification waits, the PC sends
 * its items, and its newest page is read again. No gap is looked for.
 */
suspend fun Core.agentSessionShown(pcId: String, sessionId: String): AgentCall<AgentSessionPage> {
    agentSessionForeground = pcId to sessionId
    agentViewing(pcId, null, sessionId, visible = true)
    updateAgents(pcId) { AgentsModel.sessionOpened(it, sessionId) }
    AgentNotifications.cancelSession(context, pcId, sessionId)
    agentSessionWatchWanted[pcId] = sessionId
    val watched = agentSessionSyncWatch(pcId)
    if (watched is AgentCall.Failed) return AgentCall.Failed(watched.failure)
    return agentSessionRead(pcId, sessionId, null)
}

/** A followed session's view went out of view: its items stop, and a kept one shows in the status bar again. */
fun Core.agentSessionHidden(pcId: String, sessionId: String) {
    if (agentSessionForeground == pcId to sessionId) {
        agentSessionForeground = null
        agentViewing(pcId, null, sessionId, visible = false)
    }
    agentSessionWatchWanted.remove(pcId, sessionId)
    scope.launch { agentSessionSyncWatch(pcId) }
    agentRefreshSessionNotice(pcId, sessionId)
}

/** Left a followed session's view: its items are dropped. */
fun Core.agentSessionClosed(pcId: String, sessionId: String) = updateAgents(pcId) { AgentsModel.sessionClosed(it, sessionId) }

/**
 * Keep in status bar, from the followed view (on) or Stop following on its
 * Live Update (off).
 */
fun Core.agentSessionKeep(pcId: String, sessionId: String, on: Boolean) {
    val key = "$pcId/$sessionId"
    _agentKeptSessions.update { if (on) it + key else it - key }
    if (on) {
        agentRefreshSessionNotice(pcId, sessionId)
    } else {
        AgentNotifications.cancelSession(context, pcId, sessionId)
    }
}

private fun Core.agentRefreshSessionNotice(pcId: String, sessionId: String) {
    val state = _agents.value[pcId] ?: return
    val session = state.session(sessionId) ?: return
    val shownSession = agentSessionForeground?.takeIf { it.first == pcId }?.second
    val notice = AgentNotifications.sessionNotice(pcId, state, session, shownSession) { agentKeeps(pcId, it) }
    if (notice != null) AgentNotifications.apply(context, agentPcName(pcId), listOf(notice))
}

/**
 * Continue here: the PC makes the session a supervised thread started by
 * this phone, idle until something is sent. The session leaves the list.
 */
suspend fun Core.agentSessionContinue(pcId: String, sessionId: String): AgentCall<AgentThread> {
    val result = agentCall { it.agentSessionContinue(pcId, sessionId) }
    if (result is AgentCall.Ok) {
        agentFollowed += "$pcId/${result.value.id}"
        agentSessionKeep(pcId, sessionId, false)
        updateAgents(pcId) { state ->
            AgentsModel.withThread(state, result.value).let { it.copy(sessions = it.sessions.filterNot { s -> s.id == sessionId }) }
        }
    }
    return result
}

// ---- Reply on the PC (docs/protocol/agents.md §9, plans/reply-on-pc.md) ----

/**
 * Whether the PC could enter a reply into [sessionId]'s window now; it
 * enters nothing. Asked when the session's view opens, when its state or
 * the PC's lock changes, and when the reply box gains focus.
 */
suspend fun Core.agentSessionReplyCheck(pcId: String, sessionId: String): AgentCall<app.g7link.android.ui.agents.ReplyAnswer> =
    agentCall { app.g7link.android.ui.agents.AgentReplyFfi.of(it.agentSessionReplyCheck(pcId, sessionId)) }

/**
 * Has the PC bring [sessionId]'s window forward, paste [text] and press
 * Enter; [confirm] is the nonce of its earlier "confirm" answer, once the
 * user said Send. Only for a send the user made in the reply box; each
 * call sends once. The reply screen may call again with the same text
 * after a `refused` `in_use` answer that carries `retry_ms`, while the
 * user sees it waiting.
 */
suspend fun Core.agentSessionReply(
    pcId: String,
    sessionId: String,
    text: String,
    confirm: String?,
): AgentCall<app.g7link.android.ui.agents.ReplyAnswer> {
    if (!AgentsModel.fits(text)) return AgentCall.Failed(AgentFailure.OTHER)
    return agentCall { app.g7link.android.ui.agents.AgentReplyFfi.of(it.agentSessionReply(pcId, sessionId, text, confirm)) }
}

// ---- A new thread in any folder (docs/protocol/agents.md §15, plans/new-thread-c-contract.md §5) ----

/** Whether PC [pcId] offered browsing its folders (`agent.places`) when it last connected. */
fun Core.agentPlacesOffered(pcId: String): Boolean = node?.agentPlacesOffered(pcId) ?: false

/** PC [pcId]'s roots for an empty [place] (Home, then its disks), else one page of the folders in [place] from [offset]. */
suspend fun Core.agentPlaces(pcId: String, place: String, offset: Int?): app.g7link.android.ui.agents.PlacesAnswer<app.g7link.android.ui.agents.PlacesPage> =
    when (val result = placesCall { it.agentPlaces(pcId, place, offset?.coerceIn(0, app.g7link.android.ui.agents.AgentPlacesModel.MAX_ENTRIES)?.toUInt()) }) {
        is app.g7link.android.ui.agents.PlacesAnswer.Ok -> app.g7link.android.ui.agents.PlacesAnswer.Ok(app.g7link.android.ui.agents.AgentPlacesFfi.page(result.value))
        is app.g7link.android.ui.agents.PlacesAnswer.Failed -> result
    }

/**
 * Makes the folder at [place] one of PC [pcId]'s agent folders, once,
 * only when the user asked; while its switch for this phone is off,
 * someone at the PC approves it first (agentFolderPrompts says so). The
 * folder joins the catalog here at once, so a new thread can start in it
 * before the PC's next catalog arrives.
 */
suspend fun Core.agentFolderAdd(pcId: String, place: String): app.g7link.android.ui.agents.PlacesAnswer<app.g7link.core.AgentFolder> {
    val result = placesCall { it.agentFolderAdd(pcId, place) }
    if (result is app.g7link.android.ui.agents.PlacesAnswer.Ok) {
        val folder = result.value
        updateAgents(pcId) { state ->
            val catalog = state.catalog ?: return@updateAgents state
            if (catalog.folders.any { it.id == folder.id }) state else state.copy(catalog = catalog.copy(folders = catalog.folders + folder))
        }
    }
    return result
}

private suspend fun <T> Core.placesCall(block: suspend (G7LinkNode) -> T): app.g7link.android.ui.agents.PlacesAnswer<T> {
    startJob?.join()
    val current = node ?: return app.g7link.android.ui.agents.PlacesAnswer.Failed(app.g7link.android.ui.agents.PlacesFailure.OFFLINE)
    return try {
        app.g7link.android.ui.agents.PlacesAnswer.Ok(block(current))
    } catch (e: G7LinkException) {
        app.g7link.android.ui.agents.PlacesAnswer.Failed(app.g7link.android.ui.agents.AgentPlacesFfi.failure(e))
    }
}

// ---- Move to G7 (docs/protocol/agents.md §9, plans/move-and-focus.md) ----

/** Whether PC [pcId] offers to move a followed session here now (`agent.move`). */
fun Core.agentMoveOffered(pcId: String): Boolean = node?.agentMoveOffered(pcId) ?: false

/** Why PC [pcId] says it can't type replies (`agent.reply.needs.*`); null when it can, or doesn't say. */
fun Core.agentReplyNeeds(pcId: String): app.g7link.android.ui.agents.CantReply? =
    node?.agentReplyNeeds(pcId)?.let(app.g7link.android.ui.agents.AgentMoveFfi::needsOf)

/**
 * Has the PC end the agent that has [sessionId] open in a terminal and
 * continue the session as a thread started by this phone; [confirm] is
 * the nonce of its earlier "confirm" answer, once the user said Move.
 * Sent once, only when the user asked. A `moved` answer's thread replaces
 * the session here, as Continue here does.
 */
suspend fun Core.agentSessionMove(pcId: String, sessionId: String, confirm: String?): AgentCall<app.g7link.android.ui.agents.MoveAnswer> {
    val answer = when (val result = agentCall { it.agentSessionMove(pcId, sessionId, confirm) }) {
        is AgentCall.Ok -> result.value
        is AgentCall.Failed -> return result
    }
    val thread = answer.thread?.takeIf { answer.result == app.g7link.core.AgentMoveResult.MOVED }
    if (thread != null) {
        agentFollowed += "$pcId/${thread.id}"
        agentSessionKeep(pcId, sessionId, false)
        updateAgents(pcId) { state ->
            AgentsModel.withThread(state, thread).let { it.copy(sessions = it.sessions.filterNot { s -> s.id == sessionId }) }
        }
    }
    return AgentCall.Ok(app.g7link.android.ui.agents.AgentMoveFfi.of(answer))
}

/**
 * A thread ([threadId]) or a followed session ([sessionId]) as Markdown,
 * to share: exactly one of the two. Kept in memory only; the caller hands
 * it to the share sheet.
 */
suspend fun Core.agentExport(pcId: String, threadId: String?, sessionId: String?): AgentCall<AgentExport> =
    agentCall { it.agentExport(pcId, threadId, sessionId) }
