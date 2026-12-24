// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.notifications

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.annotation.StringRes
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.g7link.android.R
import app.g7link.android.ui.MainActivity
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.agents.AgentsState
import app.g7link.android.ui.agents.NoticeAnswers
import app.g7link.android.ui.agents.PcPresence
import app.g7link.android.ui.agents.ThreadStatus
import app.g7link.core.AgentAsk
import app.g7link.core.AgentOutcome
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionState
import app.g7link.core.Event
import java.util.concurrent.ConcurrentHashMap

/**
 * A PC's agent threads on this phone's notifications (docs/protocol/agents.md):
 * one per thread, replaced in place, by tag `agent:<pc>:<thread>`, and one per
 * followed session kept in the status bar, by tag `agent-session:<pc>:<session>`.
 * A request waiting for an answer hides its command on the lock screen; Allow
 * and Reply need the phone unlocked, Deny and Stop don't. A working thread is
 * a Live Update (promoted on Android 16) that never asks: a request replaces it
 * with a separate high-importance notification.
 */
object AgentNotifications {
    internal const val CHANNEL_WORKING = "agents_working"
    internal const val CHANNEL_WAITING = "agents_waiting"
    internal const val CHANNEL_DONE = "agents_done"

    /** Requests and questions while "Needs-you breaks through Do Not Disturb" is on (contract §V8.6). */
    const val CHANNEL_WAITING_THROUGH = "agents_waiting_through"
    private const val CHANNEL_HANDOFF = "agents_handoff"
    private const val CHANNEL_HANDOFF_OFFER = "agents_handoff_offer"
    private const val NOTIFICATION_ID = 0x4147_4E54 // "AGNT"
    private const val TAG_PREFIX = "agent:"
    private const val SESSION_TAG_PREFIX = "agent-session:"
    private const val LIMIT_TAG_PREFIX = "agent-limit:"
    private const val HANDOFF_TAG_PREFIX = "agent-handoff:"
    private const val OFFER_TAG_PREFIX = "agent-handoff-offer:"

    /** The reply typed under a finished thread's notification. */
    const val REPLY_KEY = "agent_reply"

    /** The reason typed under "Say why" on a request's notification. */
    const val DENY_WHY_KEY = "agent_deny_why"

    /** The answer typed under "Type" on a question's notification. */
    const val ANSWER_KEY = "agent_answer"

    /** Android lets an action require an unlocked phone from 12 (S) on; earlier, Allow and Reply aren't offered. */
    private const val AUTH_SDK = AgentsModel.NOTICE_AUTH_SDK

    /** When each thread was first seen working, for its "working for" timer when the PC doesn't say. */
    internal val workingSince = ConcurrentHashMap<String, Long>()

    /** The request each notification last showed, so a repost of the same one doesn't sound again. */
    private val shownAsk = ConcurrentHashMap<String, String>()

    /** Step changes paced and dismissed Live Updates kept away. */
    val gate = LiveUpdateGate()

    /** The newest Live Update waiting for its turn under [gate], by tag. */
    private val pending = ConcurrentHashMap<String, AgentNotice>()
    private val main by lazy { Handler(Looper.getMainLooper()) }

    /** A session's needs-you notice already sounded for this wait. */
    private const val SESSION_WAITING_MARK = "session-waiting"

    /** This phone's Android version; 0 where there's none to read (JVM tests). */
    private val deviceSdk: Int by lazy { runCatching { Build.VERSION.SDK_INT }.getOrDefault(0) }

    /** The tap guard, the quiet replace and the count of requests and questions. */
    val memory = NoticeMemory()

    /** Notices kept back while their thread is on screen on the PC. */
    val held = HeldNotices()

    /** Each thread's last finished-turn notification and its PC's name, so Stop speaking can come and go on it. */
    private val lastFinished = ConcurrentHashMap<String, Pair<String, AgentNotice.Finished>>()

    fun tag(pcId: String, threadId: String): String = "$TAG_PREFIX$pcId:$threadId"

    /** A finished thread's notification says this much: one line. */
    const val FINISHED_LINE_MAX = 120

    /**
     * A finished thread's one line: the first sentence of its answer (or error, or when its limit resets), without
     * Markdown marks, cut at a word; what the thread was about when there's none. Never the prompt and the answer
     * together: the thread holds the rest.
     */
    fun finishedLine(title: String, detail: String?): String {
        val text = detail?.lineSequence()?.map { plainLine(it) }?.firstOrNull { it.isNotEmpty() }
            ?: return cutAtWord(plainLine(title.lineSequence().firstOrNull().orEmpty()), FINISHED_LINE_MAX)
        val end = SENTENCE_END.find(text)?.let { it.range.first + 1 } ?: text.length
        return cutAtWord(text.substring(0, end), FINISHED_LINE_MAX)
    }

    private val SENTENCE_END = Regex("[.!?](?=\\s|$)")
    private val LINE_MARKS = Regex("^\\s*(?:#{1,6}\\s+|[-*+>]\\s+|\\d+[.)]\\s+)")

    private fun plainLine(line: String): String =
        line.replace(LINE_MARKS, "").replace("**", "").replace("__", "").replace("`", "").trim()

    private fun cutAtWord(text: String, max: Int): String {
        if (text.length <= max) return text
        val space = text.lastIndexOf(' ', max - 1).takeIf { it > max / 2 } ?: (max - 1)
        return text.substring(0, space).trimEnd(' ', ',', ';', ':') + "…"
    }

    fun sessionTag(pcId: String, sessionId: String): String = "$SESSION_TAG_PREFIX$pcId:$sessionId"

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_WORKING,
                context.getString(R.string.channel_agents_working),
                // Low, not min: Android promotes Live Updates only from a channel above min.
                NotificationManager.IMPORTANCE_LOW,
            ).apply { setShowBadge(false) },
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_WAITING,
                context.getString(R.string.channel_agents_waiting),
                NotificationManager.IMPORTANCE_HIGH,
            ).apply { lockscreenVisibility = Notification.VISIBILITY_PRIVATE },
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_DONE,
                context.getString(R.string.channel_agents_done),
                NotificationManager.IMPORTANCE_DEFAULT,
            ),
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_HANDOFF,
                context.getString(R.string.channel_agents_handoff),
                NotificationManager.IMPORTANCE_DEFAULT,
            ).apply { lockscreenVisibility = Notification.VISIBILITY_PRIVATE },
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_HANDOFF_OFFER,
                context.getString(R.string.channel_agents_handoff_offer),
                // Low: shown in the shade, no sound, no banner.
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                lockscreenVisibility = Notification.VISIBILITY_PRIVATE
                setShowBadge(false)
            },
        )
    }

    /**
     * The channel for requests and questions that may break through Do Not
     * Disturb, made when it's first needed (contract §V8.6). Android honours
     * `setBypassDnd` only when made while the app has notification-policy
     * access; whether it can is read back. Once made, only the user changes it.
     */
    fun throughChannel(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        if (manager.getNotificationChannel(CHANNEL_WAITING_THROUGH) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_WAITING_THROUGH,
                    context.getString(R.string.channel_agents_waiting_through),
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    lockscreenVisibility = Notification.VISIBILITY_PRIVATE
                    setBypassDnd(true)
                },
            )
        }
        return manager.getNotificationChannel(CHANNEL_WAITING_THROUGH)?.canBypassDnd() == true
    }

    /** The channel a request or a question posts on. */
    fun waitingChannel(through: Boolean): String = if (through) CHANNEL_WAITING_THROUGH else CHANNEL_WAITING

    /**
     * [notice] as Do Not Disturb shapes it (contract §V8.6): a request or a
     * question on the channel that may break through when that's on, and a
     * finished turn without a sound while the PC is in Do Not Disturb (it shows
     * no banner there, so the phone still tells, quietly). Nothing else changes.
     */
    fun dnd(notice: AgentNotice, dnd: NoticeDnd): AgentNotice = when (notice) {
        is AgentNotice.Waiting -> if (notice.through == dnd.through) notice else notice.copy(through = dnd.through)
        is AgentNotice.Asking -> if (notice.through == dnd.through) notice else notice.copy(through = dnd.through)
        is AgentNotice.Finished -> if (notice.silent == dnd.pcDnd) notice else notice.copy(silent = dnd.pcDnd)
        is AgentNotice.Held -> AgentNotice.Held(dnd(notice.notice, dnd))
        else -> notice
    }

    /**
     * What one of a PC's agent events does to the notifications. [state] is the
     * PC's state after the event; [shown] the thread whose screen is in front
     * (nothing posts for it); [shownSession] the followed session on screen;
     * [kept] whether the user keeps a session in the status bar; [followed]
     * whether this phone started or opened a thread (only those show while
     * they work).
     */
    fun plan(
        pcId: String,
        event: Event,
        state: AgentsState,
        shown: String?,
        shownSession: String? = null,
        kept: (String) -> Boolean = { false },
        presence: PcPresence? = null,
        quietAtPc: Boolean = false,
        nowMs: Long = System.currentTimeMillis(),
        sdkInt: Int = deviceSdk,
        followed: (String) -> Boolean,
    ): List<AgentNotice> = planned(pcId, event, state, shown, shownSession, kept, sdkInt, followed).map { held(it, presence, quietAtPc, nowMs) }

    /**
     * [notice] as [AgentNotice.Held] while the PC keeps it back (contract
     * §V4.4): a request, a question or a finished turn, the setting on, and
     * someone at the PC looking at that thread. A Live Update never waits.
     */
    fun held(notice: AgentNotice, presence: PcPresence?, quietAtPc: Boolean, nowMs: Long): AgentNotice {
        if (!quietAtPc || presence == null) return notice
        val threadId = when (notice) {
            is AgentNotice.Waiting -> notice.threadId
            is AgentNotice.Asking -> notice.threadId
            is AgentNotice.Finished -> notice.threadId
            else -> return notice
        }
        return if (presence.quiets(threadId, nowMs)) AgentNotice.Held(notice) else notice
    }

    /**
     * What a notice kept back becomes once it no longer waits: a request or
     * question, whatever the thread shows now (null when nothing waits there);
     * a finished turn, itself while the thread is still unread (one seen
     * finishing on the PC is read already).
     */
    fun released(
        pcId: String,
        notice: AgentNotice,
        state: AgentsState,
        shown: String?,
        sdkInt: Int = deviceSdk,
        followed: (String) -> Boolean,
    ): AgentNotice? = when (notice) {
        is AgentNotice.Waiting -> threadNotice(pcId, state, notice.threadId, shown, sdkInt, followed)?.takeIf { it.waits() }
        is AgentNotice.Asking -> threadNotice(pcId, state, notice.threadId, shown, sdkInt, followed)?.takeIf { it.waits() }
        is AgentNotice.Finished -> notice.takeIf { notice.threadId != shown && state.thread(notice.threadId)?.unread == true }
        else -> null
    }

    private fun AgentNotice.waits(): Boolean = this is AgentNotice.Waiting || this is AgentNotice.Asking

    private fun planned(
        pcId: String,
        event: Event,
        state: AgentsState,
        shown: String?,
        shownSession: String?,
        kept: (String) -> Boolean,
        sdkInt: Int,
        followed: (String) -> Boolean,
    ): List<AgentNotice> = when (event) {
        is Event.AgentCatalog -> if (event.catalog == null) listOf(AgentNotice.CancelPc(pcId)) else emptyList()
        is Event.AgentThreadRemoved -> listOf(AgentNotice.Cancel(pcId, event.thread))
        is Event.AgentAsk -> listOfNotNull(threadNotice(pcId, state, event.ask.thread, shown, sdkInt, followed))
        is Event.AgentAsked -> listOfNotNull(threadNotice(pcId, state, event.thread, shown, sdkInt, followed))
        is Event.AgentQuestion -> listOfNotNull(threadNotice(pcId, state, event.question.thread, shown, sdkInt, followed))
        is Event.AgentQuestioned -> listOfNotNull(threadNotice(pcId, state, event.thread, shown, sdkInt, followed))
        // A turn's end is AgentDone's; a change while it runs can bring the working one back.
        is Event.AgentThreadChanged ->
            if (AgentsModel.running(event.thread)) listOfNotNull(threadNotice(pcId, state, event.thread.id, shown, sdkInt, followed)) else emptyList()
        is Event.AgentDone -> listOf(finished(pcId, state, event, shown))
        is Event.AgentSessionChanged -> listOfNotNull(sessionNotice(pcId, state, event.session, shownSession, kept))
        is Event.AgentSessionRemoved -> listOf(AgentNotice.CancelSession(pcId, event.session))
        else -> emptyList()
    }

    /**
     * What a thread's notification should show now: its oldest waiting request,
     * else that it's working (when followed), else nothing. Null leaves it as it
     * is (a finished turn's notification stays until it's dismissed).
     */
    fun threadNotice(
        pcId: String,
        state: AgentsState,
        threadId: String,
        shown: String?,
        sdkInt: Int = deviceSdk,
        followed: (String) -> Boolean,
    ): AgentNotice? {
        if (threadId == shown) return null
        val thread = state.thread(threadId)
        val asks = state.asksFor(threadId)
        val questions = state.questionsFor(threadId)
        val waiting = asks.map { it.token } + questions.map { it.token }
        val ask = asks.firstOrNull()
        if (ask != null) {
            return AgentNotice.Waiting(
                pcId = pcId,
                threadId = threadId,
                ask = ask,
                agent = state.agentName(thread?.agent ?: ask.agent),
                folder = thread?.folder?.takeIf { it.isNotBlank() },
                allowable = AgentsModel.allowableInNotification(ask),
                sayWhy = state.catalog?.canSayWhy == true,
                waiting = waiting,
            )
        }
        val question = questions.firstOrNull()
        if (question != null) {
            return AgentNotice.Asking(
                pcId = pcId,
                threadId = threadId,
                token = question.token,
                agent = state.agentName(thread?.agent ?: question.agent),
                folder = thread?.folder?.takeIf { it.isNotBlank() },
                title = thread?.title.orEmpty(),
                count = questions.size,
                expiresMs = question.expiresMs,
                answers = AgentsModel.answerableInNotification(question, sdkInt),
                text = question.asks.singleOrNull()?.text?.takeIf { !question.secret && it.isNotBlank() },
                waiting = waiting,
            )
        }
        if (thread == null) return AgentNotice.Cancel(pcId, threadId)
        if (!AgentsModel.running(thread)) return null
        return if (followed(threadId)) {
            val plan = thread.plan
            AgentNotice.Working(
                pcId = pcId,
                threadId = threadId,
                agent = state.agentName(thread.agent),
                folder = thread.folder,
                title = thread.title,
                step = thread.step?.takeIf { it.isNotBlank() },
                sinceMs = thread.sinceMs?.takeIf { it > 0L },
                planStep = AgentsModel.planPosition(plan),
                planSize = plan?.size?.takeIf { it > 0 },
            )
        } else {
            AgentNotice.Cancel(pcId, threadId)
        }
    }

    /**
     * What a session's notification should show now. Only a session the user
     * keeps in the status bar has one: a Live Update while it works (a guessed
     * "may need you" still reads as working), a needs-you notice with nothing to
     * press while it waits as the agent reported, and none while idle or ended.
     */
    fun sessionNotice(
        pcId: String,
        state: AgentsState,
        session: AgentSession,
        shownSession: String?,
        kept: (String) -> Boolean,
    ): AgentNotice? {
        if (!kept(session.id)) return null
        if (session.id == shownSession) return AgentNotice.CancelSession(pcId, session.id)
        val agent = state.agentName(session.agent)
        return when (session.state) {
            AgentSessionState.NEEDS_YOU, AgentSessionState.MAY_NEED_YOU, AgentSessionState.WORKING ->
                if (AgentsModel.needsYouExactly(session)) {
                    AgentNotice.SessionWaiting(pcId, session.id, agent, session.title)
                } else {
                    AgentNotice.SessionWorking(
                        pcId = pcId,
                        sessionId = session.id,
                        agent = agent,
                        folder = session.folder,
                        title = session.title,
                        step = session.step?.takeIf { it.isNotBlank() },
                        sinceMs = session.sinceMs?.takeIf { it > 0L },
                        source = session.source,
                    )
                }
            AgentSessionState.IDLE, AgentSessionState.ENDED -> AgentNotice.CancelSession(pcId, session.id)
        }
    }

    private fun finished(pcId: String, state: AgentsState, event: Event.AgentDone, shown: String?): AgentNotice {
        val thread = event.thread
        if (thread.id == shown) return AgentNotice.Cancel(pcId, thread.id)
        val agent = state.agentName(thread.agent)
        return when (event.outcome) {
            AgentOutcome.INTERRUPTED -> AgentNotice.Cancel(pcId, thread.id)
            AgentOutcome.DONE -> AgentNotice.Finished(
                pcId,
                thread.id,
                agent,
                thread.title,
                if (AgentsModel.status(thread) == ThreadStatus.PlanReady) FinishKind.PLAN else FinishKind.DONE,
                event.summary.ifBlank { thread.summary.orEmpty() }.ifBlank { null },
                folder = thread.folder.ifBlank { null },
            )
            AgentOutcome.FAILED -> when (val status = AgentsModel.failure(thread.error)) {
                is ThreadStatus.Paused -> AgentNotice.Finished(pcId, thread.id, agent, thread.title, FinishKind.PAUSED, null, status.resetsMs)
                else -> AgentNotice.Finished(pcId, thread.id, agent, thread.title, FinishKind.FAILED, AgentsModel.shownError(thread.error))
            }
        }
    }

    /**
     * A waiting request's buttons (contract §V3.1): Deny first, then Say why
     * (a reason typed in place, sent with Deny, while the PC takes one), then
     * Allow or Review. Allow and Say why need the phone unlocked; Deny
     * doesn't, as it can only stop something.
     */
    fun waitingActions(allowable: Boolean, sdkInt: Int, sayWhy: Boolean = false): List<NoticeAction> = listOfNotNull(
        NoticeAction(NoticeAction.Kind.DENY, authenticationRequired = false),
        if (sayWhy && sdkInt >= AUTH_SDK) NoticeAction(NoticeAction.Kind.DENY_WHY, authenticationRequired = true) else null,
        if (allowable && sdkInt >= AUTH_SDK) {
            NoticeAction(NoticeAction.Kind.ALLOW, authenticationRequired = true)
        } else {
            NoticeAction(NoticeAction.Kind.REVIEW, authenticationRequired = false)
        },
    )

    /** On the lock screen: nothing that shows the command, and nothing that needs it unlocked. */
    fun publicWaitingActions(): List<NoticeAction> = listOf(
        NoticeAction(NoticeAction.Kind.DENY, authenticationRequired = false),
        NoticeAction(NoticeAction.Kind.REVIEW, authenticationRequired = false),
    )

    fun workingActions(): List<NoticeAction> = listOf(NoticeAction(NoticeAction.Kind.STOP, authenticationRequired = false))

    /**
     * A question's buttons: its options in order and Type when it fits a
     * notification (contract §V3.2), each needing the phone unlocked; else
     * one button that opens the thread.
     */
    fun askingActions(answers: NoticeAnswers? = null): List<NoticeAction> {
        if (answers == null) return listOf(NoticeAction(NoticeAction.Kind.REVIEW, authenticationRequired = false))
        val options = answers.options.indices.map { NoticeAction(NoticeAction.Kind.OPTION, authenticationRequired = true, option = it) }
        return if (answers.type) options + NoticeAction(NoticeAction.Kind.ANSWER, authenticationRequired = true) else options
    }

    /** A question on the lock screen: who asks and where, opened in the app. */
    fun publicAskingActions(): List<NoticeAction> = emptyList()

    /** The buttons the tap guard covers: those that let something happen. Deny and Stop only ever stop it. */
    fun guards(kind: NoticeAction.Kind): Boolean =
        kind == NoticeAction.Kind.ALLOW || kind == NoticeAction.Kind.OPTION || kind == NoticeAction.Kind.ANSWER

    /** Whether a tap on Allow, an option or Type for [token] is ignored: its notification changed to it under 1.5 s ago. */
    fun guarded(token: String): Boolean = memory.guarded(token, SystemClock.elapsedRealtime())

    /** The user answered from the thread's notification: the next one within 10 s doesn't sound. */
    fun answered(pcId: String, threadId: String) = memory.answered(tag(pcId, threadId), SystemClock.elapsedRealtime())

    /** A followed session can't be stopped from here, only no longer kept in the status bar. */
    fun sessionWorkingActions(): List<NoticeAction> = listOf(NoticeAction(NoticeAction.Kind.UNFOLLOW, authenticationRequired = false))

    /** A session waiting in a terminal is answered there: nothing to press here. */
    fun sessionWaitingActions(): List<NoticeAction> = emptyList()

    /**
     * A finished turn can be replied to from the notification, unlocked; a
     * paused one can't yet, a plan is opened in the app. While its result is
     * being said aloud, Stop speaking comes first (contract §V8.2).
     */
    fun finishedActions(kind: FinishKind, sdkInt: Int, speaking: Boolean = false): List<NoticeAction> = listOfNotNull(
        if (speaking) NoticeAction(NoticeAction.Kind.STOP_SPEAKING, authenticationRequired = false) else null,
        if (kind != FinishKind.PAUSED && kind != FinishKind.PLAN && sdkInt >= AUTH_SDK) {
            NoticeAction(NoticeAction.Kind.REPLY, authenticationRequired = true)
        } else {
            null
        },
    )

    /**
     * The lines a working thread's Live Update shows under its title: the
     * thread's title, what it does now, and where it is in its plan when it made
     * one. [now] and [stepOf] are the app's own strings.
     */
    fun workingLines(notice: AgentNotice.Working, now: (String) -> String, stepOf: (Int, Int) -> String): List<String> =
        listOfNotNull(
            notice.title.ifBlank { null },
            notice.step?.let(now),
            if (notice.planStep != null && notice.planSize != null) stepOf(notice.planStep, notice.planSize) else null,
        )

    /** Posts and cancels what [plan] or [threadNotice] decided, as Do Not Disturb shapes it ([dnd]). */
    fun apply(context: Context, pcName: String, notices: List<AgentNotice>, dnd: NoticeDnd = NoticeDnd()) {
        for (planned in notices) {
            val notice = dnd(planned, dnd)
            // Anything newer for a thread replaces what was kept back for it, and what it last said of an end.
            if (notice !is AgentNotice.Held) tagOf(notice)?.let(held::drop)
            if (notice !is AgentNotice.Finished) tagOf(notice)?.let(lastFinished::remove)
            when (notice) {
                is AgentNotice.Held -> hold(context, notice.notice)
                is AgentNotice.Cancel -> cancel(context, notice.pcId, notice.threadId)
                is AgentNotice.CancelPc -> cancelPc(context, notice.pcId)
                is AgentNotice.Working -> live(context, pcName, tag(notice.pcId, notice.threadId), notice)
                is AgentNotice.Waiting -> {
                    val tag = tag(notice.pcId, notice.threadId)
                    pending.remove(tag)
                    gate.replaced(tag)
                    shownAsk[tag] = notice.ask.token
                    val showing = memory.showing(tag, notice.ask.token, SystemClock.elapsedRealtime())
                    val count = memory.count(tag, notice.waiting)
                    post(context, tag, waiting(context, pcName, notice, quiet = showing.again || showing.quiet, count))
                }
                is AgentNotice.Asking -> {
                    val tag = tag(notice.pcId, notice.threadId)
                    pending.remove(tag)
                    gate.replaced(tag)
                    shownAsk[tag] = notice.token
                    val showing = memory.showing(tag, notice.token, SystemClock.elapsedRealtime())
                    val count = memory.count(tag, notice.waiting)
                    post(context, tag, asking(context, pcName, notice, quiet = showing.again || showing.quiet, count))
                }
                is AgentNotice.Finished -> {
                    val tag = tag(notice.pcId, notice.threadId)
                    pending.remove(tag)
                    gate.ended(tag)
                    workingSince.remove(tag)
                    shownAsk.remove(tag)
                    memory.ended(tag)
                    lastFinished[tag] = pcName to notice
                    post(context, tag, finished(context, pcName, notice, speaking = false, again = false))
                }
                is AgentNotice.SessionWorking -> live(context, pcName, sessionTag(notice.pcId, notice.sessionId), notice)
                is AgentNotice.SessionWaiting -> {
                    val tag = sessionTag(notice.pcId, notice.sessionId)
                    pending.remove(tag)
                    gate.replaced(tag)
                    val again = shownAsk[tag] == SESSION_WAITING_MARK
                    shownAsk[tag] = SESSION_WAITING_MARK
                    post(context, tag, sessionWaiting(context, pcName, notice, again))
                }
                is AgentNotice.CancelSession -> cancelSession(context, notice.pcId, notice.sessionId)
            }
        }
    }

    /** The tag of the notification [notice] is about; null for a whole PC's. */
    private fun tagOf(notice: AgentNotice): String? = when (notice) {
        is AgentNotice.Working -> tag(notice.pcId, notice.threadId)
        is AgentNotice.Waiting -> tag(notice.pcId, notice.threadId)
        is AgentNotice.Asking -> tag(notice.pcId, notice.threadId)
        is AgentNotice.Finished -> tag(notice.pcId, notice.threadId)
        is AgentNotice.Cancel -> tag(notice.pcId, notice.threadId)
        is AgentNotice.Held -> tagOf(notice.notice)
        is AgentNotice.SessionWorking, is AgentNotice.SessionWaiting, is AgentNotice.CancelSession, is AgentNotice.CancelPc -> null
    }

    /**
     * Keeps [notice] back while its thread is on screen on the PC: whatever
     * this thread's notification showed goes, so nothing stale can be
     * answered from it, and it's posted, alerting, once it's let go.
     */
    private fun hold(context: Context, notice: AgentNotice) {
        val tag = tagOf(notice) ?: return
        pending.remove(tag)
        gate.replaced(tag)
        shownAsk.remove(tag)
        memory.ended(tag)
        held.hold(tag, notice)
        runCatching { NotificationManagerCompat.from(context).cancel(tag, NOTIFICATION_ID) }
    }

    /** The notices of [pcId] kept back that no longer wait, taken out ([released] says what each becomes). */
    fun releasable(pcId: String, holds: (AgentNotice) -> Boolean): List<AgentNotice> = held.release("$TAG_PREFIX$pcId:", holds)

    /**
     * Shows again, quietly, what a request's or question's notification
     * showed: a tap that was ignored, or a reason or answer left empty. Typed
     * text Android was sending stops spinning; nothing else changes.
     */
    fun restore(context: Context, pcId: String, threadId: String) {
        val tag = tag(pcId, threadId)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val shown = runCatching { manager.activeNotifications.firstOrNull { it.id == NOTIFICATION_ID && it.tag == tag } }.getOrNull() ?: return
        val again = runCatching {
            Notification.Builder.recoverBuilder(context, shown.notification).setOnlyAlertOnce(true).build()
        }.getOrNull() ?: return
        post(context, tag, again)
    }

    /** A Live Update, through [gate]: paced, and kept away once dismissed this turn. */
    private fun live(context: Context, pcName: String, tag: String, notice: AgentNotice) {
        // Working again after a request: the request's notice is done with.
        if (shownAsk[tag] != null) {
            shownAsk.remove(tag)
            gate.replaced(tag)
        }
        memory.ended(tag)
        when (val admit = gate.admit(tag, SystemClock.elapsedRealtime())) {
            LiveUpdateGate.Admit.Now -> {
                pending.remove(tag)
                postLive(context, pcName, tag, notice)
            }
            LiveUpdateGate.Admit.Drop -> {
                pending.remove(tag)
                runCatching { NotificationManagerCompat.from(context).cancel(tag, NOTIFICATION_ID) }
            }
            is LiveUpdateGate.Admit.Later -> {
                val first = pending.put(tag, notice) == null
                if (first) {
                    val app = context.applicationContext
                    main.postDelayed({
                        val latest = pending.remove(tag) ?: return@postDelayed
                        live(app, pcName, tag, latest)
                    }, admit.delayMs)
                }
            }
        }
    }

    private fun postLive(context: Context, pcName: String, tag: String, notice: AgentNotice) {
        when (notice) {
            is AgentNotice.Working -> post(context, tag, working(context, pcName, tag, notice))
            is AgentNotice.SessionWorking -> post(context, tag, sessionWorking(context, pcName, tag, notice))
            else -> Unit
        }
    }

    /** The user swiped a Live Update away (its delete intent): not again this turn. */
    fun dismissed(tag: String) {
        pending.remove(tag)
        gate.dismissed(tag)
    }

    fun cancel(context: Context, pcId: String, threadId: String) {
        val tag = tag(pcId, threadId)
        pending.remove(tag)
        gate.ended(tag)
        workingSince.remove(tag)
        shownAsk.remove(tag)
        memory.ended(tag)
        held.drop(tag)
        lastFinished.remove(tag)
        runCatching { NotificationManagerCompat.from(context).cancel(tag, NOTIFICATION_ID) }
    }

    fun cancelSession(context: Context, pcId: String, sessionId: String) {
        val tag = sessionTag(pcId, sessionId)
        pending.remove(tag)
        gate.ended(tag)
        workingSince.remove(tag)
        shownAsk.remove(tag)
        runCatching { NotificationManagerCompat.from(context).cancel(tag, NOTIFICATION_ID) }
    }

    fun cancelPc(context: Context, pcId: String) {
        val prefixes = listOf("$TAG_PREFIX$pcId:", "$SESSION_TAG_PREFIX$pcId:")
        for (prefix in prefixes) {
            workingSince.keys.removeAll { it.startsWith(prefix) }
            shownAsk.keys.removeAll { it.startsWith(prefix) }
            pending.keys.removeAll { it.startsWith(prefix) }
            gate.endedAll(prefix)
            memory.endedAll(prefix)
            held.dropAll(prefix)
            lastFinished.keys.removeAll { it.startsWith(prefix) }
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching {
            manager.activeNotifications
                .filter { notification -> notification.id == NOTIFICATION_ID && prefixes.any { notification.tag?.startsWith(it) == true } }
                .forEach { manager.cancel(it.tag, NOTIFICATION_ID) }
        }
    }

    /**
     * "Claude's limit has reset" (contract §V5), by tag `agent-limit:<pc>:<agent>`.
     * Open goes to the newest thread the limit paused with the reply box
     * focused and nothing typed, or to the list; nothing here sends.
     */
    fun limitReset(context: Context, alarm: LimitAlarm) {
        val tag = "$LIMIT_TAG_PREFIX${alarm.pcId}:${alarm.agent}"
        val title = context.getString(R.string.agents_limit_reset_title, alarm.agentName)
        val text = alarm.threadTitle?.let { context.getString(R.string.agents_limit_reset_text, it) }
        val intent = Intent(context, MainActivity::class.java)
            .setData(Uri.Builder().scheme("g7link-agent-limit").authority(alarm.pcId).appendPath(alarm.agent).build())
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_PC, alarm.pcId)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (alarm.threadId != null) {
            intent.putExtra(MainActivity.EXTRA_OPEN_AGENT_THREAD, alarm.threadId)
            intent.putExtra(MainActivity.EXTRA_FOCUS_AGENT_REPLY, true)
        }
        val open = PendingIntent.getActivity(context, tag.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        // On the lock screen: whose limit, never the thread.
        val public = Notification.Builder(context, CHANNEL_DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentIntent(open)
        val builder = Notification.Builder(context, CHANNEL_DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentIntent(open)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(public.build())
            .setAutoCancel(true)
            .setShowWhen(true)
            .setWhen(System.currentTimeMillis())
            .setCategory(Notification.CATEGORY_REMINDER)
        if (alarm.pcName.isNotBlank()) builder.setSubText(alarm.pcName)
        if (text != null) builder.setContentText(text)
        val icon = Icon.createWithResource(context, R.drawable.ic_notification)
        builder.addAction(Notification.Action.Builder(icon, context.getString(R.string.agents_link_open), open).build())
        post(context, tag, builder.build())
    }

    /** The PC was unpaired, or its limit alarm turned off: what its alarms posted goes. */
    fun cancelLimitResets(context: Context, pcId: String) {
        val prefix = "$LIMIT_TAG_PREFIX$pcId:"
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching {
            manager.activeNotifications
                .filter { it.id == NOTIFICATION_ID && it.tag?.startsWith(prefix) == true }
                .forEach { manager.cancel(it.tag, NOTIFICATION_ID) }
        }
    }

    /** An answer, Stop or reply from a notification didn't go through: say so in its place. */
    fun failed(context: Context, pcId: String, threadId: String, @StringRes message: Int) {
        val tag = tag(pcId, threadId)
        pending.remove(tag)
        workingSince.remove(tag)
        shownAsk.remove(tag)
        memory.ended(tag)
        held.drop(tag)
        val notification = Notification.Builder(context, CHANNEL_DONE)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(context.getString(message))
            .setContentIntent(openIntent(context, pcId, threadId))
            .setAutoCancel(true)
            .setShowWhen(true)
            .setWhen(System.currentTimeMillis())
            .setCategory(Notification.CATEGORY_ERROR)
            .build()
        post(context, tag, notification)
    }

    /**
     * Stop speaking comes onto a finished thread's notification while its
     * result is said aloud, and goes when it ends (contract §V8.2); quietly,
     * and only while the notification is still there.
     */
    fun speaking(context: Context, pcId: String, threadId: String, on: Boolean) {
        val tag = tag(pcId, threadId)
        val (pcName, notice) = lastFinished[tag] ?: return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val showing = runCatching { manager.activeNotifications.any { it.id == NOTIFICATION_ID && it.tag == tag } }.getOrDefault(false)
        if (!showing) {
            lastFinished.remove(tag)
            return
        }
        post(context, tag, finished(context, pcName, notice, speaking = on, again = true))
    }

    // ---- Handing a thread over (contract §V8.5) ----

    private fun handoffTag(pcId: String, threadId: String, offer: Boolean): String =
        "${if (offer) OFFER_TAG_PREFIX else HANDOFF_TAG_PREFIX}$pcId:$threadId"

    /**
     * "Continue on this phone": a thread handed over from the PC, or offered
     * when it locked (on the quiet channel). Tapping it, or Open, opens the
     * thread where the PC showed it with the draft from there; nothing else.
     * It goes when it lapses (at most 10 minutes).
     */
    fun handoff(
        context: Context,
        pcName: String,
        pcId: String,
        threadId: String,
        title: String?,
        folder: String?,
        seq: ULong?,
        offer: Boolean,
        lastsMs: Long,
    ) {
        if (lastsMs <= 0L) return
        val tag = handoffTag(pcId, threadId, offer)
        val channel = if (offer) CHANNEL_HANDOFF_OFFER else CHANNEL_HANDOFF
        val heading = context.getString(R.string.agents_handoff_here)
        val intent = Intent(context, MainActivity::class.java)
            .setData(Uri.Builder().scheme("g7link-agent-handoff").authority(pcId).appendPath(threadId).appendPath(if (offer) "offer" else "sent").build())
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_PC, pcId)
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_THREAD, threadId)
            .putExtra(MainActivity.EXTRA_AGENT_HANDOFF, true)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (seq != null && seq > 0uL) intent.putExtra(MainActivity.EXTRA_AGENT_HANDOFF_SEQ, seq.toLong())
        val open = PendingIntent.getActivity(context, tag.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        // On the lock screen: that a thread can continue here, never which.
        val public = Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(heading)
            .setContentIntent(open)
        val text = listOfNotNull(title?.trim()?.ifEmpty { null }, folder?.trim()?.ifEmpty { null }).joinToString(" · ")
        val builder = Notification.Builder(context, channel)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(heading)
            .setSubText(pcName)
            .setContentIntent(open)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(public.build())
            .setAutoCancel(true)
            .setShowWhen(true)
            .setWhen(System.currentTimeMillis())
            .setTimeoutAfter(lastsMs)
            .setCategory(Notification.CATEGORY_RECOMMENDATION)
        if (text.isNotEmpty()) builder.setContentText(text)
        val icon = Icon.createWithResource(context, R.drawable.ic_notification)
        builder.addAction(Notification.Action.Builder(icon, context.getString(R.string.agents_link_open), open).build())
        post(context, tag, builder.build())
    }

    /** The thread opened on this phone: whatever offered it here goes. */
    fun cancelHandoff(context: Context, pcId: String, threadId: String) {
        val manager = NotificationManagerCompat.from(context)
        runCatching {
            manager.cancel(handoffTag(pcId, threadId, offer = false), NOTIFICATION_ID)
            manager.cancel(handoffTag(pcId, threadId, offer = true), NOTIFICATION_ID)
        }
    }

    /** Someone is at [pcId] again: its walk-away offers go. [all] also takes the hand-offs (the PC was unpaired). */
    fun cancelHandoffs(context: Context, pcId: String, all: Boolean = false) {
        val prefixes = listOfNotNull("$OFFER_TAG_PREFIX$pcId:", if (all) "$HANDOFF_TAG_PREFIX$pcId:" else null)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching {
            manager.activeNotifications
                .filter { shown -> shown.id == NOTIFICATION_ID && prefixes.any { shown.tag?.startsWith(it) == true } }
                .forEach { manager.cancel(it.tag, NOTIFICATION_ID) }
        }
    }

    private fun post(context: Context, tag: String, notification: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        createChannels(context)
        if (notification.channelId == CHANNEL_WAITING_THROUGH) throughChannel(context)
        runCatching { NotificationManagerCompat.from(context).notify(tag, NOTIFICATION_ID, notification) }
    }
}
