// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.runtime.Immutable
import app.g7link.core.AgentAsk
import app.g7link.core.AgentAskOutcome
import app.g7link.core.AgentCatalog
import app.g7link.core.AgentHeld
import app.g7link.core.AgentImportProgress
import app.g7link.core.AgentInfo
import app.g7link.core.AgentItem
import app.g7link.core.AgentItemKind
import app.g7link.core.AgentLeftOut
import app.g7link.core.AgentMark
import app.g7link.core.AgentSession
import app.g7link.core.AgentStreaming
import app.g7link.core.AgentThread
import app.g7link.core.AgentThreadState
import app.g7link.core.AgentTurn
import app.g7link.core.AgentTurnFile
import app.g7link.core.AgentTurnPaths

/**
 * A PC's agent threads as this phone knows them (docs/protocol/agents.md), in
 * memory: the catalog, the threads (every shelf's: [listed] is the main
 * list), the requests waiting for an answer, the one thread whose transcript
 * is open, and the sessions started on the PC outside G7 (§3) with the one
 * being followed. What the core saved on this phone fills it first while the
 * PC is away (contract §U8.3).
 */
@Immutable
data class AgentsState(
    /** What the PC can run; null until it says, and when nothing can run or access is off. */
    val catalog: AgentCatalog? = null,
    /** Requests waiting first, then the most recently changed. */
    val threads: List<AgentThread> = emptyList(),
    /** Requests waiting for an answer, by token. */
    val asks: Map<String, AgentAsk> = emptyMap(),
    /** Tokens this phone sent an answer for and hasn't heard back about. */
    val answering: Set<String> = emptySet(),
    val open: OpenThread? = null,
    /** Sessions started on the PC outside G7, in the PC's order (exact "needs you" first). */
    val sessions: List<AgentSession> = emptyList(),
    /** True: the PC lists them to this phone. False: its switch for this phone is off. Null: not asked yet, or the PC doesn't list them. */
    val sessionsAllowed: Boolean? = null,
    /** The PC said it doesn't list sessions (an older G7 Link): the section isn't shown. */
    val sessionsUnsupported: Boolean = false,
    val openSession: OpenSession? = null,
    /** Questions waiting for an answer, by token (contract §Q4.4); a secret one without its asks. */
    val questions: Map<String, QuestionInfo> = emptyMap(),
    /** Questions this phone answered or dismissed and hasn't heard back about. */
    val replying: Set<String> = emptySet(),
    /** The list came from what this phone saved then, and the PC hasn't answered since; null once it has. */
    val savedMs: Long? = null,
    /** When the PC last gave the main list. */
    val listedMs: Long? = null,
    /** The shelves read from the PC since it connected (Archived, Snoozed). */
    val shelves: Set<Shelf> = emptySet(),
    /** Messages held on this phone until the PC takes them, in the order written. */
    val held: List<AgentHeld> = emptyList(),
    /** How the last import of sessions goes. */
    val importing: AgentImportProgress? = null,
    /** Drafts changed on another device, by key: their rev. */
    val draftChanges: Map<String, ULong> = emptyMap(),
    /** What the PC last said of each thread's folder (`agent.git`) or this phone read, by thread. */
    val gitStrips: Map<String, GitStrip> = emptyMap(),
    /** Commits, pushes, switches and pull requests on the PC, by id, as they run (contract §SC6.1). */
    val gitJobs: Map<String, GitJob> = emptyMap(),
    /** Runs of the folders' scripts this phone heard of, by id, with their last lines (phase 6 §X5.2); never saved. */
    val scriptRuns: Map<String, ScriptRun> = emptyMap(),
) {
    fun thread(id: String): AgentThread? = threads.firstOrNull { it.id == id }

    /** The strip under a thread's status line: what the PC last said of its folder, else what the thread says. */
    fun gitStrip(threadId: String): GitStrip? = gitStrips[threadId] ?: thread(threadId)?.let { AgentGitFfi.stripOf(null, it) }

    /** A thread's runs: its own list with what this phone heard of each, running first. */
    fun runsOf(threadId: String): List<ScriptRun> =
        AgentScripts.runsOf(threadId, thread(threadId)?.let(AgentGitFfi::briefs).orEmpty(), scriptRuns)

    /** The catalog folder a thread is in (by its label), as the Scripts sheet reads it. */
    fun scriptsFolderOf(threadId: String): ScriptsFolder? {
        val label = thread(threadId)?.folder ?: return null
        return AgentScripts.folderOf(catalog?.folders.orEmpty().map(AgentGitFfi::scriptsFolder), label)
    }

    /** The main list: neither archived nor snoozed. */
    val listed: List<AgentThread>
        get() = threads.filter { AgentShelves.shelfOf(it) == Shelf.MAIN }

    fun session(id: String): AgentSession? = sessions.firstOrNull { it.id == id }

    /** A thread's waiting requests, oldest first. */
    fun asksFor(threadId: String): List<AgentAsk> =
        asks.values.filter { it.thread == threadId }.sortedBy { it.expiresMs }

    /**
     * The one request a thread shows and how many wait with it; null when none
     * waits. Oldest first (they all last as long, so the one expiring first was
     * asked first); the first one the typing guard doesn't hold, or the first
     * when it holds them all (contract §P8.1).
     */
    fun askQueue(threadId: String, held: (String) -> Boolean = { false }): AskQueue? {
        val asks = asksFor(threadId)
        if (asks.isEmpty()) return null
        val index = asks.indexOfFirst { !held(it.token) }.coerceAtLeast(0)
        val shown = asks[index]
        return AskQueue(shown = shown, more = asks.size - 1, position = index + 1, total = asks.size, held = held(shown.token))
    }

    /** A thread's waiting questions, oldest first. */
    fun questionsFor(threadId: String): List<QuestionInfo> =
        questions.values.filter { it.threadId == threadId }.sortedWith(compareBy<QuestionInfo> { it.createdMs }.thenBy { it.token })

    /** The question a thread shows and where it is among them, as [askQueue] does for requests; null when none waits. */
    fun questionQueue(threadId: String, held: (String) -> Boolean = { false }): QuestionQueue? {
        val waiting = questionsFor(threadId)
        if (waiting.isEmpty()) return null
        val index = waiting.indexOfFirst { !held(it.token) }.coerceAtLeast(0)
        val shown = waiting[index]
        return QuestionQueue(shown = shown, position = index + 1, total = waiting.size, held = held(shown.token))
    }

    /**
     * What the dock shows: a request or a question, one at a time, the first
     * one the typing guard doesn't hold, then the one asked first (they all
     * last as long, so the one expiring first was asked first).
     */
    fun dockShown(threadId: String, held: (String) -> Boolean = { false }): DockShown? {
        val asks = askQueue(threadId, held)
        val questions = questionQueue(threadId, held)
        return when {
            asks == null -> questions?.let { DockShown.Question(it) }
            questions == null -> DockShown.Approval(asks)
            asks.held != questions.held -> if (asks.held) DockShown.Question(questions) else DockShown.Approval(asks)
            questions.shown.expiresMs < asks.shown.expiresMs -> DockShown.Question(questions)
            else -> DockShown.Approval(asks)
        }
    }

    /** What an agent can do on this PC (models, plan, steering, images), from the catalog. */
    fun abilities(agentId: String): AgentAbilities =
        AgentControlFfi.abilities(catalog?.agents?.firstOrNull { it.id == agentId }, catalog?.canControl == true)

    /** The agents a thread can start with now. */
    val readyAgents: List<AgentInfo>
        get() = catalog?.agents.orEmpty().filter { it.installed && it.signedIn }

    /** The agent's own name ("Claude", "Codex"), from the catalog when it's known. */
    fun agentName(id: String): String =
        catalog?.agents?.firstOrNull { it.id == id }?.name?.takeIf { it.isNotBlank() }
            ?: id.replaceFirstChar { it.uppercaseChar() }
}

/** The thread on screen: its items in `seq` order and assistant text still streaming in. */
@Immutable
data class OpenThread(
    val threadId: String,
    val items: List<AgentItem> = emptyList(),
    /** Assistant text as it streams, by item id, until the finished item replaces it. */
    val streaming: Map<String, StreamingText> = emptyMap(),
    val moreBefore: Boolean = false,
    /** A page has been read since it opened. */
    val loaded: Boolean = false,
    /** Requests answered while it was open: marks under their steps where they say something. */
    val resolved: List<ResolvedAsk> = emptyList(),
    /** Deleted on the PC while open. */
    val removed: Boolean = false,
    /** Questions that ended while it was open: their rows say how (the FFI reads it from their marks). */
    val resolvedQuestions: List<ResolvedQuestion> = emptyList(),
    /** Its turns, in order (contract §U7.1): each turn's Changes and the messages' actions. */
    val turns: List<AgentTurn> = emptyList(),
    /** The first files of the turns whose files were read, by turn. */
    val turnFiles: Map<UInt, List<AgentTurnFile>> = emptyMap(),
    /** The items shown are what this phone saved then; the PC hasn't sent its page since. */
    val savedMs: Long? = null,
    /** Steps left out between the items until they're opened, and the runs of them being read ([Transcript]). */
    val leftOut: List<AgentLeftOut> = emptyList(),
    val reading: Set<ULong> = emptySet(),
) {
    val transcript: Transcript get() = Transcript(items, leftOut, moreBefore, reading)

    fun with(held: Transcript): OpenThread =
        copy(items = held.items, leftOut = held.leftOut, moreBefore = held.moreBefore, reading = held.reading)

    /** The highest `seq` seen, finished or streaming; 0 before any. */
    val lastSeq: ULong
        get() {
            val item = maxOf(items.maxOfOrNull { it.seq } ?: 0uL, leftOut.lastOrNull()?.to ?: 0uL)
            val stream = streaming.values.maxOfOrNull { it.seq } ?: 0uL
            return maxOf(item, stream)
        }
}

/**
 * The followed session on screen: its items in `seq` order. A session's `seq`s
 * grow but aren't consecutive, so nothing here looks for gaps; it's read again
 * on coming back and on reconnecting.
 */
@Immutable
data class OpenSession(
    val sessionId: String,
    val items: List<AgentItem> = emptyList(),
    val moreBefore: Boolean = false,
    /** A page has been read since it opened. */
    val loaded: Boolean = false,
    /** It left the PC's list while open (it became a thread, its file went, or it aged out). */
    val removed: Boolean = false,
    /** As [OpenThread.leftOut] and [OpenThread.reading]. */
    val leftOut: List<AgentLeftOut> = emptyList(),
    val reading: Set<ULong> = emptySet(),
) {
    val transcript: Transcript get() = Transcript(items, leftOut, moreBefore, reading)

    fun with(held: Transcript): OpenSession =
        copy(items = held.items, leftOut = held.leftOut, moreBefore = held.moreBefore, reading = held.reading)
}

/**
 * A thread's requests are answered one at a time: [shown] in full, "[position]
 * of [total]", and [more] others waiting. [held]: it came while you were
 * typing, so its buttons wait until you pause (contract §P8.2). [settling]: it
 * took another's place a moment ago, so Allow waits ([AgentDock.settling]).
 */
@Immutable
data class AskQueue(
    val shown: AgentAsk,
    val more: Int,
    val position: Int = 1,
    val total: Int = more + 1,
    val held: Boolean = false,
    val settling: Boolean = false,
)

/**
 * What a thread's rows are made from ([AgentsModel.timelineInput]): handed to
 * the FFI's `AgentTimeline.rows` off the main thread. [key] names the thread or
 * session the rows are for; a result made for another key is never shown.
 */
@Immutable
data class TimelineInput(
    val key: String,
    val items: List<AgentItem>,
    val streaming: List<AgentStreaming>,
    val state: AgentThreadState,
    val stateSinceMs: Long,
    val marks: List<AgentMark>,
    val open: List<String>,
    /** The questions waiting in it, for how many each asks. */
    val questions: List<QuestionInfo> = emptyList(),
    /** Its turns and the first files of those read, for Changes and the messages' actions. */
    val turns: List<AgentTurn> = emptyList(),
    val turnFiles: List<AgentTurnPaths> = emptyList(),
    /** Bumped when time alone changes the rows (a restore point still pending a second after its turn). */
    val tick: Long = 0L,
    /** The steps left out between the items, and the runs of them being read. */
    val leftOut: List<AgentLeftOut> = emptyList(),
    val reading: Set<ULong> = emptySet(),
) {
    /** Where what the rows are made from starts. */
    val oldest: ULong? get() = Transcript.oldestOf(items, leftOut)
}

/**
 * Home's one Agents line under the row's title (the user's wish: Home stays
 * brief, the rest is a tap away), by priority: what needs you, what's running,
 * the last one that finished, or a nudge to start.
 */
@Immutable
sealed interface HomeLine {
    /** [count] requests wait (threads' and sessions' that wait on the PC); [agent] is the one asking when there's one. */
    data class NeedsYou(val agent: String, val count: Int) : HomeLine

    /** [count] threads (or, with none, sessions) at work; one alone says its agent and since when. */
    data class Working(val agent: String, val sinceMs: Long?, val count: Int, val sessions: Boolean) : HomeLine

    /** The thread that ran last, how it ended and when. */
    data class Finished(val title: String, val status: ThreadStatus, val updatedMs: Long) : HomeLine

    data object Start : HomeLine
}

/**
 * Text still arriving, an answer's or a thought's ([kind]): [bytes] is its
 * UTF-8 length, which delta offsets count in.
 */
@Immutable
data class StreamingText(
    val seq: ULong,
    val text: String,
    val bytes: Int,
    /** A piece went missing: shown as it is until the finished item arrives. */
    val gap: Boolean = false,
    val kind: AgentItemKind = AgentItemKind.ASSISTANT,
)

/** A question that ended while its thread was open. */
@Immutable
data class ResolvedQuestion(
    val token: String,
    /** The `question` item it belongs to. */
    val itemId: String,
    val outcome: QuestionOutcome,
    /** Answered from this phone. */
    val here: Boolean,
    /** The device that answered, when the PC says. */
    val byName: String? = null,
)

@Immutable
data class ResolvedAsk(
    val token: String,
    val title: String,
    val outcome: AgentAskOutcome,
    /** Answered from this phone. */
    val here: Boolean,
    /** Shown after the item with this `seq`. */
    val afterSeq: ULong,
    /** The device that answered, when the PC says ("Allowed on guchu"). */
    val byName: String? = null,
    /** The step it was about; null from an older PC (its mark goes at the end). */
    val itemId: String? = null,
)

/**
 * What the Agents drawer lists of a PC: what needs you, what works, the
 * pinned, the rest; each group holds threads and the sessions started on the
 * PC (when it lists them to this phone) together, the newest first.
 */
@Immutable
data class DrawerGroups(
    val needsYou: List<ProjectItem> = emptyList(),
    val working: List<ProjectItem> = emptyList(),
    val recent: List<ProjectItem> = emptyList(),
    val pinned: List<ProjectItem> = emptyList(),
) {
    val empty: Boolean get() = needsYou.isEmpty() && working.isEmpty() && pinned.isEmpty() && recent.isEmpty()
}

/** How a thread reads at a glance (the reconcile file's state words). */
@Immutable
sealed interface ThreadStatus {
    data object Working : ThreadStatus
    data object NeedsYou : ThreadStatus
    data object Done : ThreadStatus
    data object Stopped : ThreadStatus

    /** A plan-mode turn ended: its plan waits for "Implement" (listed with what finished, green). */
    data object PlanReady : ThreadStatus

    /** Stopped by the agent's usage limit; [resetsMs] when the CLI said when it resets. */
    data class Paused(val resetsMs: Long?) : ThreadStatus

    /** [message] is the CLI's own, shown as it is; [login] when the agent is signed out on the PC. */
    data class Failed(val message: String?, val login: Boolean = false) : ThreadStatus
}

/** A state and, when the transcript may be missing something, the thread to read again. */
data class AgentsUpdate(val state: AgentsState, val reread: String? = null)

/** Why a call to the PC's agents didn't go through. */
enum class AgentFailure {
    /** The PC hasn't allowed this phone yet (it now shows its user a prompt). */
    DENIED,

    /** The PC has no agent host, it can't be reached, or the agent can't run. */
    UNSUPPORTED,

    /** The thread or request is gone, or someone answered first. */
    NOT_FOUND,
    OFFLINE,
    TIMEOUT,
    OTHER,
}

/**
 * How a session started on the PC reads: its mark and word. [LIMITED]: it
 * stopped at its agent's usage limit ("Limit reached · resets 18:00"), with the
 * still mark, never the working ring (owner's report, 2026-11-21).
 */
enum class SessionLook { NEEDS_YOU, MAY_NEED_YOU, WORKING, LIMITED, IDLE, ENDED }

/** A call's result. */
sealed interface AgentCall<out T> {
    data class Ok<T>(val value: T) : AgentCall<T>
    data class Failed(val failure: AgentFailure) : AgentCall<Nothing>
}

/**
 * How a question is answered from its notification (contract §V3.2): its one
 * ask, the options as buttons in order, and whether "Type" answers it in the
 * user's own words. Only the option's index travels in the intent.
 */
@Immutable
data class NoticeAnswers(val askId: String, val options: List<String>, val type: Boolean)
