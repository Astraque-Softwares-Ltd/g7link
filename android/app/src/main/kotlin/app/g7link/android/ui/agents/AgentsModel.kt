// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import app.g7link.core.AgentAsk
import app.g7link.core.AgentAskKind
import app.g7link.core.AgentCachedItems
import app.g7link.core.AgentCachedThreads
import app.g7link.core.AgentCatalog
import app.g7link.core.AgentHeld
import app.g7link.core.AgentPage
import app.g7link.core.AgentPlanStatus
import app.g7link.core.AgentPlanStep
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionPage
import app.g7link.core.AgentSessionState
import app.g7link.core.AgentThread
import app.g7link.core.AgentThreadState
import app.g7link.core.AgentTurn
import app.g7link.core.AgentTurnFile
import app.g7link.core.Event

/** The pure part of Agents on the phone: folding events and replies into [AgentsState]. */
object AgentsModel {
    /** The longest prompt or reply the phone sends: the wire allows 8192 bytes (§2.2). */
    const val MAX_PROMPT_CHARS = 8000
    const val MAX_PROMPT_BYTES = 8192

    /** The most questions a PC can make the phone keep. */
    private const val MAX_QUESTIONS = 64

    /** Items read per page, and the most the phone keeps for the open thread. */
    const val PAGE = 50
    internal const val MAX_ITEMS = 1000
    internal const val MAX_RESOLVED = 50
    private const val MAX_THREADS = 200

    /** The most sessions a PC lists (§3), and the most items kept for the followed one. */
    private const val MAX_SESSIONS = 50
    internal const val MAX_SESSION_ITEMS = 400

    /** Streaming text stops growing past this; the finished item replaces it anyway. */
    internal const val MAX_STREAM_CHARS = 20_000

    /** How the host appends a usage limit's reset time to the error message. */
    private const val RESETS_MARKER = "|resets_ms="

    /** Error codes the phone tells apart (contract §2.2, reconcile file). */
    private const val USAGE_LIMIT = "usage_limit"
    private const val LOGIN = "login"

    /** The PC an agent event is about, or null for any other event. */
    fun pcOf(event: Event): String? = when (event) {
        is Event.AgentCatalog -> event.id
        is Event.AgentThreadChanged -> event.id
        is Event.AgentThreadRemoved -> event.id
        is Event.AgentDelta -> event.id
        is Event.AgentItemChanged -> event.id
        is Event.AgentDone -> event.id
        is Event.AgentAsk -> event.id
        is Event.AgentAsked -> event.id
        is Event.AgentSessionChanged -> event.id
        is Event.AgentSessionRemoved -> event.id
        is Event.AgentSessionItem -> event.id
        is Event.AgentQuestion -> event.id
        is Event.AgentQuestioned -> event.id
        is Event.AgentDraftChanged -> event.id
        is Event.AgentTurn -> event.id
        is Event.AgentCut -> event.id
        is Event.AgentImport -> event.id
        is Event.AgentOutbox -> event.id
        is Event.AgentPresence -> event.id
        is Event.AgentHandoff -> event.id
        is Event.AgentBeside -> event.id
        is Event.AgentGit -> event.id
        is Event.AgentGitJob -> event.id
        is Event.AgentScriptRun -> event.id
        else -> null
    }

    /** Folds one of a PC's agent events into its state. */
    fun reduce(state: AgentsState, event: Event): AgentsUpdate = when (event) {
        // No catalog: nothing can run there, or this phone's access was turned off.
        is Event.AgentCatalog ->
            if (event.catalog == null) AgentsUpdate(AgentsState()) else AgentsUpdate(state.copy(catalog = event.catalog))
        is Event.AgentThreadChanged -> AgentsUpdate(withGitOf(withThread(state, event.thread), event.thread))
        is Event.AgentThreadRemoved -> AgentsUpdate(removed(state, event.thread))
        is Event.AgentDelta -> delta(state, event)
        is Event.AgentItemChanged -> itemChanged(state, event)
        is Event.AgentDone -> {
            val next = withGitOf(withThread(state, event.thread), event.thread)
            val open = next.open
            // The finished text always comes before the end; text still streaming means some was missed.
            val reread = if (open != null && open.threadId == event.thread.id && open.streaming.isNotEmpty()) open.threadId else null
            AgentsUpdate(next, reread)
        }
        is Event.AgentAsk -> AgentsUpdate(withAsk(state, event.ask))
        is Event.AgentAsked -> AgentsUpdate(asked(state, event.token, event.thread, event.outcome, event.byName))
        // The PC sends these only while it lets this phone see its sessions.
        is Event.AgentSessionChanged -> AgentsUpdate(withSession(state, event.session))
        is Event.AgentSessionRemoved -> AgentsUpdate(sessionRemoved(state, event.session))
        is Event.AgentSessionItem -> AgentsUpdate(withSessionItem(state, event.session, event.item))
        is Event.AgentQuestion -> AgentsUpdate(withQuestion(state, AgentControlFfi.question(event.question)))
        is Event.AgentQuestioned -> AgentsUpdate(
            questioned(state, event.token, event.thread, AgentControlFfi.outcome(event.outcome), event.byName),
        )
        is Event.AgentDraftChanged -> AgentsUpdate(draftChanged(state, event.key, event.rev))
        is Event.AgentTurn -> AgentsUpdate(withTurn(state, event.thread, event.turn))
        is Event.AgentCut -> cut(state, event.thread, event.fromSeq, event.toSeq, event.restored)
        is Event.AgentImport -> AgentsUpdate(state.copy(importing = event.progress))
        is Event.AgentOutbox -> AgentsUpdate(state.copy(held = event.held.take(MAX_HELD)))
        // Source control (contract §SC6.1): the strip's summary, and a job's new lines.
        is Event.AgentGit -> AgentsUpdate(
            state.copy(gitStrips = AgentGitStrips.put(state.gitStrips, event.thread, AgentGitFfi.stripOf(state.gitStrips[event.thread], event))),
        )
        is Event.AgentGitJob -> AgentsUpdate(withJob(state, AgentGitFfi.job(event.job)))
        // A script's run (phase 6 §X5.2): its new lines and its state.
        is Event.AgentScriptRun -> AgentsUpdate(withRun(state, AgentGitFfi.scriptRun(event.run)))
        else -> AgentsUpdate(state)
    }

    /** A status this phone read: the strip follows it. */
    fun withGitStatus(state: AgentsState, threadId: String, status: GitStatus): AgentsState =
        state.copy(gitStrips = AgentGitStrips.put(state.gitStrips, threadId, AgentGitStrips.fromStatus(state.gitStrips[threadId], status)))

    /** The strip this phone kept, while the PC is away. */
    fun withGitStrip(state: AgentsState, threadId: String, strip: GitStrip): AgentsState =
        state.copy(gitStrips = AgentGitStrips.put(state.gitStrips, threadId, strip))

    /** A job's new lines from `agent.git.progress`. */
    fun withJob(state: AgentsState, job: GitJob): AgentsState = state.copy(gitJobs = AgentJobs.kept(state.gitJobs, job))

    /** A job as the PC answered (started, read again, stopped): it replaces what was kept. */
    fun withJobRead(state: AgentsState, job: GitJob): AgentsState = state.copy(gitJobs = AgentJobs.kept(state.gitJobs, job, read = true))

    // ---- Project scripts (phase 6 §X5.2) ----

    /** A run's new lines from `agent.script`. */
    fun withRun(state: AgentsState, run: ScriptRun): AgentsState = state.copy(scriptRuns = AgentScripts.kept(state.scriptRuns, run))

    /** A run as the PC answered (started, listed, read, stopped): it replaces what was kept. */
    fun withRunRead(state: AgentsState, run: ScriptRun): AgentsState = state.copy(scriptRuns = AgentScripts.kept(state.scriptRuns, run, read = true))

    // ---- History and undo (contract §U7, §U8.3, §U9) ----

    /** The most held messages a PC can make the phone keep (the core keeps 20 a PC). */
    private const val MAX_HELD = 64

    /** The most draft changes remembered (the PC keeps 64 drafts). */
    private const val MAX_DRAFT_CHANGES = 64

    /** The most files kept for one turn's Changes row (the render crate shows 20). */
    private const val MAX_TURN_FILES = 20

    /** A draft changed elsewhere: its newest rev, remembered until the composer reads it. */
    fun draftChanged(state: AgentsState, key: String, rev: ULong): AgentsState {
        if (key.isEmpty() || state.draftChanges[key] == rev) return state
        val changes = state.draftChanges - key + (key to rev)
        return state.copy(draftChanges = if (changes.size > MAX_DRAFT_CHANGES) changes.entries.drop(changes.size - MAX_DRAFT_CHANGES).associate { it.toPair() } else changes)
    }

    /** The open thread's turns as the PC listed them (newest first there; kept in turn order here). */
    fun withTurns(state: AgentsState, threadId: String, turns: List<AgentTurn>): AgentsState {
        val open = state.open?.takeIf { it.threadId == threadId } ?: return state
        val sorted = turns.distinctBy { it.turn }.sortedBy { it.turn }
        val kept = sorted.mapTo(HashSet()) { it.turn }
        return state.copy(open = open.copy(turns = sorted, turnFiles = open.turnFiles.filterKeys { it in kept }))
    }

    /** A turn started, ended, or its restore point settled. */
    fun withTurn(state: AgentsState, threadId: String, turn: AgentTurn): AgentsState {
        val open = state.open?.takeIf { it.threadId == threadId } ?: return state
        val before = open.turns.firstOrNull { it.turn == turn.turn }
        if (before == turn) return state
        // Its files may have changed with its restore point: read again when wanted.
        val files = if (before != null && (before.checkpoint != turn.checkpoint || before.files != turn.files)) open.turnFiles - turn.turn else open.turnFiles
        return state.copy(open = open.copy(turns = AgentTurns.with(open.turns, turn), turnFiles = files))
    }

    /** A turn's first files, for its Changes row. */
    fun withTurnFiles(state: AgentsState, threadId: String, turn: UInt, files: List<AgentTurnFile>): AgentsState {
        val open = state.open?.takeIf { it.threadId == threadId } ?: return state
        return state.copy(open = open.copy(turnFiles = open.turnFiles + (turn to files.take(MAX_TURN_FILES))))
    }

    /**
     * Messages [fromSeq] to [toSeq] left a thread (a rewind): they're dropped
     * from the open transcript with their turns; [restored] (its undo) reads it
     * again.
     */
    fun cut(state: AgentsState, threadId: String, fromSeq: ULong, toSeq: ULong, restored: Boolean): AgentsUpdate {
        val open = state.open?.takeIf { it.threadId == threadId } ?: return AgentsUpdate(state)
        if (restored) return AgentsUpdate(state, threadId)
        if (toSeq < fromSeq) return AgentsUpdate(state)
        val range = fromSeq..toSeq
        val turns = open.turns.filterNot { it.promptSeq in range }
        val kept = turns.mapTo(HashSet()) { it.turn }
        return AgentsUpdate(
            state.copy(
                open = open.copy(
                    items = open.items.filterNot { it.seq in range },
                    streaming = open.streaming.filterValues { it.seq !in range },
                    resolved = open.resolved.filter { it.afterSeq < fromSeq },
                    turns = turns,
                    turnFiles = open.turnFiles.filterKeys { it in kept },
                ),
            ),
        )
    }

    /** The PC's list of one shelf: replaces what was known of that shelf only. */
    fun withShelf(state: AgentsState, shelf: Shelf, threads: List<AgentThread>, nowMs: Long): AgentsState {
        val others = state.threads.filter { AgentShelves.shelfOf(it) != shelf && threads.none { t -> t.id == it.id } }
        val fresh = threads.distinctBy { it.id }
        val next = state.copy(threads = sorted((fresh + others).take(MAX_THREADS)), shelves = state.shelves + shelf)
        return if (shelf == Shelf.MAIN) next.copy(savedMs = null, listedMs = nowMs) else next
    }

    /**
     * What this phone saved of the PC's list, shown at once: only while the PC
     * hasn't given its own since (the live list always wins).
     */
    fun withSaved(state: AgentsState, saved: AgentCachedThreads): AgentsState {
        // The PC gave its list, or its threads are arriving: those win.
        if (state.listedMs != null || (state.threads.isNotEmpty() && state.savedMs == null) || saved.threads.isEmpty()) return state
        val savedMs = saved.savedMs ?: return state
        return state.copy(threads = sorted(saved.threads.distinctBy { it.id }.take(MAX_THREADS)), savedMs = savedMs)
    }

    /** What this phone saved of a thread, shown at once while the PC's page hasn't come. */
    fun withSavedItems(state: AgentsState, threadId: String, saved: AgentCachedItems): AgentsState {
        val known = saved.thread?.takeIf { it.id == threadId && state.thread(threadId) == null }?.let { withThread(state, it) } ?: state
        val open = known.open?.takeIf { it.threadId == threadId } ?: return known
        if (open.loaded && open.savedMs == null) return known
        val savedMs = saved.savedMs ?: return known
        val items = saved.items.distinctBy { it.seq }.sortedBy { it.seq }.let { if (it.size > MAX_ITEMS) it.takeLast(MAX_ITEMS) else it }
        if (items.isEmpty()) return known
        return known.copy(open = open.copy(items = items, loaded = true, savedMs = savedMs, moreBefore = false))
    }

    /** Marks shown at once on [ids] (the PC's answer replaces them, a refusal puts [before] back). */
    fun marked(state: AgentsState, ids: Collection<String>, change: MarkChange): AgentsState {
        val set = ids.toSet()
        if (set.isEmpty()) return state
        return state.copy(threads = sorted(state.threads.map { if (it.id in set) AgentMarks.applied(it, change) else it }))
    }

    /** The threads as they were before a mark the PC refused. */
    fun unmarked(state: AgentsState, before: List<AgentThread>): AgentsState =
        before.fold(state) { acc, thread -> if (acc.thread(thread.id) != null) withThread(acc, thread) else acc }

    /** The PC's answer to a mark, rename, rewind or fork: each thread as it is now. */
    fun withThreadsChanged(state: AgentsState, threads: List<AgentThread>): AgentsState =
        threads.fold(state) { acc, thread -> withThread(acc, thread) }

    /** The PC took a held message or its state changed: the outbox as the core has it. */
    fun withHeld(state: AgentsState, held: List<AgentHeld>): AgentsState =
        if (state.held == held) state else state.copy(held = held.take(MAX_HELD))

    // ---- Questions (contract §Q4.4) ----

    /** A question asked, or asked again: kept by token, the oldest dropped past a bound. */
    fun withQuestion(state: AgentsState, question: QuestionInfo): AgentsState {
        if (question.token.isEmpty() || question.threadId.isEmpty()) return state
        // A question with nothing to answer can't be shown: a secret one has no asks by rule, any other must.
        if (!question.secret && question.asks.isEmpty()) return state
        val questions = state.questions + (question.token to question)
        val kept = if (questions.size > MAX_QUESTIONS) {
            questions.values.sortedBy { it.createdMs }.takeLast(MAX_QUESTIONS).associateBy { it.token }
        } else {
            questions
        }
        return state.copy(questions = kept)
    }

    /**
     * A question ended: answered on some device, dismissed, expired, or its
     * turn ended. While its thread is open, how it ended stays as its row's mark.
     */
    fun questioned(
        state: AgentsState,
        token: String,
        threadId: String,
        outcome: QuestionOutcome,
        byName: String? = null,
    ): AgentsState {
        val question = state.questions[token]
        val here = token in state.replying
        val open = state.open
        val nextOpen = if (open != null && open.threadId == threadId && question != null && question.itemId.isNotEmpty()) {
            val resolved = ResolvedQuestion(
                token = token,
                itemId = question.itemId,
                outcome = outcome,
                here = here,
                byName = byName?.takeIf { it.isNotBlank() },
            )
            open.copy(resolvedQuestions = (open.resolvedQuestions.filterNot { it.token == token } + resolved).takeLast(MAX_RESOLVED))
        } else {
            open
        }
        if (question == null && !here && nextOpen === open) return state
        return state.copy(questions = state.questions - token, replying = state.replying - token, open = nextOpen)
    }

    /** A thread's waiting questions as a page lists them, replacing what was known. */
    fun withQuestionsOf(state: AgentsState, threadId: String, questions: List<QuestionInfo>): AgentsState {
        val others = state.questions.filterValues { it.threadId != threadId }
        val fresh = questions
            .filter { it.threadId == threadId && it.token.isNotEmpty() && (it.secret || it.asks.isNotEmpty()) }
            .associateBy { it.token }
        return state.copy(
            questions = others + fresh,
            replying = state.replying.filter { it in others || it in fresh }.toSet(),
        )
    }

    /** This phone sent an answer to, or dismissed, [token]. */
    fun replying(state: AgentsState, token: String): AgentsState =
        if (token in state.questions) state.copy(replying = state.replying + token) else state

    /** A reply that didn't go through: gone removes the question, anything else lets it be answered again. */
    fun replyFailed(state: AgentsState, token: String, failure: AgentFailure): AgentsState =
        if (failure == AgentFailure.NOT_FOUND) {
            state.copy(questions = state.questions - token, replying = state.replying - token)
        } else {
            state.copy(replying = state.replying - token)
        }

    // ---- Sessions started on the PC (§3) ----

    /** The PC's list, as it sent it: it lets this phone see them. */
    fun withSessions(state: AgentsState, sessions: List<AgentSession>): AgentsState =
        state.copy(sessions = sortedSessions(sessions.distinctBy { it.id }.take(MAX_SESSIONS)), sessionsAllowed = true, sessionsUnsupported = false)

    /** The PC's switch for this phone is off: nothing listed until it's allowed there. */
    fun sessionsOff(state: AgentsState): AgentsState =
        state.copy(sessions = emptyList(), sessionsAllowed = false, sessionsUnsupported = false)

    /** The PC doesn't list sessions (an older G7 Link, or no host). */
    fun sessionsUnsupported(state: AgentsState): AgentsState =
        state.copy(sessions = emptyList(), sessionsAllowed = null, sessionsUnsupported = true)

    /** One session, added or replaced. */
    fun withSession(state: AgentsState, session: AgentSession): AgentsState {
        val others = state.sessions.filterNot { it.id == session.id }
        return state.copy(sessions = sortedSessions(others + session).take(MAX_SESSIONS), sessionsAllowed = true, sessionsUnsupported = false)
    }

    /**
     * The PC's order: what needs you (as the agent reported it) first, then
     * working, what may need you, idle, ended; the newest first within each.
     */
    fun sortedSessions(sessions: List<AgentSession>): List<AgentSession> =
        sessions.sortedWith(compareBy<AgentSession> { sessionRank(it) }.thenByDescending { it.updatedMs })

    private fun sessionRank(session: AgentSession): Int = when (session.state) {
        AgentSessionState.NEEDS_YOU -> if (session.guess) 2 else 0
        AgentSessionState.WORKING -> 1
        AgentSessionState.MAY_NEED_YOU -> 2
        AgentSessionState.IDLE -> 3
        AgentSessionState.ENDED -> 4
    }

    /** Waits for an answer as the agent reported it: counted on Home, unlike a guess ("May need you"). */
    /** How [session] reads in its status line, list row and the drawer: a usage limit over anything else. */
    fun sessionLook(session: AgentSession): SessionLook = when {
        session.limit != null -> SessionLook.LIMITED
        needsYouExactly(session) -> SessionLook.NEEDS_YOU
        mayNeedYou(session) -> SessionLook.MAY_NEED_YOU
        session.state == AgentSessionState.WORKING -> SessionLook.WORKING
        session.state == AgentSessionState.IDLE -> SessionLook.IDLE
        else -> SessionLook.ENDED
    }

    /** When a session's usage limit resets, while that's still ahead; null when it isn't limited, the agent didn't say, or it's past. */
    fun sessionLimitResets(session: AgentSession, nowMs: Long): Long? = session.limit?.resetsMs?.takeIf { it > nowMs }

    /** Whether [ms] falls on the same local day as [nowMs]: the time alone says when, else the weekday too. */
    fun sameDay(ms: Long, nowMs: Long, zone: java.util.TimeZone): Boolean {
        val a = java.util.Calendar.getInstance(zone).apply { timeInMillis = ms }
        val b = java.util.Calendar.getInstance(zone).apply { timeInMillis = nowMs }
        return a.get(java.util.Calendar.YEAR) == b.get(java.util.Calendar.YEAR) &&
            a.get(java.util.Calendar.DAY_OF_YEAR) == b.get(java.util.Calendar.DAY_OF_YEAR)
    }

    fun needsYouExactly(session: AgentSession): Boolean =
        session.state == AgentSessionState.NEEDS_YOU && !session.guess

    /** Looks like it waits, guessed from its file: shown as "May need you", never counted. */
    fun mayNeedYou(session: AgentSession): Boolean =
        session.state == AgentSessionState.MAY_NEED_YOU || (session.state == AgentSessionState.NEEDS_YOU && session.guess)

    /** The session's view is on screen (or about to be). */
    fun sessionOpened(state: AgentsState, sessionId: String): AgentsState =
        if (state.openSession?.sessionId == sessionId) state else state.copy(openSession = OpenSession(sessionId))

    /** Left the session's view: its items are dropped. */
    fun sessionClosed(state: AgentsState, sessionId: String): AgentsState =
        if (state.openSession?.sessionId == sessionId) state.copy(openSession = null) else state

    /** The newest page of a session (on open, on coming back, on reconnecting). */
    fun withSessionPage(state: AgentsState, page: AgentSessionPage): AgentsState {
        val next = withSession(state, page.session)
        val open = next.openSession?.takeIf { it.sessionId == page.session.id } ?: return next
        val read = page.items.distinctBy { it.seq }.sortedBy { it.seq }
        val older = if (page.moreBefore) stillBefore(read, open.items) else emptyList()
        val items = older + read
        val more = if (older.isEmpty()) page.moreBefore else open.moreBefore
        val kept = if (items.size > MAX_SESSION_ITEMS) items.takeLast(MAX_SESSION_ITEMS) else items
        return next.copy(
            openSession = open.copy(items = kept, moreBefore = more || kept.size < items.size, loaded = true, removed = false),
        )
    }

    /** An older page of a session, read with `before`: goes in front of what's shown. */
    fun withOlderSessionPage(state: AgentsState, page: AgentSessionPage): AgentsState {
        val next = withSession(state, page.session)
        val open = next.openSession?.takeIf { it.sessionId == page.session.id } ?: return next
        val first = open.items.firstOrNull()?.seq ?: ULong.MAX_VALUE
        val older = page.items.filter { it.seq < first }.distinctBy { it.seq }.sortedBy { it.seq }
        val items = older + open.items
        // The newest are kept when there are too many; the oldest can be read again.
        val kept = if (items.size > MAX_SESSION_ITEMS) items.takeLast(MAX_SESSION_ITEMS) else items
        return next.copy(openSession = open.copy(items = kept, moreBefore = page.moreBefore || kept.size < items.size))
    }

    /**
     * Which step of the plan is under way, from 1 ("Step 4 of 5"): the first in
     * progress, else the first not done, else the last. Null without a plan.
     */
    fun planPosition(plan: List<AgentPlanStep>?): Int? {
        if (plan.isNullOrEmpty()) return null
        val inProgress = plan.indexOfFirst { it.status == AgentPlanStatus.IN_PROGRESS }
        if (inProgress >= 0) return inProgress + 1
        val pending = plan.indexOfFirst { it.status != AgentPlanStatus.COMPLETED }
        return if (pending >= 0) pending + 1 else plan.size
    }

    /**
     * The main list as the PC sent it: replaces the threads known of it, and
     * keeps those of the shelves (archived, snoozed) the PC lists apart.
     */
    fun withThreads(state: AgentsState, threads: List<AgentThread>, nowMs: Long? = null): AgentsState {
        val fresh = threads.distinctBy { it.id }
        val ids = fresh.mapTo(HashSet()) { it.id }
        val shelved = state.threads.filter { it.id !in ids && AgentShelves.shelfOf(it) != Shelf.MAIN }
        val next = state.copy(threads = sorted((fresh + shelved).take(MAX_THREADS)), savedMs = null)
        return if (nowMs != null) next.copy(listedMs = nowMs) else next
    }

    /** One thread, added or replaced. */
    fun withThread(state: AgentsState, thread: AgentThread): AgentsState {
        val others = state.threads.filterNot { it.id == thread.id }
        return state.copy(threads = sorted((others + thread).take(MAX_THREADS)))
    }

    /** Requests waiting first, then the most recently changed. */
    fun sorted(threads: List<AgentThread>): List<AgentThread> =
        threads.sortedWith(
            compareByDescending<AgentThread> { needsYou(it) }
                .thenByDescending { it.updatedMs },
        )

    /** The transcript of [threadId] is on screen (or about to be). */
    fun opened(state: AgentsState, threadId: String): AgentsState =
        if (state.open?.threadId == threadId) state else state.copy(open = OpenThread(threadId))

    /** Left the transcript: its items are dropped. */
    fun closed(state: AgentsState, threadId: String): AgentsState =
        if (state.open?.threadId == threadId) state.copy(open = null) else state

    /** The newest page of a thread (on open, on coming back, and after a gap). */
    fun withPage(state: AgentsState, page: AgentPage): AgentsState {
        val threadId = page.thread.id
        val withAsks = withAsksOf(withThread(state, page.thread), threadId, page.asks)
        val next = withQuestionsOf(withAsks, threadId, page.questions.map(AgentControlFfi::question))
        val open = next.open?.takeIf { it.threadId == threadId } ?: return next
        val read = page.items.distinctBy { it.seq }.sortedBy { it.seq }
        // What this phone saved doesn't say whether there's more before it.
        val older = if (page.moreBefore && open.savedMs == null) stillBefore(read, open.items) else emptyList()
        val whole = older + read
        val items = if (whole.size > MAX_ITEMS) whole.takeLast(MAX_ITEMS) else whole
        val pageIds = items.mapTo(HashSet()) { it.id }
        val newest = items.lastOrNull()?.seq ?: 0uL
        // Text still streaming past the page's end is an assistant message in progress: keep it.
        val streaming = open.streaming.filter { (id, text) -> id !in pageIds && text.seq > newest }.toMutableMap()
        // A thought still going on is in the page with its text so far, and its deltas carry on from there.
        for (item in items) {
            if (!thinking(item)) continue
            val text = item.text.orEmpty().take(MAX_STREAM_CHARS)
            val kept = open.streaming[item.id]
            streaming[item.id] = if (kept != null && kept.text.length >= text.length) {
                kept
            } else {
                StreamingText(item.seq, text, utf8Length(text), kind = item.kind)
            }
        }
        return next.copy(
            open = open.copy(
                items = items,
                streaming = streaming,
                moreBefore = (if (older.isEmpty()) page.moreBefore else open.moreBefore) || items.size < whole.size,
                loaded = true,
                resolved = open.resolved.filter { it.afterSeq >= (items.firstOrNull()?.seq ?: 0uL) },
                savedMs = null,
            ),
        )
    }

    /** An older page, read with `before`: goes in front of what's shown. */
    fun withOlder(state: AgentsState, page: AgentPage): AgentsState {
        val threadId = page.thread.id
        val next = withThread(state, page.thread)
        val open = next.open?.takeIf { it.threadId == threadId } ?: return next
        val first = open.items.firstOrNull()?.seq ?: ULong.MAX_VALUE
        val older = page.items.filter { it.seq < first }.distinctBy { it.seq }.sortedBy { it.seq }
        val items = older + open.items
        // The newest are kept when there are too many; the oldest can be read again.
        val kept = if (items.size > MAX_ITEMS) items.takeLast(MAX_ITEMS) else items
        return next.copy(
            open = open.copy(items = kept, moreBefore = page.moreBefore || kept.size < items.size),
        )
    }

    /** This phone sent an answer for [token]. */
    fun answering(state: AgentsState, token: String): AgentsState =
        if (token in state.asks) state.copy(answering = state.answering + token) else state

    /** An answer that didn't go through: gone ([AgentFailure.NOT_FOUND]) removes the request, anything else lets it be answered again. */
    fun answerFailed(state: AgentsState, token: String, failure: AgentFailure): AgentsState =
        if (failure == AgentFailure.NOT_FOUND) {
            state.copy(asks = state.asks - token, answering = state.answering - token)
        } else {
            state.copy(answering = state.answering - token)
        }

    /** A request or a question waits for an answer in it. */
    fun needsYou(thread: AgentThread): Boolean =
        thread.state == AgentThreadState.WAITING || thread.asks > 0u || thread.asking > 0u

    /** The thread's state as words: usage limits read as Paused, other failures as Failed, a plan-mode turn that ended as Plan ready. */
    fun status(thread: AgentThread): ThreadStatus = when (thread.state) {
        AgentThreadState.WORKING -> if (thread.asking > 0u) ThreadStatus.NeedsYou else ThreadStatus.Working
        AgentThreadState.WAITING -> ThreadStatus.NeedsYou
        AgentThreadState.DONE -> if (AgentControlFfi.mode(thread.mode) == ThreadMode.PLAN) ThreadStatus.PlanReady else ThreadStatus.Done
        AgentThreadState.INTERRUPTED -> ThreadStatus.Stopped
        AgentThreadState.FAILED -> failure(thread.error, thread.errorCode)
    }

    /**
     * A failed thread's error: a usage limit (code `usage_limit`; the host
     * appends `|resets_ms=<ms>` to the message when the CLI said when it resets)
     * is Paused, anything else Failed with the CLI's message, marked when the
     * agent is signed out (code `login`).
     */
    fun failure(error: String?, code: String? = null): ThreadStatus {
        val text = error?.trim().orEmpty()
        val marker = text.indexOf(RESETS_MARKER)
        val resets = if (marker >= 0) {
            text.substring(marker + RESETS_MARKER.length).takeWhile { it.isDigit() }.take(18).toLongOrNull()?.takeIf { it > 0L }
        } else {
            null
        }
        return when {
            code == USAGE_LIMIT || marker >= 0 -> ThreadStatus.Paused(resets)
            code == LOGIN -> ThreadStatus.Failed(shownError(text), login = true)
            // A host from before the code reached the phone: its strings are English.
            code == null && text.contains("usage limit", ignoreCase = true) -> ThreadStatus.Paused(null)
            else -> ThreadStatus.Failed(shownError(text))
        }
    }

    /** An error message without the host's machine-readable suffix. */
    fun shownError(error: String?): String? =
        error?.substringBefore(RESETS_MARKER)?.trim()?.ifEmpty { null }

    /** Whether a thread is running a turn: it can be stopped, not sent to. */
    fun running(thread: AgentThread): Boolean =
        thread.state == AgentThreadState.WORKING || thread.state == AgentThreadState.WAITING

    /** Whether text can be sent as a prompt or reply: not blank and within both limits. */
    fun fits(text: String): Boolean =
        text.isNotBlank() && text.length <= MAX_PROMPT_CHARS && utf8Length(text) <= MAX_PROMPT_BYTES

    /** Over a limit (as opposed to empty). */
    fun tooLong(text: String): Boolean = text.length > MAX_PROMPT_CHARS || utf8Length(text) > MAX_PROMPT_BYTES

    /**
     * Whether a request can be allowed from a notification: a command shown
     * whole on one line of at most 100 characters. Anything else is reviewed
     * in the app.
     */
    fun allowableInNotification(ask: AgentAsk): Boolean {
        if (ask.kind != AgentAskKind.COMMAND || ask.truncated) return false
        val command = ask.command?.trim() ?: return false
        return command.isNotEmpty() && command.length <= 100 && command.none { it == '\n' || it == '\r' }
    }

    /** Android lets an action require an unlocked phone from 12 (S) on. */
    const val NOTICE_AUTH_SDK = 31

    /** The longest option label a notification button takes; longer ones are answered in the app. */
    const val MAX_NOTICE_OPTION_CHARS = 20

    /** The most a reason given with Deny may be: the wire's `MAX_DENY_MESSAGE`. */
    const val MAX_DENY_BYTES = 2000

    /**
     * Whether [question] can be answered from its notification, and how
     * (contract §V3.2): on Android 12 or later, not secret, exactly one ask
     * that takes one answer, every option one line of at most 20 characters,
     * and two options (with "Type" when the ask takes the user's own words) or
     * three that don't. Anything else is answered in the app.
     */
    fun answerableInNotification(question: QuestionInfo, sdkInt: Int): NoticeAnswers? {
        if (sdkInt < NOTICE_AUTH_SDK || question.secret) return null
        val ask = question.asks.singleOrNull() ?: return null
        if (ask.multi || ask.id.isEmpty()) return null
        val labels = ask.options.map { it.label }
        val fit = labels.all { label ->
            label.isNotBlank() &&
                label.codePointCount(0, label.length) <= MAX_NOTICE_OPTION_CHARS &&
                label.none { it == '\n' || it == '\r' || it == ' ' || it == ' ' }
        }
        if (!fit || labels.toSet().size != labels.size) return null
        return when {
            labels.size == 2 -> NoticeAnswers(ask.id, labels, type = ask.other)
            labels.size == 3 && !ask.other -> NoticeAnswers(ask.id, labels, type = false)
            else -> null
        }
    }

    /**
     * The reason typed under "Say why", as it's sent: trimmed, cut on a
     * character boundary at the wire's 2000 bytes; null when nothing was typed
     * (nothing is sent then).
     */
    fun denyReason(typed: CharSequence?): String? =
        typed?.toString()?.trim()?.ifEmpty { null }?.let { cutUtf8(it, MAX_DENY_BYTES).trimEnd() }

    /** An answer typed under "Type": trimmed, at most the wire's 500 bytes; null when empty. */
    fun typedAnswer(typed: CharSequence?): String? =
        typed?.toString()?.trim()?.ifEmpty { null }?.let { cutUtf8(it, QuestionDock.MAX_OTHER_BYTES).trimEnd() }

    /**
     * The answer an option or typed words from a notification sends, read from
     * the question as it is now; null when it's gone or changed (the question
     * is no longer answerable there, its ask isn't [askId], the option isn't
     * there, or the words don't fit).
     */
    fun noticeAnswer(question: QuestionInfo?, askId: String, option: Int?, typed: String?, sdkInt: Int): QuestionAnswer? {
        val answers = question?.let { answerableInNotification(it, sdkInt) } ?: return null
        if (answers.askId != askId) return null
        return when {
            option != null && typed == null -> answers.options.getOrNull(option)?.let { QuestionAnswer(askId, listOf(it), other = null) }
            option == null && typed != null && answers.type ->
                typed.takeIf { it.isNotBlank() && utf8Length(it) <= QuestionDock.MAX_OTHER_BYTES }?.let { QuestionAnswer(askId, emptyList(), other = it) }
            else -> null
        }
    }

    /** [text] cut to at most [maxBytes] of UTF-8, never inside a character. */
    fun cutUtf8(text: String, maxBytes: Int): String {
        if (maxBytes <= 0) return ""
        var bytes = 0
        var i = 0
        while (i < text.length) {
            val c = text[i]
            val pair = Character.isHighSurrogate(c) && i + 1 < text.length && Character.isLowSurrogate(text[i + 1])
            val size = when {
                c.code < 0x80 -> 1
                c.code < 0x800 -> 2
                pair -> 4
                else -> 3
            }
            if (bytes + size > maxBytes) return text.substring(0, i)
            bytes += size
            i += if (pair) 2 else 1
        }
        return text
    }

    /** The command or change a request shows; null when it shows only its title. */
    fun askBody(ask: AgentAsk): String? = when (ask.kind) {
        AgentAskKind.COMMAND -> ask.command
        AgentAskKind.EDIT -> ask.diff ?: ask.path
        AgentAskKind.OTHER -> ask.command ?: ask.diff
    }?.takeIf { it.isNotBlank() }

    /** A PC's device id is longer than the wire's ids (z-base-32 of 32 bytes). */
    const val MAX_PC_ID = 128

    /** An id from outside (an intent, a notification): `[a-z0-9]`, 1 to [max] long (§2.2 limits). */
    fun isId(value: String, max: Int = 40): Boolean =
        value.length in 1..max && value.all { it in 'a'..'z' || it in '0'..'9' }

    /** UTF-8 length without encoding, as the wire's byte offsets and limits count. */
    fun utf8Length(text: String): Int {
        var bytes = 0
        var i = 0
        while (i < text.length) {
            val c = text[i]
            when {
                c.code < 0x80 -> bytes += 1
                c.code < 0x800 -> bytes += 2
                Character.isHighSurrogate(c) && i + 1 < text.length && Character.isLowSurrogate(text[i + 1]) -> {
                    bytes += 4
                    i++
                }
                else -> bytes += 3
            }
            i++
        }
        return bytes
    }
}
