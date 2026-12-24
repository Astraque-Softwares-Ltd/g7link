// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.core.AgentThread
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import kotlinx.coroutines.launch

/** The open thread's turns, newest first from the PC, as far back as its items go (a few pages at most). */
suspend fun Core.agentTurns(pcId: String, threadId: String): AgentCall<List<app.g7link.core.AgentTurn>> {
    val all = ArrayList<app.g7link.core.AgentTurn>()
    var before: UInt? = null
    for (page in 0 until app.g7link.android.ui.agents.AgentTurns.PAGES) {
        val from = before
        val result = agentCall { it.agentTurns(pcId, threadId, from, app.g7link.android.ui.agents.AgentTurns.PAGE.toUInt()) }
        if (result is AgentCall.Failed) {
            if (all.isEmpty()) return result
            break
        }
        val turns = (result as AgentCall.Ok).value
        all += turns
        val oldest = turns.minOfOrNull { it.turn } ?: break
        // Far enough: the PC has no more, or the transcript shown starts after these.
        val oldestShown = _agents.value[pcId]?.open?.takeIf { it.threadId == threadId }?.items?.filter { it.turn > 0u }?.minOfOrNull { it.turn }
        if (turns.size < app.g7link.android.ui.agents.AgentTurns.PAGE || oldest <= 1u || oldestShown == null || oldestShown >= oldest) break
        before = oldest
    }
    updateAgents(pcId) { AgentsModel.withTurns(it, threadId, all) }
    return AgentCall.Ok(all)
}

/** Reads the open thread's turns again, then the first files of those that want them. */
internal fun Core.agentRereadTurns(pcId: String, threadId: String) {
    val key = "$pcId/$threadId"
    agentTurnReads.remove(key)?.cancel()
    agentTurnReads[key] = scope.launch {
        if (agentTurns(pcId, threadId) is AgentCall.Ok) agentTurnFiles(pcId, threadId)
    }
}

internal fun Core.agentReadTurnFiles(pcId: String, threadId: String) {
    val key = "$pcId/$threadId"
    if (agentTurnReads[key]?.isActive == true) return
    agentTurnReads[key] = scope.launch { agentTurnFiles(pcId, threadId) }
}

/** The first files of the open thread's recorded turns, for their Changes rows, one turn at a time. */
private suspend fun Core.agentTurnFiles(pcId: String, threadId: String) {
    val tried = HashSet<UInt>()
    while (true) {
        val open = _agents.value[pcId]?.open?.takeIf { it.threadId == threadId } ?: return
        val turn = app.g7link.android.ui.agents.AgentTurns.filesWanted(open.turns, open.turnFiles.keys + tried).firstOrNull() ?: return
        tried += turn
        val files = agentDiffFiles(pcId, threadId, app.g7link.core.AgentTurnRange.Turn(turn))
        if (files is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withTurnFiles(it, threadId, turn, files.value.files) }
    }
}

/** The files a turn, or the whole thread, changed: at most 500, `more` past that. */
suspend fun Core.agentDiffFiles(pcId: String, threadId: String, range: app.g7link.core.AgentTurnRange): AgentCall<app.g7link.core.AgentTurnFiles> =
    agentCall { it.agentDiffFiles(pcId, threadId, range) }

/** One file's patch, at most 1 MiB (`truncated` past it); parse it off the main thread. */
suspend fun Core.agentDiffPatch(pcId: String, threadId: String, range: app.g7link.core.AgentTurnRange, path: String): AgentCall<app.g7link.core.AgentPatch> =
    agentCall { it.agentDiffPatch(pcId, threadId, range, path) }

/** Searches the PC's threads ([app.g7link.android.ui.agents.AgentSearch]). */
suspend fun Core.agentSearch(pcId: String, request: app.g7link.android.ui.agents.SearchRequest): AgentCall<app.g7link.core.AgentHits> =
    agentCall { it.agentSearch(pcId, request.query, app.g7link.android.ui.agents.AgentSearch.PAGE.toUInt(), request.cursor, request.archived) }

/** A shelf of the PC's threads (Archived, Snoozed), read when it's shown. */
suspend fun Core.agentShelf(pcId: String, shelf: app.g7link.android.ui.agents.Shelf): AgentCall<List<AgentThread>> {
    val show = when (shelf) {
        app.g7link.android.ui.agents.Shelf.MAIN -> app.g7link.core.AgentThreadShow.MAIN
        app.g7link.android.ui.agents.Shelf.ARCHIVED -> app.g7link.core.AgentThreadShow.ARCHIVED
        app.g7link.android.ui.agents.Shelf.SNOOZED -> app.g7link.core.AgentThreadShow.SNOOZED
    }
    val result = agentCall { it.agentThreads(pcId, show, null) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withShelf(it, shelf, result.value, System.currentTimeMillis()) }
    return result
}

/**
 * Pins, marks unread, snoozes or archives up to 50 threads: shown at once,
 * then as the PC has them; one the PC skipped (archiving one at work) goes back.
 */
suspend fun Core.agentMark(
    pcId: String,
    threadIds: List<String>,
    change: app.g7link.android.ui.agents.MarkChange,
): AgentCall<List<AgentThread>> {
    val ids = threadIds.distinct().take(app.g7link.android.ui.agents.AgentMarks.MAX_THREADS)
    if (ids.isEmpty() || !app.g7link.android.ui.agents.AgentMarks.valid(change, System.currentTimeMillis())) {
        return AgentCall.Failed(AgentFailure.OTHER)
    }
    val before = _agents.value[pcId]?.threads.orEmpty().filter { it.id in ids }
    updateAgents(pcId) { AgentsModel.marked(it, ids, change) }
    val result = agentCall { node ->
        when (change) {
            // pinned, archived, unread, snooze_until_ms: null leaves a mark as it is.
            is app.g7link.android.ui.agents.MarkChange.Pin -> node.agentMark(pcId, ids, change.on, null, null, null)
            is app.g7link.android.ui.agents.MarkChange.Archive -> node.agentMark(pcId, ids, null, change.on, null, null)
            is app.g7link.android.ui.agents.MarkChange.Unread -> node.agentMark(pcId, ids, null, null, change.on, null)
            is app.g7link.android.ui.agents.MarkChange.Snooze -> node.agentMark(pcId, ids, null, null, null, change.untilMs)
        }
    }
    when (result) {
        is AgentCall.Ok -> updateAgents(pcId) { state ->
            val changed = result.value.mapTo(HashSet()) { it.id }
            AgentsModel.withThreadsChanged(AgentsModel.unmarked(state, before.filter { it.id !in changed }), result.value)
        }
        is AgentCall.Failed -> updateAgents(pcId) { AgentsModel.unmarked(it, before) }
    }
    return result
}

/** Renames a thread (one line, 1 to 80 bytes). */
suspend fun Core.agentRename(pcId: String, threadId: String, title: String): AgentCall<AgentThread> {
    val shown = app.g7link.android.ui.agents.AgentMarks.title(title) ?: return AgentCall.Failed(AgentFailure.OTHER)
    val result = agentCall { it.agentRename(pcId, threadId, shown) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

/** A new thread from a copy of this one through [turn] (the latest when null); nothing runs. */
suspend fun Core.agentFork(pcId: String, threadId: String, turn: UInt?): AgentCall<AgentThread> {
    val result = agentCall { it.agentFork(pcId, threadId, turn) }
    if (result is AgentCall.Ok) {
        agentFollowed += "$pcId/${result.value.id}"
        updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    }
    return result
}

/** What rewinding the conversation to before [turn] would leave out; nothing changes yet. */
suspend fun Core.agentRewindPreview(pcId: String, threadId: String, turn: UInt): AgentCall<app.g7link.core.AgentRewindPlan> =
    agentCall { it.agentRewindPreview(pcId, threadId, turn) }

/** Rewinds the conversation as previewed; [refill] puts the message back in the composer (Edit from here). */
suspend fun Core.agentRewindApply(pcId: String, token: String, refill: Boolean): AgentCall<AgentThread> {
    val result = agentCall { it.agentRewindApply(pcId, token, refill) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

/** Undoes the last rewind of the conversation (not one that put files back: that's on the PC). */
suspend fun Core.agentRewindUndo(pcId: String, threadId: String): AgentCall<AgentThread> {
    val result = agentCall { it.agentRewindUndo(pcId, threadId) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

/**
 * The Claude and Codex sessions on the PC, to bring in. They need the PC's
 * sessions switch for this phone: unless asking can't make the PC prompt
 * unasked ([agentSessionsConsent]) or the user [asked], nothing is sent and
 * the answer is Denied.
 */
suspend fun Core.agentFound(
    pcId: String,
    query: String?,
    agent: String?,
    beforeMs: Long?,
    asked: Boolean = false,
): AgentCall<app.g7link.core.AgentFoundList> {
    if (asked) agentSessionsConsent.userAsked(pcId)
    if (!asked && !agentSessionsConsent.mayAskAutomatically(pcId)) return AgentCall.Failed(AgentFailure.DENIED)
    val result = agentCall {
        it.agentFound(pcId, query?.takeIf { q -> q.isNotBlank() }, agent, null, beforeMs, app.g7link.android.ui.agents.AgentImport.PAGE.toUInt())
    }
    when (result) {
        is AgentCall.Ok -> agentSessionsConsent.answered(pcId, app.g7link.android.ui.agents.SessionsConsent.Answer.LISTED)
        is AgentCall.Failed -> if (result.failure == AgentFailure.DENIED) agentSessionsRefused(pcId, result.failure)
    }
    return result
}

/** A found session's newest messages, read now and kept nowhere. */
suspend fun Core.agentFoundPreview(pcId: String, sessionId: String): AgentCall<List<app.g7link.core.AgentItem>> =
    agentCall { it.agentFoundPreview(pcId, sessionId, app.g7link.android.ui.agents.AgentImport.PREVIEW.toUInt()) }

/** Brings found sessions in as threads (1 to 50); how it goes comes as AgentImport events. */
suspend fun Core.agentImport(pcId: String, sessionIds: List<String>): AgentCall<app.g7link.core.AgentImportJob> {
    val ids = sessionIds.distinct().take(app.g7link.android.ui.agents.AgentImport.MAX_PER_JOB)
    if (ids.isEmpty()) return AgentCall.Failed(AgentFailure.OTHER)
    return agentCall { it.agentImport(pcId, ids) }
}

suspend fun Core.agentImportCancel(pcId: String, job: String): AgentCall<Unit> = agentCall { it.agentImportCancel(pcId, job) }

/** What this phone saved of a PC's list, and the messages waiting for it: shown at once, and while it's away. */
suspend fun Core.agentSaved(pcId: String) {
    val saved = agentCall { it.agentCachedThreads(pcId) }
    if (saved is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withSaved(it, saved.value) }
    agentOutbox(pcId)
}

/** What this phone saved of a thread, shown while the PC's page hasn't come (or can't). */
suspend fun Core.agentSavedThread(pcId: String, threadId: String) {
    updateAgents(pcId) { AgentsModel.opened(it, threadId) }
    val saved = agentCall { it.agentCachedItems(pcId, threadId) }
    if (saved is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withSavedItems(it, threadId, saved.value) }
    agentOutbox(pcId)
}

/** The messages waiting on this phone for a PC, in the order written. */
suspend fun Core.agentOutbox(pcId: String): AgentCall<List<app.g7link.core.AgentHeld>> {
    val result = agentCall { it.agentOutbox(pcId) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withHeld(it, result.value) }
    return result
}

/** "Send" on a held message that wasn't sent: it waits again and goes when it can. */
suspend fun Core.agentOutboxSend(pcId: String, key: String): AgentCall<Unit> {
    val result = agentCall { it.agentOutboxSend(pcId, key) }
    agentOutbox(pcId)
    return result
}

/** "Discard" on a held message. */
suspend fun Core.agentOutboxDiscard(pcId: String, key: String): AgentCall<Unit> {
    val result = agentCall { it.agentOutboxDiscard(pcId, key) }
    agentOutbox(pcId)
    return result
}

/** "Keep threads on this phone"; off forgets what was saved (held messages stay and go). */
suspend fun Core.agentCacheKeeps(): AgentCall<Boolean> = agentCall { it.agentCacheKeeps() }

suspend fun Core.agentCacheKeep(keep: Boolean): AgentCall<Unit> = agentCall { it.agentCacheKeep(keep) }

/** What the saved threads take on this phone, in bytes. */
suspend fun Core.agentCacheBytes(): AgentCall<Long> = agentCall { it.agentCacheBytes().toLong() }

/** "Clear saved threads": held messages stay. */
suspend fun Core.agentCacheClear(): AgentCall<Unit> = agentCall { it.agentCacheClear() }

/** A thread's draft on the PC (its key is the thread's id); null when there's none. */
suspend fun Core.agentDraftGet(pcId: String, key: String): AgentCall<app.g7link.core.AgentDraft?> = agentCall { it.agentDraftGet(pcId, key) }

/** Stores a draft when [rev] is still the stored one's (0: a new one); an empty one clears it. */
suspend fun Core.agentDraftSet(pcId: String, key: String, text: String, images: List<String>, rev: ULong): AgentCall<app.g7link.core.AgentDraftSaved> =
    agentCall { it.agentDraftSet(pcId, key, text, images, rev) }

/** A composer that's going away stores its draft after it (the screen's own scope ends with it). */
fun Core.agentDraftLeave(pcId: String, key: String, text: String, images: List<String>, rev: ULong) {
    if (text.isEmpty() && images.isEmpty() && rev == 0uL) return
    scope.launch { agentDraftSet(pcId, key, text, images, rev) }
}
