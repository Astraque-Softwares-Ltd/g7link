// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.notifications

import app.g7link.android.ui.agents.NoticeAnswers
import app.g7link.core.AgentAsk
import app.g7link.core.AgentSessionSource

/** What a thread's (or a followed session's) one notification should become. */
sealed interface AgentNotice {
    /**
     * A turn running in a thread this phone started or opened: a Live Update.
     * [step] is what it does now ("Now: Run command"); [sinceMs] when it began
     * working, from the PC; [planStep] of [planSize] when the agent made a plan.
     */
    data class Working(
        val pcId: String,
        val threadId: String,
        val agent: String,
        val folder: String,
        val title: String,
        val step: String? = null,
        val sinceMs: Long? = null,
        val planStep: Int? = null,
        val planSize: Int? = null,
    ) : AgentNotice

    /** A request waiting for an answer; [allowable] when it can be allowed without opening the app. */
    data class Waiting(
        val pcId: String,
        val threadId: String,
        val ask: AgentAsk,
        val agent: String,
        /** The folder's label, when the thread is known. */
        val folder: String?,
        val allowable: Boolean,
        /** The PC takes a reason with Deny (`agent.say_why`): "Say why" is offered. */
        val sayWhy: Boolean = false,
        /** Every request and question waiting in the thread, by token, this one included ("1 of 3"). */
        val waiting: List<String> = emptyList(),
        /** "Needs-you breaks through Do Not Disturb" is on: it posts on the channel that may (contract §V8.6). */
        val through: Boolean = false,
    ) : AgentNotice

    /**
     * A question waiting for an answer. [answers] when it can be answered from
     * the notification (contract §V3.2), else it's opened in the app. [count]
     * questions wait in the thread; [text] is the agent's words when it asks one
     * thing.
     */
    data class Asking(
        val pcId: String,
        val threadId: String,
        val token: String,
        val agent: String,
        val folder: String?,
        val title: String,
        val count: Int,
        val expiresMs: Long,
        val answers: NoticeAnswers? = null,
        val text: String? = null,
        /** Every request and question waiting in the thread, by token, this one included. */
        val waiting: List<String> = emptyList(),
        /** Posted on the channel that may break through Do Not Disturb (contract §V8.6). */
        val through: Boolean = false,
    ) : AgentNotice

    /** A turn that ended done, failed or paused at a usage limit. */
    data class Finished(
        val pcId: String,
        val threadId: String,
        val agent: String,
        val title: String,
        val kind: FinishKind,
        /** Done: the summary. Failed: the CLI's message. */
        val text: String?,
        val resetsMs: Long? = null,
        /** The folder's label: a plan names where it is ("Claude has a plan in g7linux"). */
        val folder: String? = null,
        /** The PC is in Do Not Disturb: it's posted without a sound (contract §V8.6). */
        val silent: Boolean = false,
    ) : AgentNotice

    data class Cancel(val pcId: String, val threadId: String) : AgentNotice

    /** Everything of a PC's: its session ended or nothing can run there now. */
    data class CancelPc(val pcId: String) : AgentNotice

    /** A session started on the PC that the user keeps in the status bar, working: a Live Update with Stop following. */
    data class SessionWorking(
        val pcId: String,
        val sessionId: String,
        val agent: String,
        val folder: String,
        val title: String,
        val step: String?,
        val sinceMs: Long?,
        val source: AgentSessionSource,
    ) : AgentNotice

    /** That session waits for an answer there, as the agent reported it: it's answered on the PC, so no buttons. */
    data class SessionWaiting(val pcId: String, val sessionId: String, val agent: String, val title: String) : AgentNotice

    data class CancelSession(val pcId: String, val sessionId: String) : AgentNotice

    /**
     * [notice] isn't posted while its thread is on screen on the PC and
     * someone is at it (contract §V4.4): kept in memory, and posted, alerting,
     * once that stops, if it's still true then.
     */
    data class Held(val notice: AgentNotice) : AgentNotice
}

/** How a turn ended; [PLAN]: a plan-mode turn, its plan waiting for Implement (opened in the app only). */
enum class FinishKind { DONE, FAILED, PAUSED, PLAN }

/**
 * A notification's button, and whether Android must have the phone unlocked
 * to send it. [option] is the index of a question's option ([Kind.OPTION]).
 */
data class NoticeAction(val kind: Kind, val authenticationRequired: Boolean, val option: Int? = null) {
    enum class Kind { DENY, DENY_WHY, ALLOW, REVIEW, STOP, REPLY, UNFOLLOW, OPTION, ANSWER, STOP_SPEAKING }
}

/**
 * Do Not Disturb as it bears on a PC's notices (contract §V8.6): the PC said
 * it's in it (and that's still fresh), so a finished turn posts silently; and
 * "Needs-you breaks through Do Not Disturb" is on, so requests and questions
 * post on the channel that may.
 */
data class NoticeDnd(val pcDnd: Boolean = false, val through: Boolean = false)
