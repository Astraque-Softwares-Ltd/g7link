// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.android.R
import app.g7link.core.AgentSessionState
import app.g7link.core.Event
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.android.notifications.AgentNoticeSettings
import app.g7link.android.notifications.AgentNotifications
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.android.ui.agents.AgentsState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** A thread or session on screen is said to its PC this often (contract §V4.3). */
private const val AGENT_VIEWING_BEAT_MS = 30_000L
/** Past a presence's end before what it held is looked at again. */
private const val PRESENCE_LAPSE_SLACK_MS = 250L

internal fun Core.onAgentEvent(pcId: String, event: Event) {
    var before = AgentsState()
    var after = AgentsState()
    var reread: String? = null
    _agents.update { all ->
        val current = all[pcId] ?: AgentsState()
        val result = AgentsModel.reduce(current, event)
        before = current
        after = result.state
        reread = result.reread
        if (result.state === current) all else all + (pcId to result.state)
    }
    reread?.let { agentReread(pcId, it) }
    when (event) {
        // Home shows what runs and waits without the Agents screen open: read it all once the PC says what it offers.
        is Event.AgentCatalog -> if (event.catalog != null) agentRefresh(pcId)
        // Allowed on the PC (it sends these only then): the whole list, not just this one.
        is Event.AgentSessionChanged -> if (before.sessionsAllowed != true) agentRefreshSessions(pcId)
        // A turn's restore point settled: its Changes row names its first files.
        is Event.AgentTurn -> if (after.open?.threadId == event.thread) agentReadTurnFiles(pcId, event.thread)
        // A rewind or its undo: the open thread's turns as they are now.
        is Event.AgentCut -> if (after.open?.threadId == event.thread) agentRereadTurns(pcId, event.thread)
        is Event.AgentPresence -> agentPresenceChanged(pcId, app.g7link.android.ui.agents.AgentPresenceFfi.of(event.presence))
        // A thread handed over from the PC, or offered as it locked (contract §V8.5): it only ever opens a view.
        is Event.AgentHandoff -> agentHandoffArrived(pcId, event)
        // The PC switched what this phone shows beside it (contract §V9.1): only a view changes.
        is Event.AgentBeside -> if (AgentsModel.isId(event.thread)) {
            _agentBesideAsks.tryEmit(app.g7link.android.ui.agents.BesideAsk(pcId, event.thread, event.pane))
        }
        // Lines went missing between a job's updates: read it whole.
        is Event.AgentGitJob -> {
            val job = app.g7link.android.ui.agents.AgentGitFfi.job(event.job)
            if (app.g7link.android.ui.agents.AgentJobs.needsRead(before.gitJobs[job.id], job)) agentGitJobRead(pcId, job.id)
        }
        else -> Unit
    }
    when (event) {
        // Agents on or off for this phone: the share target follows (contract §V6).
        is Event.AgentCatalog -> app.g7link.android.ui.agents.AgentShareTargets.offer(context, pcId, event.catalog != null)
        else -> Unit
    }
    // A limit reached or cleared, or a thread paused by one: the limit alarm follows (contract §V5).
    val limitsMayChange = when (event) {
        is Event.AgentCatalog, is Event.AgentDone, is Event.AgentThreadRemoved -> true
        // Paused by a limit, or no longer: not every step of a working thread.
        is Event.AgentThreadChanged -> {
            val was = before.thread(event.thread.id)?.let(AgentsModel::status) as? app.g7link.android.ui.agents.ThreadStatus.Paused
            was != AgentsModel.status(event.thread) as? app.g7link.android.ui.agents.ThreadStatus.Paused
        }
        else -> false
    }
    if (limitsMayChange) agentArmLimits(pcId, after)
    // The Agents tile and widget follow the threads, not the text as it streams (contract §V8.3).
    if (after.threads !== before.threads || after.asks !== before.asks || after.questions !== before.questions || after.catalog !== before.catalog) {
        agentSurface(pcId, after)
    }
    val shown = agentForeground?.takeIf { it.first == pcId }?.second
    val shownSession = agentSessionForeground?.takeIf { it.first == pcId }?.second
    val state = after
    val presence = if (agentMayHold(event)) agentPresenceOf(pcId) else null
    val notices = AgentNotifications.plan(
        pcId,
        event,
        state,
        shown,
        shownSession,
        kept = { session -> agentKeeps(pcId, session) },
        presence = presence,
        quietAtPc = AgentNoticeSettings.quietAtPc(context, pcId),
    ) { thread -> agentFollows(pcId, thread, state) }
    if (notices.isNotEmpty()) {
        val dnd = agentDnd(pcId, presence)
        AgentNotifications.apply(context, agentPcName(pcId), notices, dnd)
        // Read it to me (contract §V8.2): a turn's end that was posted, not held while open on the PC.
        if (event is Event.AgentDone) {
            notices.filterIsInstance<app.g7link.android.notifications.AgentNotice.Finished>()
                .forEach { app.g7link.android.ui.agents.voice.AgentSpeaker.finished(context, it, dnd.pcDnd) }
        }
    }
    // A session that ended or left the list isn't kept in the status bar any more (its notice went above).
    when (event) {
        is Event.AgentSessionChanged -> if (event.session.state == AgentSessionState.ENDED) agentForgetKept(pcId, event.session.id)
        is Event.AgentSessionRemoved -> agentForgetKept(pcId, event.session)
        else -> Unit
    }
}

internal fun Core.agentFollows(pcId: String, threadId: String, state: AgentsState): Boolean =
    state.thread(threadId)?.fromPhone == true || "$pcId/$threadId" in agentFollowed

internal fun Core.agentKeeps(pcId: String, sessionId: String): Boolean = "$pcId/$sessionId" in _agentKeptSessions.value

/** Events whose notice may be held for presence: a request, a question, a turn's end. */
private fun Core.agentMayHold(event: Event): Boolean = when (event) {
    is Event.AgentAsk, is Event.AgentAsked, is Event.AgentQuestion, is Event.AgentQuestioned,
    is Event.AgentThreadChanged, is Event.AgentDone,
    -> true
    else -> false
}

/** What [pcId] says of itself now; null when stale, offline or never said (notify then). */
internal fun Core.agentPresenceOf(pcId: String): app.g7link.android.ui.agents.PcPresence? =
    runCatching { node?.agentPresence(pcId) }.getOrNull()?.let(app.g7link.android.ui.agents.AgentPresenceFfi::of)

/**
 * Do Not Disturb as it bears on [pcId]'s notices (contract §V8.6): the PC
 * in it (fresh), and "Needs-you breaks through Do Not Disturb".
 */
internal fun Core.agentDnd(pcId: String, presence: app.g7link.android.ui.agents.PcPresence?): app.g7link.android.notifications.NoticeDnd =
    app.g7link.android.notifications.NoticeDnd(
        pcDnd = presence?.let { it.fresh(System.currentTimeMillis()) && it.dnd } == true,
        through = AgentNoticeSettings.breakDnd(context, pcId),
    )

/** This phone is in Do Not Disturb (any filter but "all"). */
private fun Core.agentPhoneDnd(): Boolean {
    val filter = context.getSystemService(android.app.NotificationManager::class.java)?.currentInterruptionFilter ?: return false
    return filter != android.app.NotificationManager.INTERRUPTION_FILTER_ALL &&
        filter != android.app.NotificationManager.INTERRUPTION_FILTER_UNKNOWN
}

/** The Agents tile and widget (contract §V8.3): what [pcId]'s threads are now, written at most every 5 s. */
internal fun Core.agentSurface(pcId: String, state: AgentsState) {
    val online = _state.value.device(pcId)?.online == true
    app.g7link.android.agents.AgentsSurfaceStore.changed(context, pcId, agentPcName(pcId), state, online)
}

/**
 * A thread [pcId] handed to this phone, or offered as it locked (contract
 * §V8.5): opened at once while G7 Link is in front, else "Continue on this
 * phone"; an offer on the quiet channel, unless it's turned off or someone
 * is in Do Not Disturb. Opening shows the thread and its draft; nothing is
 * sent, typed or answered.
 */
private fun Core.agentHandoffArrived(pcId: String, event: Event.AgentHandoff) {
    val threadId = event.thread.takeIf { AgentsModel.isId(it) } ?: return
    val now = System.currentTimeMillis()
    val presence = agentPresenceOf(pcId)
    val incoming = app.g7link.android.ui.agents.AgentHandoffs.Incoming(
        offer = event.offer,
        expiresMs = event.expiresMs,
        inFront = interactive,
        showing = interactive && agentForeground == (pcId to threadId),
        offerSetting = AgentNoticeSettings.handoffOffer(context, pcId),
        phoneDnd = agentPhoneDnd(),
        pcDnd = presence?.let { it.fresh(now) && it.dnd } == true,
    )
    when (app.g7link.android.ui.agents.AgentHandoffs.arrival(incoming, now)) {
        app.g7link.android.ui.agents.AgentHandoffs.Arrival.OPEN -> {
            app.g7link.android.ui.agents.AgentHandoffs.request(pcId, threadId, event.seq)
            val intent = android.content.Intent(context, app.g7link.android.ui.MainActivity::class.java)
                .putExtra(app.g7link.android.ui.MainActivity.EXTRA_OPEN_AGENT_PC, pcId)
                .putExtra(app.g7link.android.ui.MainActivity.EXTRA_OPEN_AGENT_THREAD, threadId)
                .putExtra(app.g7link.android.ui.MainActivity.EXTRA_AGENT_HANDOFF, true)
                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_SINGLE_TOP)
            event.seq?.let { intent.putExtra(app.g7link.android.ui.MainActivity.EXTRA_AGENT_HANDOFF_SEQ, it.toLong()) }
            runCatching { context.startActivity(intent) }
        }
        app.g7link.android.ui.agents.AgentHandoffs.Arrival.NOTIFY, app.g7link.android.ui.agents.AgentHandoffs.Arrival.OFFER -> {
            val thread = _agents.value[pcId]?.thread(threadId)
            AgentNotifications.handoff(
                context,
                agentPcName(pcId),
                pcId,
                threadId,
                title = thread?.title,
                folder = thread?.folder,
                seq = event.seq,
                offer = event.offer,
                lastsMs = app.g7link.android.ui.agents.AgentHandoffs.lastsMs(event.expiresMs, now),
            )
        }
        app.g7link.android.ui.agents.AgentHandoffs.Arrival.DROP -> Unit
    }
}

/**
 * "Continue on <PC>" (contract §V8.5): asks [pcId] to open [threadId] at
 * [seq] on its screen. It never unlocks, types or sends there; a locked PC
 * opens it when it's unlocked. Save the draft first.
 */
suspend fun Core.agentHandoffTo(pcId: String, threadId: String, seq: ULong?): AgentCall<app.g7link.android.ui.agents.AgentHandoffs.Sent> =
    when (val result = agentCall { it.agentHandoff(pcId, threadId, seq) }) {
        is AgentCall.Ok -> AgentCall.Ok(
            when (result.value) {
                app.g7link.core.AgentHandoffResult.OPENED -> app.g7link.android.ui.agents.AgentHandoffs.Sent.OPENED
                app.g7link.core.AgentHandoffResult.LOCKED -> app.g7link.android.ui.agents.AgentHandoffs.Sent.LOCKED
                app.g7link.core.AgentHandoffResult.AWAY -> app.g7link.android.ui.agents.AgentHandoffs.Sent.AWAY
            },
        )
        is AgentCall.Failed -> AgentCall.Failed(result.failure)
    }

/** A PC said what it shows: what it held may go now, and goes when this lapses unrefreshed. */
private fun Core.agentPresenceChanged(pcId: String, presence: app.g7link.android.ui.agents.PcPresence) {
    _agentPresence.update { it + (pcId to presence) }
    agentReleaseHeld(pcId)
    // Back at the PC: the walk-away offers go (contract §V8.5).
    if (app.g7link.android.ui.agents.AgentHandoffs.offerWithdrawn(presence, System.currentTimeMillis())) {
        AgentNotifications.cancelHandoffs(context, pcId)
    }
    agentPresenceLapses.remove(pcId)?.cancel()
    val wait = presence.untilMs - System.currentTimeMillis()
    if (wait > 0L) {
        agentPresenceLapses[pcId] = scope.launch {
            delay(wait + PRESENCE_LAPSE_SLACK_MS)
            _agentPresence.update { all -> if (all[pcId]?.untilMs == presence.untilMs) all - pcId else all }
            agentReleaseHeld(pcId)
        }
    }
}

/** Posts what was held for [pcId] and no longer is, if it's still true; the rest stays held. */
private fun Core.agentReleaseHeld(pcId: String) {
    val presence = agentPresenceOf(pcId)
    val quiet = AgentNoticeSettings.quietAtPc(context, pcId)
    val now = System.currentTimeMillis()
    val out = AgentNotifications.releasable(pcId) { AgentNotifications.held(it, presence, quiet, now) is app.g7link.android.notifications.AgentNotice.Held }
    if (out.isEmpty()) return
    val state = _agents.value[pcId] ?: return
    val shown = agentForeground?.takeIf { it.first == pcId }?.second
    val notices = out.mapNotNull { held -> AgentNotifications.released(pcId, held, state, shown) { agentFollows(pcId, it, state) } }
    if (notices.isNotEmpty()) AgentNotifications.apply(context, agentPcName(pcId), notices, agentDnd(pcId, presence))
}

/** A PC's limit alarms after its agents changed. */
internal fun Core.agentArmLimits(pcId: String, state: AgentsState) {
    val name = agentPcName(pcId)
    scope.launch(Dispatchers.IO) { runCatching { app.g7link.android.notifications.AgentLimitAlarm.update(context, pcId, name, state) } }
}

/** A PC's notification settings changed (contract §V4.4, §V5): what's held may go, and its alarms follow. */
fun Core.agentNoticeSettingsChanged(pcId: String) {
    agentReleaseHeld(pcId)
    if (AgentNoticeSettings.limitAlarm(context, pcId)) {
        _agents.value[pcId]?.let { agentArmLimits(pcId, it) }
    } else {
        scope.launch(Dispatchers.IO) { runCatching { app.g7link.android.notifications.AgentLimitAlarm.forgetPc(context, pcId) } }
    }
}

/**
 * Tells the PC which of its threads or sessions this phone shows (contract
 * §V4.3), and again every 30 s while it does. Leaving one stops only its
 * own repeats: another screen may already have taken its place.
 */
internal fun Core.agentViewing(pcId: String, thread: String?, session: String?, visible: Boolean) = synchronized(agentViewingLock) {
    val view = Triple(pcId, thread, session)
    runCatching { node?.agentViewing(pcId, thread, session, agentPaneOf(pcId, thread), visible) }
    if (!visible) {
        if (agentViewingNow == view) agentViewingStop()
        return@synchronized
    }
    agentViewingBeat?.cancel()
    agentViewingNow = view
    agentViewingBeat = scope.launch {
        while (true) {
            delay(AGENT_VIEWING_BEAT_MS)
            // The pane as it is then: the beside view may have switched it since.
            runCatching { node?.agentViewing(pcId, thread, session, agentPaneOf(pcId, thread), true) }
        }
    }
}

/** The pane said with a view: a thread's beside pane, else the thread; none for a session. */
private fun Core.agentPaneOf(pcId: String, thread: String?): app.g7link.core.AgentPane? =
    thread?.let { agentBesidePanes["$pcId/$it"] ?: app.g7link.core.AgentPane.THREAD }

/**
 * The thread screen for [threadId] shows [pane] beside its PC (contract
 * §V9.1), or the thread again (null). Said to the PC at once while that
 * screen is in front (the core keeps its 2 s spacing; the newest wins), and
 * with every view after.
 */
fun Core.agentBeside(pcId: String, threadId: String, pane: app.g7link.core.AgentPane?) {
    val key = "$pcId/$threadId"
    val before = agentBesidePanes[key]
    if (pane == null || pane == app.g7link.core.AgentPane.THREAD) agentBesidePanes.remove(key) else agentBesidePanes[key] = pane
    if (agentBesidePanes[key] == before) return
    val shown = synchronized(agentViewingLock) { agentViewingNow == Triple(pcId, threadId, null) }
    if (shown) agentViewing(pcId, threadId, null, visible = true)
}

/**
 * Where a dev server of [pcId]'s answers from this phone (contract §V9.2):
 * `http://<the PC on this link>:<port>/`, only while the link is on the
 * network (not the relay, not USB); null otherwise.
 */
suspend fun Core.agentPortUrl(pcId: String, port: UShort): String? = runCatching { node?.agentPortUrl(pcId, port) }.getOrNull()

internal fun Core.agentViewingStop() = synchronized(agentViewingLock) {
    agentViewingBeat?.cancel()
    agentViewingBeat = null
    agentViewingNow = null
}

private fun Core.agentForgetKept(pcId: String, sessionId: String) {
    _agentKeptSessions.update { it - "$pcId/$sessionId" }
}

internal fun Core.agentPcName(pcId: String): String =
    _state.value.nameOf(pcId)?.ifBlank { null } ?: context.getString(R.string.your_pc)

/** The PC went away or was unpaired: what this phone knew of its threads and sessions goes with it. */
internal fun Core.agentsGone(pcId: String) {
    _agents.update { it - pcId }
    agentWatchWanted.remove(pcId)
    agentSessionWatchWanted.remove(pcId)
    // What it shows is said again when the screen is back with the PC.
    if (agentViewingNow?.first == pcId) agentViewingStop()
    if (agentForeground?.first == pcId) agentForeground = null
    if (agentSessionForeground?.first == pcId) agentSessionForeground = null
    _agentKeptSessions.update { kept -> kept.filterNot { it.startsWith("$pcId/") }.toSet() }
    agentRefreshes.remove(pcId)?.cancel()
    agentSessionRefreshes.remove(pcId)?.cancel()
    agentTurnReads.keys.filter { it.startsWith("$pcId/") }.forEach { agentTurnReads.remove(it)?.cancel() }
    _agentPresence.update { it - pcId }
    agentPresenceLapses.remove(pcId)?.cancel()
    AgentNotifications.cancelPc(context, pcId)
    // The tile and widget keep its last rows, dimmed: "<PC> isn't reachable." (contract §V8.3).
    app.g7link.android.agents.AgentsSurfaceStore.offline(context, pcId)
}

/** A PC was unpaired: its notification settings, limit alarms and share target go (contract §V5, §V6). */
internal fun Core.agentsUnpaired(pcId: String) {
    AgentNoticeSettings.forgetPc(context, pcId)
    app.g7link.android.ui.agents.voice.AgentVoiceSettings.forgetPc(context, pcId)
    AgentNotifications.cancelHandoffs(context, pcId, all = true)
    app.g7link.android.agents.AgentsSurfaceStore.forget(context, pcId)
    app.g7link.android.ui.agents.AgentShareTargets.offer(context, pcId, false)
    scope.launch(Dispatchers.IO) { runCatching { app.g7link.android.notifications.AgentLimitAlarm.forgetPc(context, pcId) } }
}

internal fun Core.updateAgents(pcId: String, change: (AgentsState) -> AgentsState) {
    _agents.update { all ->
        val current = all[pcId] ?: AgentsState()
        val next = change(current)
        if (next === current) all else all + (pcId to next)
    }
}

/** Something may be missing from the open transcript: read its newest page again, once at a time. */
private fun Core.agentReread(pcId: String, threadId: String) {
    val key = "$pcId/$threadId"
    if (agentRereads[key]?.isActive == true) return
    agentRereads[key] = scope.launch { agentRead(pcId, threadId, null) }
}

/** A PC's threads and then, when that can't make the PC prompt unasked, its sessions, after its catalog arrived. */
private fun Core.agentRefresh(pcId: String) {
    if (agentRefreshes[pcId]?.isActive == true) return
    agentRefreshes[pcId] = scope.launch {
        if (agentThreads(pcId) is AgentCall.Ok) agentSessionsIfAllowed(pcId)
    }
}

private fun Core.agentRefreshSessions(pcId: String) {
    if (agentSessionRefreshes[pcId]?.isActive == true) return
    agentSessionRefreshes[pcId] = scope.launch { agentSessions(pcId) }
}

internal suspend fun <T> Core.agentCall(block: suspend (G7LinkNode) -> T): AgentCall<T> {
    startJob?.join()
    val current = node ?: return AgentCall.Failed(AgentFailure.OFFLINE)
    return try {
        AgentCall.Ok(block(current))
    } catch (e: G7LinkException) {
        AgentCall.Failed(agentFailure(e))
    }
}

internal fun Core.agentFailure(e: G7LinkException): AgentFailure = when (e) {
    is G7LinkException.Denied -> AgentFailure.DENIED
    is G7LinkException.Unsupported -> AgentFailure.UNSUPPORTED
    is G7LinkException.NotFound -> AgentFailure.NOT_FOUND
    is G7LinkException.Offline, is G7LinkException.NotPaired -> AgentFailure.OFFLINE
    is G7LinkException.Timeout -> AgentFailure.TIMEOUT
    else -> AgentFailure.OTHER
}
