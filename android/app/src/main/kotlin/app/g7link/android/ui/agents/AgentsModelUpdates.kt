// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import app.g7link.core.AgentAsk
import app.g7link.core.AgentAskOutcome
import app.g7link.core.AgentItem
import app.g7link.core.AgentItemKind
import app.g7link.core.AgentThread
import app.g7link.core.Event

private const val MAX_ASKS = 64

// ---- Source control (contract §SC6, §SC9.3) ----

/** A thread's own git fields update the strip the PC's `agent.git` made, when there is one. */
internal fun AgentsModel.withGitOf(state: AgentsState, thread: AgentThread): AgentsState {
    val known = state.gitStrips[thread.id] ?: return state
    return state.copy(gitStrips = AgentGitStrips.put(state.gitStrips, thread.id, AgentGitFfi.stripOf(known, thread)))
}

internal fun AgentsModel.sessionRemoved(state: AgentsState, sessionId: String): AgentsState {
    val open = state.openSession
    return state.copy(
        sessions = state.sessions.filterNot { it.id == sessionId },
        openSession = if (open != null && open.sessionId == sessionId) open.copy(removed = true) else open,
    )
}

internal fun AgentsModel.withSessionItem(state: AgentsState, sessionId: String, item: AgentItem): AgentsState {
    val open = state.openSession?.takeIf { it.sessionId == sessionId } ?: return state
    val index = open.items.indexOfFirst { it.seq == item.seq }
    val items = if (index >= 0) {
        open.items.toMutableList().also { it[index] = item }
    } else {
        val at = open.items.indexOfFirst { it.seq > item.seq }.let { if (it < 0) open.items.size else it }
        open.items.toMutableList().also { it.add(at, item) }
    }
    val kept = if (items.size > MAX_SESSION_ITEMS) items.takeLast(MAX_SESSION_ITEMS) else items
    return state.copy(openSession = open.copy(items = kept, moreBefore = open.moreBefore || kept.size < items.size))
}

internal fun AgentsModel.withAsk(state: AgentsState, ask: AgentAsk): AgentsState {
    if (ask.token.isEmpty()) return state
    val asks = state.asks + (ask.token to ask)
    // A bound on what a PC can make the phone keep; the oldest go first.
    val kept = if (asks.size > MAX_ASKS) asks.values.sortedBy { it.expiresMs }.takeLast(MAX_ASKS).associateBy { it.token } else asks
    return state.copy(asks = kept)
}

/** A thread's waiting requests as a page lists them, replacing what was known. */
internal fun AgentsModel.withAsksOf(state: AgentsState, threadId: String, asks: List<AgentAsk>): AgentsState {
    val others = state.asks.filterValues { it.thread != threadId }
    val fresh = asks.filter { it.thread == threadId && it.token.isNotEmpty() }.associateBy { it.token }
    val tokens = fresh.keys
    return state.copy(
        asks = others + fresh,
        answering = state.answering.filter { it in others || it in tokens }.toSet(),
    )
}

internal fun AgentsModel.asked(
    state: AgentsState,
    token: String,
    threadId: String,
    outcome: AgentAskOutcome,
    byName: String? = null,
): AgentsState {
    val ask = state.asks[token]
    val here = token in state.answering
    val open = state.open
    val nextOpen = if (open != null && open.threadId == threadId && ask != null) {
        val resolved = ResolvedAsk(
            token = token,
            title = ask.title,
            outcome = outcome,
            here = here,
            afterSeq = open.lastSeq,
            byName = byName?.takeIf { it.isNotBlank() },
            itemId = ask.item?.takeIf { it.isNotBlank() },
        )
        open.copy(resolved = (open.resolved.filterNot { it.token == token } + resolved).takeLast(MAX_RESOLVED))
    } else {
        open
    }
    return state.copy(asks = state.asks - token, answering = state.answering - token, open = nextOpen)
}

internal fun AgentsModel.removed(state: AgentsState, threadId: String): AgentsState {
    val gone = state.asks.filterValues { it.thread == threadId }.keys
    val goneQuestions = state.questions.filterValues { it.threadId == threadId }.keys
    val open = state.open
    return state.copy(
        threads = state.threads.filterNot { it.id == threadId },
        asks = state.asks - gone,
        answering = state.answering - gone,
        questions = state.questions - goneQuestions,
        replying = state.replying - goneQuestions,
        open = if (open != null && open.threadId == threadId) open.copy(removed = true) else open,
        gitStrips = state.gitStrips - threadId,
        scriptRuns = AgentScripts.withoutThread(state.scriptRuns, threadId),
    )
}

internal fun AgentsModel.delta(state: AgentsState, event: Event.AgentDelta): AgentsUpdate {
    val open = state.open?.takeIf { it.threadId == event.thread } ?: return AgentsUpdate(state)
    // An answer's item comes when it's finished, so the delta is late; a thought's comes
    // when it starts, and its text arrives until it ends.
    val item = open.items.firstOrNull { it.id == event.itemId }
    if (item != null && !thinking(item)) return AgentsUpdate(state)
    val kind = item?.kind ?: AgentItemKind.ASSISTANT
    val current = open.streaming[event.itemId]
    val bytes = utf8Length(event.text)
    val offset = event.offset.toLong()
    val next: StreamingText
    var reread: String? = null
    when {
        current == null -> {
            // A new message: a seq past the next one means items were missed.
            if (open.loaded && event.seq > open.lastSeq + 1uL) reread = open.threadId
            next = if (offset == 0L) {
                StreamingText(event.seq, event.text, bytes, kind = kind)
            } else {
                // Joined part way (opened while it streamed): the finished item brings the rest.
                StreamingText(event.seq, "", 0, gap = true, kind = kind)
            }
        }
        current.gap -> return AgentsUpdate(state)
        offset == current.bytes.toLong() -> {
            next = if (current.text.length + event.text.length > MAX_STREAM_CHARS) {
                current.copy(gap = true)
            } else {
                current.copy(text = current.text + event.text, bytes = current.bytes + bytes)
            }
        }
        // Text it already has, sent again.
        offset + bytes <= current.bytes.toLong() -> return AgentsUpdate(state)
        else -> {
            next = current.copy(gap = true)
            reread = open.threadId
        }
    }
    return AgentsUpdate(state.copy(open = open.copy(streaming = open.streaming + (event.itemId to next))), reread)
}

internal fun AgentsModel.itemChanged(state: AgentsState, event: Event.AgentItemChanged): AgentsUpdate {
    val open = state.open?.takeIf { it.threadId == event.thread } ?: return AgentsUpdate(state)
    val item = event.item
    val reread = if (open.loaded && item.seq > open.lastSeq + 1uL) open.threadId else null
    val index = open.items.indexOfFirst { it.seq == item.seq }
    val items = if (index >= 0) {
        open.items.toMutableList().also { it[index] = item }
    } else {
        val at = open.items.indexOfFirst { it.seq > item.seq }.let { if (it < 0) open.items.size else it }
        open.items.toMutableList().also { it.add(at, item) }
    }
    val kept = if (items.size > MAX_ITEMS) items.takeLast(MAX_ITEMS) else items
    return AgentsUpdate(
        state.copy(
            open = open.copy(
                items = kept,
                // A thought that hasn't ended keeps the text that arrived for it.
                streaming = if (thinking(item)) open.streaming else open.streaming - item.id,
                moreBefore = open.moreBefore || kept.size < items.size,
            ),
        ),
        reread,
    )
}

/**
 * What was [shown] before the items of the newest page just [read] (coming back, or connected again), so a
 * reader up there keeps their place: earlier pages they loaded. None when items may be missing in between
 * (the page's first isn't one that was shown), or when one of them was still under way and may have ended.
 */
internal fun AgentsModel.stillBefore(read: List<AgentItem>, shown: List<AgentItem>): List<AgentItem> {
    val first = read.firstOrNull() ?: return emptyList()
    if (shown.none { it.seq == first.seq && it.id == first.id }) return emptyList()
    val older = shown.filter { it.seq < first.seq }
    return if (runningTool(older) == null && older.none { thinking(it) }) older else emptyList()
}

/**
 * An item whose text still arrives as deltas: a thought that hasn't ended,
 * or a plan Codex is still writing (it opens empty, then its text streams).
 */
internal fun AgentsModel.thinking(item: AgentItem): Boolean = when (item.kind) {
    AgentItemKind.REASONING -> item.endMs == null
    AgentItemKind.PLAN -> item.endMs == null && item.text.isNullOrEmpty()
    AgentItemKind.USER, AgentItemKind.ASSISTANT, AgentItemKind.TOOL, AgentItemKind.NOTICE, AgentItemKind.QUESTION -> false
}
