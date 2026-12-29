// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.R
import app.g7link.core.AgentPage
import app.g7link.core.AgentThread
import app.g7link.android.notifications.AgentNoticeSettings
import app.g7link.android.notifications.AgentNotifications
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.agents.AgentControlFfi
import app.g7link.android.ui.agents.ConfigureChange
import app.g7link.android.ui.agents.FollowUp
import app.g7link.android.ui.agents.QuestionAnswer
import app.g7link.android.ui.agents.ThreadMode
import app.g7link.android.ui.agents.ThreadSettings
import app.g7link.core.AgentQueueOp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The PC's threads (and the catalog the core last heard, which may predate the screen). */
suspend fun Core.agentThreads(pcId: String): AgentCall<List<AgentThread>> {
    val result = agentCall { current ->
        val catalog = withContext(Dispatchers.IO) { runCatching { current.agentCatalog(pcId) }.getOrNull() }
        if (catalog != null) updateAgents(pcId) { if (it.catalog == catalog) it else it.copy(catalog = catalog) }
        // The main list: neither archived nor snoozed (show, before_ms).
        current.agentThreads(pcId, null, null)
    }
    if (result is AgentCall.Ok) {
        updateAgents(pcId) { AgentsModel.withThreads(it, result.value, System.currentTimeMillis()) }
        _agents.value[pcId]?.let {
            agentArmLimits(pcId, it)
            agentSurface(pcId, it)
        }
    }
    return result
}

/** Starts a thread on the PC in [settings]' mode: any the agent offers (plans/modes-approvals-composer.md §2.1). */
suspend fun Core.agentStart(
    pcId: String,
    agent: String,
    folder: String,
    prompt: String,
    settings: ThreadSettings = ThreadSettings(),
    images: List<String> = emptyList(),
): AgentCall<AgentThread> {
    if (!AgentsModel.fits(prompt)) return AgentCall.Failed(AgentFailure.OTHER)
    val result = agentCall {
        it.agentStart(
            pcId,
            agent,
            folder,
            prompt,
            AgentControlFfi.wire(settings.mode),
            settings.model,
            settings.effort,
            images,
            settings.customModel && settings.model != null,
        )
    }
    if (result is AgentCall.Ok) {
        agentFollowed += "$pcId/${result.value.id}"
        updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    }
    return result
}

/**
 * A message: a turn when it's stopped; while it works, steered in or queued
 * ([followUp]). Images by id (agentImageSend). [hold]: when the PC can't be
 * reached it waits on this phone and goes once, in order, when it's back
 * (contract §U8.3): the answer is then the held message, else null. A
 * message with images never waits.
 */
suspend fun Core.agentSend(
    pcId: String,
    threadId: String,
    text: String,
    followUp: FollowUp? = null,
    images: List<String> = emptyList(),
    hold: Boolean = false,
): AgentCall<app.g7link.core.AgentHeld?> {
    val sendable = AgentsModel.fits(text) || (text.isBlank() && images.isNotEmpty())
    if (!sendable || AgentsModel.tooLong(text)) return AgentCall.Failed(AgentFailure.OTHER)
    val result = agentCall { it.agentSend(pcId, threadId, text, followUp?.let(AgentControlFfi::dispatch), images, hold && images.isEmpty()) }
    if (result is AgentCall.Ok) {
        agentFollowed += "$pcId/$threadId"
        val held = result.value
        if (held != null) updateAgents(pcId) { state -> if (state.held.any { it.key == held.key }) state else AgentsModel.withHeld(state, state.held + held) }
    }
    return result
}

suspend fun Core.agentCancel(pcId: String, threadId: String): AgentCall<Unit> =
    agentCall { it.agentCancel(pcId, threadId) }

/**
 * A thread's newest exchanges, or those before [before], without the steps
 * folded behind their answers; the open transcript takes them.
 */
suspend fun Core.agentRead(pcId: String, threadId: String, before: ULong?): AgentCall<AgentPage> {
    val result = agentCall { it.agentReadWhole(pcId, threadId, before) }
    if (result is AgentCall.Ok) {
        // A long thread's pages take a while to join.
        withContext(Dispatchers.Default) {
            updateAgents(pcId) {
                if (before == null) AgentsModel.withPage(it, result.value) else AgentsModel.withOlder(it, result.value, before)
            }
        }
    }
    return result
}

/** Answers a request; the answer shows as given until the PC says who answered first. */
suspend fun Core.agentAnswer(pcId: String, token: String, allow: Boolean, message: String? = null): AgentCall<Unit> {
    updateAgents(pcId) { AgentsModel.answering(it, token) }
    val result = agentCall { it.agentAnswer(pcId, token, allow, message) }
    if (result is AgentCall.Failed) updateAgents(pcId) { AgentsModel.answerFailed(it, token, result.failure) }
    return result
}

/** Changes a thread's model, effort or mode for its next turn; the thread as the PC has it now. */
suspend fun Core.agentConfigure(pcId: String, threadId: String, change: ConfigureChange): AgentCall<AgentThread> {
    val result = agentCall {
        it.agentConfigure(pcId, threadId, change.model, change.effort, change.mode?.let(AgentControlFfi::wire), change.customModel)
    }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

suspend fun Core.agentQueueSendNow(pcId: String, threadId: String, queued: String): AgentCall<Unit> =
    agentCall { it.agentQueue(pcId, threadId, queued, AgentQueueOp.SEND_NOW, null) }

suspend fun Core.agentQueueEdit(pcId: String, threadId: String, queued: String, text: String): AgentCall<Unit> {
    if (!AgentsModel.fits(text)) return AgentCall.Failed(AgentFailure.OTHER)
    return agentCall { it.agentQueue(pcId, threadId, queued, AgentQueueOp.EDIT, text) }
}

suspend fun Core.agentQueueRemove(pcId: String, threadId: String, queued: String): AgentCall<Unit> =
    agentCall { it.agentQueue(pcId, threadId, queued, AgentQueueOp.REMOVE, null) }

/** Answers a question; it shows as answering until the PC says how it ended. */
suspend fun Core.agentReply(pcId: String, token: String, answers: List<QuestionAnswer>): AgentCall<Unit> {
    updateAgents(pcId) { AgentsModel.replying(it, token) }
    val result = agentCall { it.agentReply(pcId, token, AgentControlFfi.answers(answers)) }
    if (result is AgentCall.Failed) updateAgents(pcId) { AgentsModel.replyFailed(it, token, result.failure) }
    return result
}

/** Dismisses a question: the agent is told the user didn't answer. */
suspend fun Core.agentDismiss(pcId: String, token: String): AgentCall<Unit> {
    updateAgents(pcId) { AgentsModel.replying(it, token) }
    val result = agentCall { it.agentDismiss(pcId, token) }
    if (result is AgentCall.Failed) updateAgents(pcId) { AgentsModel.replyFailed(it, token, result.failure) }
    return result
}

/**
 * Implements the thread's newest proposed plan in [mode]: any the agent offers but Plan (refused here, nothing
 * sent); null: the one the PC remembers for the agent in that folder, else Ask.
 */
suspend fun Core.agentImplement(pcId: String, threadId: String, itemId: String, mode: ThreadMode?): AgentCall<Unit> {
    if (mode == ThreadMode.PLAN) return AgentCall.Failed(AgentFailure.OTHER)
    return agentCall { it.agentImplement(pcId, threadId, itemId, mode?.let(AgentControlFfi::wire)) }
}

/** Sends one picture for a message; its id goes with agentStart or agentSend. */
suspend fun Core.agentImageSend(pcId: String, name: String, bytes: ByteArray): AgentCall<String> =
    agentCall { it.agentImageSend(pcId, name, bytes).id }

/** A JPEG thumbnail of an image the PC holds (at most 150 KiB). */
suspend fun Core.agentImageThumb(pcId: String, imageId: String): AgentCall<ByteArray> =
    agentCall { it.agentImageThumb(pcId, imageId, null) }

/** Asks the PC for the text of the thread this phone wants now ([agentWatchWanted]), in order. */
private suspend fun Core.agentSyncWatch(pcId: String): AgentCall<Unit> = agentWatchLock.withLock {
    val wanted = agentWatchWanted[pcId]
    agentCall { it.agentWatch(pcId, wanted) }
}

/**
 * A thread's screen came into view: its notification goes, the PC sends its
 * text, and its newest page is read.
 */
suspend fun Core.agentShown(pcId: String, threadId: String): AgentCall<AgentPage> {
    agentFollowed += "$pcId/$threadId"
    agentForeground = pcId to threadId
    updateAgents(pcId) { AgentsModel.opened(it, threadId) }
    AgentNotifications.cancel(context, pcId, threadId)
    // Opened here: whatever offered it here goes.
    AgentNotifications.cancelHandoff(context, pcId, threadId)
    // What this phone saved shows while the PC answers (contract §U8.3).
    agentSavedThread(pcId, threadId)
    agentWatchWanted[pcId] = threadId
    val watched = agentSyncWatch(pcId)
    if (watched is AgentCall.Failed) return AgentCall.Failed(watched.failure)
    // Looked at here: the PC marks it read, and holds its own notification while it shows (contract §V4.2).
    agentViewing(pcId, threadId, null, visible = true)
    val read = agentRead(pcId, threadId, null)
    if (read is AgentCall.Ok) agentRereadTurns(pcId, threadId)
    return read
}

/** A thread's screen went out of view: its text stops, and what waits there notifies again. */
fun Core.agentHidden(pcId: String, threadId: String) {
    if (agentForeground == pcId to threadId) {
        agentForeground = null
        agentViewing(pcId, threadId, null, visible = false)
    }
    agentWatchWanted.remove(pcId, threadId)
    scope.launch { agentSyncWatch(pcId) }
    agentRefreshNotice(pcId, threadId)
}

/** Left a thread's screen: its items are dropped, and it shows nothing beside the PC. */
fun Core.agentClosed(pcId: String, threadId: String) {
    agentBesidePanes.remove("$pcId/$threadId")
    updateAgents(pcId) { AgentsModel.closed(it, threadId) }
}

/** Shows what a thread's notification should show now. */
private fun Core.agentRefreshNotice(pcId: String, threadId: String) {
    val state = _agents.value[pcId] ?: return
    val shown = agentForeground?.takeIf { it.first == pcId }?.second
    val presence = agentPresenceOf(pcId)
    val notice = AgentNotifications.threadNotice(pcId, state, threadId, shown) { agentFollows(pcId, it, state) }
        ?.let { AgentNotifications.held(it, presence, AgentNoticeSettings.quietAtPc(context, pcId), System.currentTimeMillis()) }
    if (notice != null) AgentNotifications.apply(context, agentPcName(pcId), listOf(notice), agentDnd(pcId, presence))
}

/** Allow, Deny or Deny with a reason ("Say why") on a request's notification. */
fun Core.agentAnswerFromNotification(pcId: String, threadId: String, token: String, allow: Boolean, message: String? = null) {
    scope.launch {
        when (val result = agentAnswer(pcId, token, allow, message?.takeIf { !allow })) {
            // The PC says who answered (AgentAsked), and the notification follows.
            is AgentCall.Ok -> Unit
            is AgentCall.Failed ->
                if (result.failure == AgentFailure.NOT_FOUND) {
                    agentRefreshNotice(pcId, threadId)
                } else {
                    AgentNotifications.failed(context, pcId, threadId, R.string.agents_notify_answer_failed)
                }
        }
    }
}

/**
 * An option or typed words on a question's notification (contract §V3.2).
 * The label is read from the question as this phone has it now, by its
 * index; a question that's gone or changed sends nothing and says so.
 */
fun Core.agentQuestionFromNotification(pcId: String, threadId: String, token: String, askId: String, option: Int?, typed: String?) {
    val question = _agents.value[pcId]?.questions?.get(token)?.takeIf { it.threadId == threadId }
    val answer = AgentsModel.noticeAnswer(question, askId, option, typed, android.os.Build.VERSION.SDK_INT)
    if (answer == null) {
        AgentNotifications.failed(context, pcId, threadId, R.string.agents_notify_answer_failed)
        return
    }
    scope.launch {
        when (val result = agentReply(pcId, token, listOf(answer))) {
            // The PC says how it ended (AgentQuestioned), and the notification follows.
            is AgentCall.Ok -> Unit
            is AgentCall.Failed ->
                if (result.failure == AgentFailure.NOT_FOUND) {
                    agentRefreshNotice(pcId, threadId)
                } else {
                    AgentNotifications.failed(context, pcId, threadId, R.string.agents_notify_answer_failed)
                }
        }
    }
}

/** Stop on a working thread's notification. */
fun Core.agentStopFromNotification(pcId: String, threadId: String) {
    scope.launch {
        if (agentCancel(pcId, threadId) is AgentCall.Failed) {
            AgentNotifications.failed(context, pcId, threadId, R.string.agents_failed_generic)
        }
    }
}

/** Reply on a finished thread's notification. */
fun Core.agentReplyFromNotification(pcId: String, threadId: String, text: String) {
    scope.launch {
        when (agentSend(pcId, threadId, text.trim())) {
            is AgentCall.Ok -> AgentNotifications.cancel(context, pcId, threadId)
            is AgentCall.Failed -> AgentNotifications.failed(context, pcId, threadId, R.string.agents_notify_reply_failed)
        }
    }
}
