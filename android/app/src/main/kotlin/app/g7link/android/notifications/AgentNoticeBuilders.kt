// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.notifications

import android.annotation.SuppressLint
import android.app.Notification
import android.content.Context
import android.os.Build
import app.g7link.android.R
import app.g7link.android.ui.agents.AgentsModel
import app.g7link.core.AgentSessionSource
import java.util.Date

/** How much of a command or change shows in the expanded notification. */
private const val MAX_BODY_CHARS = 600

@SuppressLint("NewApi")
internal fun AgentNotifications.working(context: Context, pcName: String, tag: String, notice: AgentNotice.Working): Notification {
    val since = notice.sinceMs ?: workingSince.getOrPut(tag) { System.currentTimeMillis() }
    val lines = workingLines(
        notice,
        now = { context.getString(R.string.agents_step_now, it) },
        stepOf = { at, of -> context.getString(R.string.agents_step_of, at, of) },
    )
    val open = openIntent(context, notice.pcId, notice.threadId)
    // On the lock screen: who works on which PC, never the folder, the step or the plan.
    val public = Notification.Builder(context, CHANNEL_WORKING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.agents_notify_working_public, notice.agent, pcName))
        .setContentIntent(open)
        .setShowWhen(true)
        .setWhen(since)
        .setUsesChronometer(true)
    for (action in workingActions()) public.addAction(action(context, action, notice.pcId, notice.threadId, null))
    val builder = Notification.Builder(context, CHANNEL_WORKING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.agents_notify_working, notice.agent, notice.folder))
        .setContentText(lines.firstOrNull() ?: notice.title)
        .setStyle(Notification.BigTextStyle().bigText(lines.joinToString("\n")))
        .setSubText(pcName)
        .setContentIntent(open)
        .setDeleteIntent(dismissIntent(context, tag, notice.pcId, thread = notice.threadId, session = null))
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setShowWhen(true)
        .setWhen(since)
        .setUsesChronometer(true)
        .setCategory(Notification.CATEGORY_PROGRESS)
    for (action in workingActions()) builder.addAction(action(context, action, notice.pcId, notice.threadId, null))
    promote(builder, notice.agent)
    return builder.build()
}

@SuppressLint("NewApi")
internal fun AgentNotifications.sessionWorking(context: Context, pcName: String, tag: String, notice: AgentNotice.SessionWorking): Notification {
    val since = notice.sinceMs ?: workingSince.getOrPut(tag) { System.currentTimeMillis() }
    val where = startedWhere(context, notice.source, notice.agent, pcName)
    val lines = listOfNotNull(
        notice.title.ifBlank { null },
        notice.step?.let { context.getString(R.string.agents_step_now, it) },
        where,
    )
    val open = openSessionIntent(context, notice.pcId, notice.sessionId)
    val public = Notification.Builder(context, CHANNEL_WORKING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.agents_notify_working_public, notice.agent, pcName))
        .setContentIntent(open)
        .setShowWhen(true)
        .setWhen(since)
        .setUsesChronometer(true)
    for (action in sessionWorkingActions()) public.addAction(sessionAction(context, action, notice.pcId, notice.sessionId))
    val builder = Notification.Builder(context, CHANNEL_WORKING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.agents_notify_working, notice.agent, notice.folder))
        .setContentText(lines.firstOrNull() ?: where)
        .setStyle(Notification.BigTextStyle().bigText(lines.joinToString("\n")))
        .setSubText(pcName)
        .setContentIntent(open)
        .setDeleteIntent(dismissIntent(context, tag, notice.pcId, thread = null, session = notice.sessionId))
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setShowWhen(true)
        .setWhen(since)
        .setUsesChronometer(true)
        .setCategory(Notification.CATEGORY_PROGRESS)
    for (action in sessionWorkingActions()) builder.addAction(sessionAction(context, action, notice.pcId, notice.sessionId))
    promote(builder, notice.agent)
    return builder.build()
}

/**
 * Asks Android 16 to show it as a Live Update: in the status bar's chip
 * (the agent's name, which fits the chip) and at the top of the shade. The
 * standard and big-text styles both qualify; no bar, not colorized.
 */
@SuppressLint("NewApi")
private fun AgentNotifications.promote(builder: Notification.Builder, agent: String) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
        runCatching { builder.setRequestPromotedOngoing(true) }
        runCatching { builder.setShortCriticalText(agent) }
    }
}

private fun AgentNotifications.startedWhere(context: Context, source: AgentSessionSource, agent: String, pcName: String): String = when (source) {
    AgentSessionSource.TERMINAL -> context.getString(R.string.agents_session_started_terminal, pcName)
    AgentSessionSource.DESKTOP_APP -> context.getString(R.string.agents_session_started_app, agent, pcName)
    AgentSessionSource.OTHER -> context.getString(R.string.agents_session_started_other, pcName)
}

/** "Kilele · 1 of 3": the PC, and where this one is among those waiting in the thread. */
private fun AgentNotifications.subText(context: Context, pcName: String, count: Pair<Int, Int>?): String =
    if (count == null) pcName else listOf(pcName, context.getString(R.string.agents_notify_count, count.first, count.second)).joinToString(" · ")

internal fun AgentNotifications.waiting(context: Context, pcName: String, notice: AgentNotice.Waiting, quiet: Boolean, count: Pair<Int, Int>?): Notification {
    val ask = notice.ask
    val channel = waitingChannel(notice.through)
    val open = openIntent(context, notice.pcId, notice.threadId)
    val publicTitle = context.getString(R.string.agents_notify_waiting_public, notice.agent, pcName)
    val public = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(publicTitle)
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
    for (action in publicWaitingActions()) public.addAction(action(context, action, notice.pcId, notice.threadId, ask.token))
    val title = if (notice.folder != null) {
        context.getString(R.string.agents_notify_waiting_title, notice.agent, notice.folder)
    } else {
        publicTitle
    }
    val body = AgentsModel.askBody(ask) ?: ask.path
    val expanded = listOfNotNull(ask.title.ifBlank { null }, body?.take(MAX_BODY_CHARS)).joinToString("\n")
    val now = System.currentTimeMillis()
    val builder = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(ask.title)
        .setStyle(Notification.BigTextStyle().bigText(expanded))
        .setSubText(subText(context, pcName, count))
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setOnlyAlertOnce(quiet)
        .setShowWhen(true)
        .setWhen(now)
    // The request lapses on the PC after its time; so does its notification.
    if (ask.expiresMs > now) builder.setTimeoutAfter(ask.expiresMs - now)
    for (action in waitingActions(notice.allowable, Build.VERSION.SDK_INT, notice.sayWhy)) {
        builder.addAction(action(context, action, notice.pcId, notice.threadId, ask.token))
    }
    return builder.build()
}

/**
 * A question waits: who asks and where, and what when it asks one thing;
 * on the lock screen, only who. Its options and Type when it fits here
 * (contract §V3.2), else "Open to answer" and Review.
 */
internal fun AgentNotifications.asking(context: Context, pcName: String, notice: AgentNotice.Asking, quiet: Boolean, count: Pair<Int, Int>?): Notification {
    val channel = waitingChannel(notice.through)
    val open = openIntent(context, notice.pcId, notice.threadId)
    val publicTitle = context.getString(R.string.agents_notify_waiting_public, notice.agent, pcName)
    val public = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(publicTitle)
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
    val title = if (notice.folder != null) {
        context.getString(R.string.agents_notify_waiting_title, notice.agent, notice.folder)
    } else {
        publicTitle
    }
    val asks = context.resources.getQuantityString(R.plurals.agents_question_asked, notice.count, notice.count)
    val words = notice.text?.take(MAX_BODY_CHARS)
    val answers = notice.answers
    val lines = listOfNotNull(
        notice.title.ifBlank { null },
        words ?: asks,
        if (answers == null) context.getString(R.string.agents_notify_open_to_answer) else null,
    )
    val now = System.currentTimeMillis()
    val builder = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(words ?: asks)
        .setStyle(Notification.BigTextStyle().bigText(lines.joinToString("\n")))
        .setSubText(subText(context, pcName, count))
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setOnlyAlertOnce(quiet)
        .setShowWhen(true)
        .setWhen(now)
    if (notice.expiresMs > now) builder.setTimeoutAfter(notice.expiresMs - now)
    for (action in askingActions(answers)) {
        builder.addAction(action(context, action, notice.pcId, notice.threadId, notice.token, answers))
    }
    return builder.build()
}

/** A kept session waits in its terminal or app on the PC: answered there, so nothing to press. */
internal fun AgentNotifications.sessionWaiting(context: Context, pcName: String, notice: AgentNotice.SessionWaiting, again: Boolean): Notification {
    val title = context.getString(R.string.agents_notify_waiting_public, notice.agent, pcName)
    val answer = context.getString(R.string.agents_session_answer_on, pcName)
    val open = openSessionIntent(context, notice.pcId, notice.sessionId)
    val public = Notification.Builder(context, CHANNEL_WAITING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(answer)
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
    val builder = Notification.Builder(context, CHANNEL_WAITING)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(answer)
        .setStyle(Notification.BigTextStyle().bigText(listOfNotNull(notice.title.ifBlank { null }, answer).joinToString("\n")))
        .setSubText(pcName)
        .setContentIntent(open)
        .setCategory(Notification.CATEGORY_MESSAGE)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setOnlyAlertOnce(again)
        .setShowWhen(true)
        .setWhen(System.currentTimeMillis())
    for (action in sessionWaitingActions()) builder.addAction(sessionAction(context, action, notice.pcId, notice.sessionId))
    return builder.build()
}

internal fun AgentNotifications.finished(context: Context, pcName: String, notice: AgentNotice.Finished, speaking: Boolean, again: Boolean): Notification {
    val title = when (notice.kind) {
        FinishKind.DONE -> context.getString(R.string.agents_notify_done_title, notice.agent)
        FinishKind.FAILED -> context.getString(R.string.agents_notify_failed_title, notice.agent)
        FinishKind.PAUSED -> context.getString(R.string.agents_notify_paused_title, notice.agent)
        FinishKind.PLAN -> notice.folder?.let { context.getString(R.string.agents_notify_plan_title, notice.agent, it) }
            ?: context.getString(R.string.agents_notify_done_title, notice.agent)
    }
    val detail = when (notice.kind) {
        FinishKind.PAUSED -> notice.resetsMs?.let {
            context.getString(R.string.agents_usage_resets, android.text.format.DateFormat.getTimeFormat(context).format(Date(it)))
        } ?: context.getString(R.string.agents_usage_limit)
        else -> notice.text
    }
    val open = openIntent(context, notice.pcId, notice.threadId)
    // On the lock screen: who finished, never the thread, its folder, its summary or the error.
    val public = Notification.Builder(context, CHANNEL_DONE)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(if (notice.kind == FinishKind.PLAN) context.getString(R.string.agents_notify_done_title, notice.agent) else title)
        .setContentIntent(open)
    val builder = Notification.Builder(context, CHANNEL_DONE)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(finishedLine(notice.title, detail))
        .setSubText(pcName)
        .setContentIntent(open)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(public.build())
        .setAutoCancel(true)
        .setShowWhen(true)
        .setWhen(System.currentTimeMillis())
        .setOnlyAlertOnce(again)
        .setCategory(if (notice.kind == FinishKind.DONE || notice.kind == FinishKind.PLAN) Notification.CATEGORY_STATUS else Notification.CATEGORY_ERROR)
    if (notice.silent) silence(builder, tag(notice.pcId, notice.threadId))
    for (action in finishedActions(notice.kind, Build.VERSION.SDK_INT, speaking)) {
        builder.addAction(action(context, action, notice.pcId, notice.threadId, null))
    }
    return builder.build()
}

/**
 * Posted without a sound or a vibration (the PC is in Do Not Disturb), as
 * AndroidX's `setSilent` does it: in a group of its own whose summary alone
 * may alert, which a lone notification never is.
 */
private fun AgentNotifications.silence(builder: Notification.Builder, tag: String) {
    builder.setGroup("silent:$tag").setGroupAlertBehavior(Notification.GROUP_ALERT_SUMMARY)
}
