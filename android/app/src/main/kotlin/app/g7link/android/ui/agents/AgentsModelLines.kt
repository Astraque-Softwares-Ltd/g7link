// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import app.g7link.core.AgentAskOutcome
import app.g7link.core.AgentItem
import app.g7link.core.AgentItemKind
import app.g7link.core.AgentMark
import app.g7link.core.AgentMarkKind
import app.g7link.core.AgentPlanState
import app.g7link.core.AgentPlanStatus
import app.g7link.core.AgentPlanStep
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionState
import app.g7link.core.AgentStreaming
import app.g7link.core.AgentThreadState
import app.g7link.core.AgentToolStatus
import app.g7link.core.AgentTurnPaths

// ---- What a thread is doing now ----

/** The tool still running last in the transcript: its command or change shows under "Now". */
fun AgentsModel.runningTool(items: List<AgentItem>): AgentItem? =
    items.lastOrNull { it.kind == AgentItemKind.TOOL && it.tool?.status == AgentToolStatus.RUNNING }

/**
 * The plan "Implement" and "Change the plan" act on: the thread's newest
 * plan, while it's proposed (contract §Q6.1 "Plan"); null otherwise.
 */
fun AgentsModel.newestProposedPlan(items: List<AgentItem>): String? {
    val newest = items.lastOrNull { it.kind == AgentItemKind.PLAN } ?: return null
    // A plan without a state reads as proposed (the FFI's rule).
    val proposed = when (newest.planState) {
        AgentPlanState.PROPOSED, null -> true
        AgentPlanState.IMPLEMENTED, AgentPlanState.REPLACED -> false
    }
    return newest.id.takeIf { proposed }
}

/** How many of a plan's steps are done. */
fun AgentsModel.planDone(plan: List<AgentPlanStep>): Int = plan.count { it.status == AgentPlanStatus.COMPLETED }

/** Time since a state began, as a clock shows it: "0:42", "4:12", "1:05:09". */
fun AgentsModel.elapsed(ms: Long): String {
    val total = (ms.coerceAtLeast(0L) / 1000L)
    val hours = total / 3600L
    val minutes = (total % 3600L) / 60L
    val seconds = total % 60L
    return if (hours > 0L) {
        "$hours:${two(minutes)}:${two(seconds)}"
    } else {
        "$minutes:${two(seconds)}"
    }
}

private fun AgentsModel.two(value: Long): String = if (value < 10L) "0$value" else value.toString()

// ---- Home ----

/**
 * Home's Agents line (see [HomeLine]): a request first, counting every one
 * the phone knows of (the threads' own counts when it hasn't heard of them
 * all) and sessions on the PC that wait for an answer as the agent reported
 * it (a guess never counts); then what works, threads before sessions; then
 * the thread that ran last; else Start.
 */
fun AgentsModel.homeLine(state: AgentsState): HomeLine {
    val threads = state.listed
    val waitingThreads = threads.filter { needsYou(it) }
    val threadRequests = maxOf(
        state.asks.size + state.questions.size,
        threads.sumOf { it.asks.toInt() + it.asking.toInt() },
        waitingThreads.size,
    )
    val waitingSessions = state.sessions.filter { needsYouExactly(it) }
    val needs = threadRequests + waitingSessions.size
    if (needs > 0) {
        val asker = state.asks.values.minByOrNull { it.expiresMs }?.agent
            ?: state.questions.values.minByOrNull { it.expiresMs }?.agent
            ?: waitingThreads.maxByOrNull { it.updatedMs }?.agent
            ?: waitingSessions.maxByOrNull { it.updatedMs }?.agent
            ?: ""
        return HomeLine.NeedsYou(asker, needs)
    }
    val working = threads.filter { it.state == AgentThreadState.WORKING }
    if (working.isNotEmpty()) {
        val one = working.maxBy { it.updatedMs }
        return HomeLine.Working(one.agent, one.sinceMs?.takeIf { it > 0L }, working.size, sessions = false)
    }
    val workingSessions = state.sessions.filter { it.state == AgentSessionState.WORKING }
    if (workingSessions.isNotEmpty()) {
        val one = workingSessions.maxBy { it.updatedMs }
        return HomeLine.Working(one.agent, one.sinceMs?.takeIf { it > 0L }, workingSessions.size, sessions = true)
    }
    val last = threads.filterNot { running(it) }.maxByOrNull { it.updatedMs }
    return if (last != null) HomeLine.Finished(last.title, status(last), last.updatedMs) else HomeLine.Start
}

/**
 * The drawer's groups, as a folder orders its rows (requests first, then
 * the newest): Needs you (a request waits; a session's guessed wait after
 * the ones its agent reported), Working, Pinned, Recent (everything else
 * that stopped). Sessions the PC lists sit in them beside the threads, so a
 * session today is never below last month's threads. Archived and snoozed
 * threads are on their shelves, not here.
 */
fun AgentsModel.drawerGroups(state: AgentsState): DrawerGroups {
    val needsYou = ArrayList<ProjectItem>()
    val working = ArrayList<ProjectItem>()
    val pinned = ArrayList<ProjectItem>()
    val recent = ArrayList<ProjectItem>()
    val items = state.listed.map { ProjectItem.Thread(it) } + AgentProjects.sessionsShown(state).map { ProjectItem.Session(it) }
    for (item in items.sortedWith(compareByDescending<ProjectItem> { it.updatedMs }.thenBy { it.key })) {
        when (AgentProjects.rank(item)) {
            ProjectRank.NEEDS_YOU, ProjectRank.MAY_NEED_YOU -> needsYou += item
            ProjectRank.RUNNING -> working += item
            ProjectRank.PINNED -> pinned += item
            ProjectRank.REST -> recent += item
        }
    }
    // Reported waits before guessed ones; the sort keeps the newest first within each.
    needsYou.sortBy { AgentProjects.rank(it) }
    return DrawerGroups(needsYou, working, recent, pinned)
}

// ---- The timeline's inputs (contract §P6.1) ----

/**
 * What the open thread's rows are made from, or null before its first page:
 * its items, the text still arriving, its state, the requests at their steps
 * and the rows opened. Equal inputs make equal rows, so the rows are made
 * again only when this changes (an item, a delta, the state, a request, a tap).
 */
fun AgentsModel.timelineInput(state: AgentsState, threadId: String, openKeys: Set<String>, held: (String) -> Boolean = { false }): TimelineInput? {
    val open = state.open?.takeIf { it.threadId == threadId && it.loaded } ?: return null
    val thread = state.thread(threadId) ?: return null
    val streaming = open.streaming
        .filter { (_, text) -> !text.gap || text.text.isNotEmpty() }
        .map { (id, text) -> AgentStreaming(itemId = id, seq = text.seq, kind = text.kind, text = text.text) }
        .sortedBy { it.seq }
    return TimelineInput(
        key = threadId,
        items = open.items,
        streaming = streaming,
        state = thread.state,
        stateSinceMs = thread.sinceMs ?: 0L,
        marks = marks(state, threadId, held),
        open = openKeys.sorted(),
        questions = state.questionsFor(threadId),
        turns = open.turns,
        turnFiles = open.turnFiles.entries.sortedBy { it.key }.map { (turn, files) -> AgentTurnPaths(turn, files) },
        leftOut = open.leftOut,
        reading = open.reading,
    )
}

/** A followed session's rows: its items as they are, no requests (they're answered on the PC). */
fun AgentsModel.sessionTimelineInput(open: OpenSession, session: AgentSession, openKeys: Set<String>): TimelineInput? {
    if (!open.loaded || open.sessionId != session.id) return null
    val threadState = when (session.state) {
        AgentSessionState.WORKING -> AgentThreadState.WORKING
        AgentSessionState.NEEDS_YOU, AgentSessionState.MAY_NEED_YOU -> AgentThreadState.WAITING
        AgentSessionState.IDLE, AgentSessionState.ENDED -> AgentThreadState.DONE
    }
    return TimelineInput(
        key = "session:${session.id}",
        items = open.items,
        streaming = emptyList(),
        state = threadState,
        stateSinceMs = session.sinceMs ?: 0L,
        marks = emptyList(),
        open = openKeys.sorted(),
        leftOut = open.leftOut,
        reading = open.reading,
    )
}

/**
 * The requests of a thread at their steps: each waiting one ([AgentMarkKind.HELD]
 * while the typing guard holds it), and those answered while it was open when
 * the mark says something the step's own line doesn't (reconcile file, item 7):
 * an answer from another device, one that expired or was cancelled. An answer
 * given here shows only in the step's line; a step the PC's rule allowed
 * (`AgentTool.byRule`) gets its "Allowed by your rule" mark from the FFI.
 */
fun AgentsModel.marks(state: AgentsState, threadId: String, held: (String) -> Boolean = { false }): List<AgentMark> {
    val waiting = state.asksFor(threadId).map { ask ->
        // item_id, kind, by (`by` is a soft keyword in Kotlin, so not named here).
        AgentMark(ask.item.orEmpty(), if (held(ask.token)) AgentMarkKind.HELD else AgentMarkKind.WAITING, "")
    } + state.questionsFor(threadId).map { question ->
        // A question's mark sits under its Question row, as a request's under its step (contract §Q2.3).
        AgentMark(question.itemId, if (held(question.token)) AgentMarkKind.HELD else AgentMarkKind.WAITING, "")
    }
    val open = state.open?.takeIf { it.threadId == threadId } ?: return waiting
    val answered = open.resolved.mapNotNull { ask ->
        val kind = when (ask.outcome) {
            AgentAskOutcome.ALLOWED -> if (ask.here) null else AgentMarkKind.ALLOWED
            AgentAskOutcome.DENIED -> if (ask.here) null else AgentMarkKind.DENIED
            AgentAskOutcome.EXPIRED -> AgentMarkKind.EXPIRED
            AgentAskOutcome.CANCELLED -> AgentMarkKind.CANCELLED
        } ?: return@mapNotNull null
        AgentMark(ask.itemId.orEmpty(), kind, ask.byName.orEmpty())
    }
    // A question that ended says how on its row: answered (here, or on another device), dismissed, not answered.
    val questionsEnded = open.resolvedQuestions.map { question ->
        val kind = when (question.outcome) {
            QuestionOutcome.ANSWERED -> AgentMarkKind.ALLOWED
            QuestionOutcome.DISMISSED -> AgentMarkKind.DENIED
            QuestionOutcome.EXPIRED -> AgentMarkKind.EXPIRED
            QuestionOutcome.CANCELLED -> AgentMarkKind.CANCELLED
        }
        AgentMark(question.itemId, kind, if (question.here) "" else question.byName.orEmpty())
    }
    // One mark per step: a request asked again after an answer shows as waiting.
    val waitingAt = waiting.mapNotNullTo(HashSet()) { it.itemId.ifEmpty { null } }
    return (answered + questionsEnded).filter { it.itemId.isEmpty() || it.itemId !in waitingAt } + waiting
}
