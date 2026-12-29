// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.Device
import app.g7link.android.core.OpenTranscript
import app.g7link.android.core.agentExport
import app.g7link.android.core.agentMoveOffered
import app.g7link.android.core.agentReplyNeeds
import app.g7link.android.core.agentSessionClosed
import app.g7link.android.core.agentSessionContinue
import app.g7link.android.core.agentSessionHidden
import app.g7link.android.core.agentSessionKeep
import app.g7link.android.core.agentSessionMove
import app.g7link.android.core.agentSessionReply
import app.g7link.android.core.agentSessionReplyCheck
import app.g7link.android.core.agentSessionShown
import app.g7link.android.ui.theme.G7Header
import app.g7link.android.ui.theme.G7IconButton
import app.g7link.android.ui.theme.G7Icons
import app.g7link.core.AgentLink
import app.g7link.core.AgentSession
import app.g7link.core.AgentSessionSource
import app.g7link.core.AgentSessionState
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How far opening the session got. */
private enum class SessionLoad { LOADING, READY, NOT_ALLOWED, UNAVAILABLE, UNREACHABLE, GONE, FAILED }

/**
 * A session started on a PC outside G7 (in a terminal or the agent's own app),
 * followed: its transcript with what it does now, where it runs, and Keep in
 * status bar. Where the PC offers it, a reply typed here goes into the
 * session's own window on the PC (plans/reply-on-pc.md); the PC decides each
 * time, and nothing is sent unless the user sends it. Once it's no longer open
 * anywhere it can be continued here as a thread; while it is idle in a
 * terminal, "Move to G7" has the PC close the agent there and continue it here
 * in one tap (plans/move-and-focus.md). Nothing is written to disk; leaving
 * drops the transcript and the draft.
 *
 * Its header is two rows (owner's feedback, 2026-11-21): Back, the title and
 * its actions (Keep in status bar as a toggle, More), then one line with its
 * state, agent, folder and where it runs; tapping the line shows the whole
 * sentence. The footer under the transcript is one component, [SessionFooter].
 */
@Composable
fun AgentSessionScreen(
    device: Device,
    core: Core,
    sessionId: String,
    onOpenThread: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val resources = LocalResources.current
    val context = LocalContext.current
    val all by core.agents.collectAsStateWithLifecycle()
    val keptSessions by core.agentKeptSessions.collectAsStateWithLifecycle()
    val agents = all[device.id] ?: AgentsState()
    val session = agents.session(sessionId)
    val open = agents.openSession?.takeIf { it.sessionId == sessionId }
    var load by remember(sessionId) { mutableStateOf(SessionLoad.LOADING) }
    var attempt by remember(sessionId) { mutableIntStateOf(0) }
    var continuing by remember(sessionId) { mutableStateOf(false) }
    var sharing by remember(sessionId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val now = rememberNow()
    val retry: () -> Unit = { attempt++ }

    // Leaving the view drops the transcript.
    DisposableEffect(device.id, sessionId) {
        onDispose { core.agentSessionClosed(device.id, sessionId) }
    }
    // In front, the PC sends its items; on coming back or reconnecting, its newest page is read again.
    LaunchedEffect(device.id, sessionId, device.online, attempt, lifecycle) {
        if (!device.online) {
            load = SessionLoad.UNREACHABLE
            return@LaunchedEffect
        }
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            try {
                load = when (val result = core.agentSessionShown(device.id, sessionId)) {
                    is AgentCall.Ok -> SessionLoad.READY
                    is AgentCall.Failed -> when (result.failure) {
                        AgentFailure.DENIED -> SessionLoad.NOT_ALLOWED
                        AgentFailure.UNSUPPORTED -> SessionLoad.UNAVAILABLE
                        AgentFailure.NOT_FOUND -> SessionLoad.GONE
                        AgentFailure.OFFLINE, AgentFailure.TIMEOUT -> SessionLoad.UNREACHABLE
                        AgentFailure.OTHER -> SessionLoad.FAILED
                    }
                }
                awaitCancellation()
            } finally {
                core.agentSessionHidden(device.id, sessionId)
            }
        }
    }

    val agentName = session?.let { agents.agentName(it.agent) }.orEmpty()
    val kept = "${device.id}/$sessionId" in keptSessions
    val continueHere: () -> Unit = {
        val current = session
        if (current != null && !continuing) {
            continuing = true
            scope.launch {
                when (val result = core.agentSessionContinue(device.id, sessionId)) {
                    is AgentCall.Ok -> onOpenThread(result.value.id)
                    is AgentCall.Failed -> core.say(
                        when (result.failure) {
                            AgentFailure.DENIED -> resources.getString(R.string.agents_session_add_folder, current.folder, device.name)
                            AgentFailure.UNSUPPORTED -> resources.getString(R.string.agents_session_agent_unavailable, agentName, device.name)
                            AgentFailure.NOT_FOUND -> resources.getString(R.string.agents_session_gone, device.name)
                            AgentFailure.OFFLINE, AgentFailure.TIMEOUT -> resources.getString(R.string.agents_unreachable_title, device.name)
                            // The PC's BUSY: something opened it again since the list said it could continue.
                            AgentFailure.OTHER -> when (current.source) {
                                AgentSessionSource.TERMINAL -> resources.getString(R.string.agents_session_open_terminal)
                                AgentSessionSource.DESKTOP_APP -> resources.getString(R.string.agents_session_open_app, agentName)
                                AgentSessionSource.OTHER -> resources.getString(R.string.agents_session_open_other, device.name)
                            }
                        },
                    )
                }
                continuing = false
            }
        }
    }

    val share: () -> Unit = {
        val title = session?.title.orEmpty()
        if (!sharing) {
            sharing = true
            scope.launch {
                when (val result = core.agentExport(device.id, null, sessionId)) {
                    is AgentCall.Ok -> if (!AgentShare.share(context, result.value, title)) {
                        core.say(resources.getString(R.string.agents_share_failed))
                    }
                    is AgentCall.Failed -> core.say(
                        when (result.failure) {
                            AgentFailure.DENIED -> resources.getString(R.string.agents_session_allow_on, device.name)
                            AgentFailure.UNSUPPORTED -> resources.getString(R.string.agents_unavailable, device.name)
                            AgentFailure.NOT_FOUND -> resources.getString(R.string.agents_session_gone, device.name)
                            AgentFailure.OFFLINE, AgentFailure.TIMEOUT -> resources.getString(R.string.agents_unreachable_title, device.name)
                            AgentFailure.OTHER -> resources.getString(R.string.agents_share_failed)
                        },
                    )
                }
                sharing = false
            }
        }
    }

    // Reply on the PC (plans/reply-on-pc.md §6): the PC says whether it can, and does it; this screen keeps the draft.
    var reply by remember(sessionId) { mutableStateOf(ReplyState()) }
    var checkTick by remember(sessionId) { mutableIntStateOf(0) }
    var lastCheckMs by remember(sessionId) { mutableLongStateOf(0L) }
    var why by remember(sessionId) { mutableStateOf(false) }
    val presence by core.agentPresence.collectAsStateWithLifecycle()
    val pcLocked = presence[device.id]?.locked
    val pcInUse = presence[device.id]?.atPc
    val currentSession by rememberUpdatedState(session)
    // Asked when the view comes into view, when the session's state or the PC's lock changes, and when the box gains focus.
    LaunchedEffect(device.id, sessionId, load, device.online, session?.state, session?.guess, pcLocked, pcInUse, checkTick, lifecycle) {
        if (load != SessionLoad.READY || !device.online) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            if (!AgentReplyModel.shouldCheck(reply, currentSession)) return@repeatOnLifecycle
            delay((lastCheckMs + AgentReplyModel.CHECK_GAP_MS - System.currentTimeMillis()).coerceIn(CHECK_SETTLE_MS, AgentReplyModel.CHECK_GAP_MS))
            val epoch = reply.epoch
            lastCheckMs = System.currentTimeMillis()
            val answer = core.agentSessionReplyCheck(device.id, sessionId)
            currentSession?.let { reply = AgentReplyModel.checked(reply, epoch, answer, it) }
        }
    }
    // In use or too fast: asked again once the PC says it may be worth it, while it keeps saying so.
    LaunchedEffect(reply.retryMs, reply.note, lastCheckMs) {
        val wait = reply.retryMs ?: return@LaunchedEffect
        delay(wait.coerceAtLeast(RETRY_LEAST_MS))
        checkTick++
    }
    LaunchedEffect(open?.items) { open?.items?.let { reply = AgentReplyModel.itemsSeen(reply, it) } }
    // Each reply sent takes the transcript back to its end (AgentRowsList's jump).
    var jumps by remember(sessionId) { mutableIntStateOf(0) }
    val sendReply: () -> Unit = {
        val out = AgentReplyModel.outgoing(reply, session)
        if (out != null) {
            val (text, confirm) = out
            // Back to the end, where the reply and what answers it come in.
            jumps++
            val lastSeq = AgentReplyModel.lastSeq(open?.items.orEmpty())
            reply = AgentReplyModel.sendStarted(reply)
            val epoch = reply.epoch
            scope.launch {
                // One act of the user's. Only "in use" with the PC's wait is sent again, for up to a
                // minute while "Waiting until guchu is free…" shows (plans/reply-tabs-idle.md §4);
                // an answer that never came is never sent again. Leaving the screen ends it.
                val startedMs = System.currentTimeMillis()
                var answer = core.agentSessionReply(device.id, sessionId, text, confirm)
                while (true) {
                    val nowMs = System.currentTimeMillis()
                    val gap = AgentReplyModel.waitFor(reply, epoch, answer, startedMs, nowMs) ?: break
                    reply = AgentReplyModel.waiting(reply, nowMs + gap)
                    delay(gap)
                    // Cancelled while it waited: the box is free again and nothing more goes.
                    if (!AgentReplyModel.stillWaiting(reply, epoch)) return@launch
                    reply = AgentReplyModel.resending(reply)
                    answer = core.agentSessionReply(device.id, sessionId, text, confirm)
                }
                reply = AgentReplyModel.replied(reply, answer, text, lastSeq, currentSession)
            }
        }
    }
    // What the PC's capabilities say, read again when they change: why it can't type replies, and whether it moves sessions.
    val replyNeeds = remember(device.id, device.features) { core.agentReplyNeeds(device.id) }
    val pcMoves = remember(device.id, device.features) { core.agentMoveOffered(device.id) }
    val replyFooter = AgentReplyModel.footer(reply, session, replyNeeds)
    reply.confirm?.let { confirm ->
        ReplyConfirmSheet(confirm = confirm, pcName = device.name, onSend = sendReply, onCancel = { reply = AgentReplyModel.confirmCancelled(reply) })
    }

    // Move to G7 (plans/move-and-focus.md §10): the PC ends the agent where it runs and continues the session here as a thread.
    var move by remember(sessionId) { mutableStateOf(MoveState()) }
    val moveOffered = AgentMoveModel.offered(pcMoves, session)
    val moveHere: (String?) -> Unit = { confirm ->
        if (!move.asking && (confirm != null || moveOffered)) {
            move = AgentMoveModel.started(move)
            val epoch = move.epoch
            scope.launch {
                // One act of the user's: sent once, never again by itself.
                val answer = core.agentSessionMove(device.id, sessionId, confirm)
                move = AgentMoveModel.answered(move, epoch, answer, System.currentTimeMillis())
                AgentMoveModel.opens(answer)?.let(onOpenThread)
            }
        }
    }
    // Closed on the PC but not continued yet (a Codex that wrote recently): continued here once its list allows it, for two minutes.
    LaunchedEffect(move.closedAtMs, session?.canContinue) {
        val at = move.closedAtMs ?: return@LaunchedEffect
        if (AgentMoveModel.shouldContinue(move, currentSession, System.currentTimeMillis())) {
            move = AgentMoveModel.continued(move)
            continueHere()
            return@LaunchedEffect
        }
        delay((at + AgentMoveModel.CLOSED_WAIT_MS - System.currentTimeMillis()).coerceAtLeast(0L))
        move = AgentMoveModel.expired(move, System.currentTimeMillis())
    }
    LaunchedEffect(session?.state) { move = AgentMoveModel.sessionChanged(move) }
    move.confirm?.let { confirm ->
        MoveConfirmSheet(
            confirm = confirm,
            agentName = agentName,
            pcName = device.name,
            onMove = { moveHere(confirm.nonce) },
            onCancel = { move = AgentMoveModel.confirmCancelled(move) },
        )
    }
    val moveUi = MoveUi(
        show = AgentMoveModel.shown(move, moveOffered),
        note = move.note,
        move = { moveHere(null) },
        dismiss = { move = AgentMoveModel.dismissed(move) },
    )
    val cantReply = replyFooter as? ReplyFooter.Cant
    LaunchedEffect(cantReply == null) { if (cantReply == null) why = false }
    if (why && cantReply != null) {
        ReplyWhySheet(cant = cantReply, agentName = agentName, pcName = device.name, onDismiss = { why = false })
    }

    // The same rows as a thread's (contract §P6.1): no turns or phases from a session, so a turn reads as answered once it settles.
    var openKeys by remember(sessionId) { mutableStateOf(emptySet<String>()) }
    val transcript = remember(device.id, sessionId) { OpenTranscript(device.id, sessionId, session = true) }
    val reader = remember(transcript) { TranscriptReader(core, transcript, scope) }
    val ffiRows = remember(sessionId) { FfiRows() }
    DisposableEffect(ffiRows) { onDispose { ffiRows.close() } }
    val feedKey = "session:$sessionId"
    val feed = remember(ffiRows) { RowsFeed(feedKey, ffiRows::make) }
    LaunchedEffect(feed) { feed.start(this) }
    val input = remember(open, session, openKeys) {
        if (open != null && session != null) AgentsModel.sessionTimelineInput(open, session, openKeys) else null
    }
    LaunchedEffect(feed, input) { input?.let(feed::submit) }
    val made by feed.rows.collectAsStateWithLifecycle()
    val rows = made?.takeIf { it.input.key == feedKey }?.rows.orEmpty()
    val itemsById = remember(open?.items) { open?.items.orEmpty().associateBy { it.id } }
    var full by remember(sessionId) { mutableStateOf<FullView?>(null) }
    var link by remember(sessionId) { mutableStateOf<PendingLink?>(null) }
    val currentRows by rememberUpdatedState(rows)
    val copy = rememberCopy { core.say(resources.getString(R.string.agents_copied)) }
    val actions = remember(copy) {
        RowActions(
            toggle = { key -> reader.toggle(currentRows, key, key in openKeys) { turn -> openKeys = turn(openKeys) } },
            link = { span, text ->
                // A link whose text is its target opens at once; any other shows where it goes first.
                val shown = span.style.link == AgentLink.SHOWN
                if (shown) openLink(context, span.href)
                if (!shown) link = PendingLink(span.href, text)
            },
            copy = copy,
            output = { itemId -> full = FullView.Output(itemId) },
            diff = { title, doc -> full = FullView.Diff(title, doc) },
            mark = {},
        )
    }
    link?.let { shown ->
        LinkSheet(
            link = shown,
            onOpen = {
                link = null
                openLink(context, shown.href)
            },
            onDismiss = { link = null },
        )
    }

    val listState = rememberLazyListState()
    KeepShort(core, transcript, open?.items?.size ?: 0, input?.state, openKeys, listState)
    // A reply entered on the PC shows at the end, as a new message would.
    LaunchedEffect(reply.pending) { if (reply.pending != null) jumps++ }
    val drawer = rememberAgentsDrawer()
    BackHandler(enabled = full != null) { full = null }
    when (val view = full) {
        is FullView.Output -> {
            OutputFullScreen(item = itemsById[view.itemId], folder = session?.folder.orEmpty(), onClose = { full = null }, onCopy = copy)
            return
        }
        is FullView.Diff -> {
            DiffFullScreen(title = view.title, doc = view.doc, onClose = { full = null })
            return
        }
        // A followed session has no requests, turns, source control or scripts of its own.
        is FullView.Edit, is FullView.Changes, is FullView.Review, is FullView.Pr, is FullView.Push, is FullView.RunOutput, null -> Unit
    }

    AgentsDrawer(
        device = device,
        core = core,
        control = drawer,
        selected = DrawerSelection.Session(sessionId),
        // A thread replaces this view as Continue here does; another session as from its notification.
        onOpenThread = onOpenThread,
        onOpenSession = { id -> AgentsNavigation.open(context, device.id, sessionId = id) },
        modifier = modifier,
    ) {
        // The reply box rides on the keyboard, as the thread's does.
        Column(Modifier.fillMaxSize().imePadding()) {
            G7Header(title = session?.title.orEmpty(), onBack = onBack) {
                AgentsDrawerButton(drawer)
                if (session != null && session.state != AgentSessionState.ENDED) {
                    KeepToggle(kept = kept, onChange = { on -> core.agentSessionKeep(device.id, sessionId, on) })
                }
                SessionMenu(canShare = session != null && load == SessionLoad.READY && !sharing, onShare = share)
            }
            if (session != null) {
                SessionLine(
                    session = session,
                    agentName = agentName,
                    pcName = device.name,
                    now = now,
                    replies = replyFooter is ReplyFooter.Box,
                    modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
                )
            }
            when {
                load == SessionLoad.GONE || open?.removed == true || (load == SessionLoad.READY && session == null) ->
                    AgentsEmptyState(title = stringResource(R.string.agents_session_gone, device.name))
                load == SessionLoad.UNREACHABLE -> AgentsEmptyState(
                    title = stringResource(R.string.agents_unreachable_title, device.name),
                    body = stringResource(R.string.agents_unreachable_body),
                    action = stringResource(R.string.agents_try_again),
                    onAction = retry,
                )
                load == SessionLoad.NOT_ALLOWED -> AgentsEmptyState(
                    title = stringResource(R.string.agents_session_allow_on, device.name),
                    action = stringResource(R.string.agents_try_again),
                    onAction = retry,
                )
                load == SessionLoad.UNAVAILABLE -> AgentsEmptyState(
                    title = stringResource(R.string.agents_unavailable, device.name),
                    action = stringResource(R.string.agents_try_again),
                    onAction = retry,
                )
                load == SessionLoad.FAILED -> AgentsEmptyState(
                    title = stringResource(R.string.agents_failed_generic),
                    action = stringResource(R.string.agents_try_again),
                    onAction = retry,
                )
                open == null || !open.loaded || session == null || made == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(stringResource(R.string.agents_loading), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                else -> {
                    val pending = AgentReplyModel.pendingRow(reply, session)
                    val pendingRows: (LazyListScope.() -> Unit)? = if (pending == null) {
                        null
                    } else {
                        {
                            item(key = PENDING_KEY, contentType = "pending") { PendingReplyRow(pending, agentName = agentName, pcName = device.name) }
                        }
                    }
                    AgentRowsList(
                        rows = rows,
                        context = remember(itemsById, session.folder, agentName, made?.input?.reading) {
                            RowsContext(itemsById, session.folder, agentName = agentName, reading = made?.input?.reading.orEmpty())
                        },
                        actions = actions,
                        earlier = EarlierState.of(open.transcript.oldest, made?.input?.oldest, open.moreBefore, reader.loadingEarlier),
                        onLoadEarlier = reader.loadEarlier,
                        listState = listState,
                        modifier = Modifier.weight(1f),
                        footer = pendingRows,
                        jump = jumps,
                    )
                    SessionFooter(
                        session = session,
                        agents = agents,
                        agentName = agentName,
                        pcName = device.name,
                        now = now,
                        running = remember(open.items) { AgentsModel.runningTool(open.items) },
                        continuing = continuing,
                        onContinue = continueHere,
                        reply = replyFooter,
                        draft = reply.draft,
                        onReply = ReplyActions(
                            text = { reply = AgentReplyModel.typed(reply, it) },
                            focus = { focused -> if (focused) checkTick++ },
                            send = sendReply,
                            dismiss = { reply = AgentReplyModel.dismissed(reply) },
                            why = { why = true },
                            cancelWait = { reply = AgentReplyModel.waitCancelled(reply) },
                        ),
                        move = moveUi,
                    )
                }
            }
        }
    }
}

/**
 * "Started in a terminal on guchu. Read only.": where it runs, whole; an
 * ended one can be continued, and one the PC takes replies for can be
 * answered, so neither is only read.
 */
@Composable
private fun startedSentence(session: AgentSession, agentName: String, pcName: String, replies: Boolean): String {
    val where = when (session.source) {
        AgentSessionSource.TERMINAL -> stringResource(R.string.agents_session_started_terminal, pcName)
        AgentSessionSource.DESKTOP_APP -> stringResource(R.string.agents_session_started_app, agentName, pcName)
        AgentSessionSource.OTHER -> stringResource(R.string.agents_session_started_other, pcName)
    }
    return if (session.state == AgentSessionState.ENDED || replies) where else "$where ${stringResource(R.string.agents_session_read_only)}"
}

/**
 * The header's second row: "● Working for 1 h · Claude · g7linux · in the
 * Claude app, read only" on one line ("reply on the PC" while the PC takes
 * replies for it); a tap shows where it was started in a whole sentence
 * under it.
 */
@Composable
private fun SessionLine(session: AgentSession, agentName: String, pcName: String, now: Long, replies: Boolean, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    var whole by remember(session.id) { mutableStateOf(false) }
    // A usage limit reads as such, with the still mark (owner's report, 2026-11-21).
    val (word, color) = sessionWord(session, now)
    val where = when (session.source) {
        AgentSessionSource.TERMINAL -> stringResource(R.string.agents_session_in_terminal)
        AgentSessionSource.DESKTOP_APP -> stringResource(R.string.agents_session_in_app, agentName)
        AgentSessionSource.OTHER -> null
    }
    val place = where?.let {
        when {
            session.state == AgentSessionState.ENDED -> it
            replies -> stringResource(R.string.agents_pc_reply_line, it)
            else -> stringResource(R.string.agents_session_line_read_only, it)
        }
    }
    val rest = listOfNotNull(agentName.ifBlank { null }, session.folder.ifBlank { null }, place).joinToString(" · ", prefix = "· ")
    val sentence = startedSentence(session, agentName, pcName, replies)
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(6.dp))
            .clickable(role = Role.Button, onClickLabel = sentence) { whole = !whole },
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            SessionLookMark(AgentsModel.sessionLook(session))
            Text(word, style = MaterialTheme.typography.labelMedium, color = color, maxLines = 1)
            Text(rest, style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (whole) Text(sentence, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
    }
}

/** "Keep in status bar" as a toggle in the header: a bell, on while it's kept. */
@Composable
private fun KeepToggle(kept: Boolean, onChange: (Boolean) -> Unit) {
    val label = stringResource(R.string.agents_session_keep)
    G7IconButton(
        icon = G7Icons.bell,
        contentDescription = label,
        onClick = { onChange(!kept) },
        selected = kept,
        tint = if (kept) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.semantics { toggleableState = if (kept) ToggleableState.On else ToggleableState.Off },
    )
}

/** The header's More: Share. */
@Composable
private fun SessionMenu(canShare: Boolean, onShare: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        G7IconButton(icon = AgentGlyphs.more, contentDescription = stringResource(R.string.agents_more), onClick = { open = true })
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.agents_share)) },
                enabled = canShare,
                onClick = {
                    open = false
                    onShare()
                },
            )
        }
    }
}

/** The pending reply's place at the end of the transcript. */
private const val PENDING_KEY = "reply-pending"

/** A check waits this long after what asked for it, so a burst of changes asks once. */
private const val CHECK_SETTLE_MS = 300L

/** The least wait before asking again after "in use" or "too fast". */
private const val RETRY_LEAST_MS = 1_000L
