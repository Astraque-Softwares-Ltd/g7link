// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.notifications

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import app.g7link.android.R
import app.g7link.android.ui.MainActivity
import app.g7link.android.ui.agents.NoticeAnswers

@SuppressLint("NewApi")
internal fun AgentNotifications.action(
    context: Context,
    spec: NoticeAction,
    pcId: String,
    threadId: String,
    token: String?,
    answers: NoticeAnswers? = null,
): Notification.Action {
    val icon = Icon.createWithResource(context, R.drawable.ic_notification)
    val (label, intent) = when (spec.kind) {
        NoticeAction.Kind.REVIEW -> context.getString(R.string.agents_review) to openIntent(context, pcId, threadId)
        NoticeAction.Kind.DENY -> context.getString(R.string.agents_deny) to
            broadcast(context, AgentActionReceiver.ACTION_DENY, pcId, threadId, token, mutable = false)
        // RemoteInput fills in the reason, so this intent has to be mutable (it's explicit).
        NoticeAction.Kind.DENY_WHY -> context.getString(R.string.agents_notify_say_why) to
            broadcast(context, AgentActionReceiver.ACTION_DENY_WHY, pcId, threadId, token, mutable = true)
        NoticeAction.Kind.ALLOW -> context.getString(R.string.agents_allow) to
            broadcast(context, AgentActionReceiver.ACTION_ALLOW, pcId, threadId, token, mutable = false)
        NoticeAction.Kind.STOP -> context.getString(R.string.agents_stop) to
            broadcast(context, AgentActionReceiver.ACTION_STOP, pcId, threadId, null, mutable = false)
        // RemoteInput fills in the typed text, so this one intent has to be mutable (it's explicit).
        NoticeAction.Kind.REPLY -> context.getString(R.string.agents_notify_reply) to
            broadcast(context, AgentActionReceiver.ACTION_REPLY, pcId, threadId, null, mutable = true)
        // Threads have no Stop following; a session's own action is built by sessionAction.
        NoticeAction.Kind.UNFOLLOW -> context.getString(R.string.agents_review) to openIntent(context, pcId, threadId)
        // The option's index travels, never its label: the receiver reads the label from the question as it is then.
        NoticeAction.Kind.OPTION -> answers?.options?.getOrNull(spec.option ?: -1).orEmpty() to
            broadcast(context, AgentActionReceiver.ACTION_OPTION, pcId, threadId, token, mutable = false, ask = answers?.askId, option = spec.option)
        NoticeAction.Kind.ANSWER -> context.getString(R.string.agents_notify_type) to
            broadcast(context, AgentActionReceiver.ACTION_ANSWER, pcId, threadId, token, mutable = true, ask = answers?.askId)
        NoticeAction.Kind.STOP_SPEAKING -> context.getString(R.string.agents_stop_speaking) to
            broadcast(context, AgentActionReceiver.ACTION_STOP_SPEAKING, pcId, threadId, null, mutable = false)
    }
    val builder = Notification.Action.Builder(icon, label, intent)
    val input = when (spec.kind) {
        NoticeAction.Kind.REPLY -> RemoteInput.Builder(REPLY_KEY).setLabel(label).build()
        NoticeAction.Kind.DENY_WHY -> RemoteInput.Builder(DENY_WHY_KEY).setLabel(label).build()
        NoticeAction.Kind.ANSWER -> RemoteInput.Builder(ANSWER_KEY).setLabel(context.getString(R.string.agents_notify_type_answer)).build()
        else -> null
    }
    if (input != null) {
        builder.addRemoteInput(input)
        builder.setAllowGeneratedReplies(false)
    }
    if (spec.authenticationRequired && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        builder.setAuthenticationRequired(true)
    }
    return builder.build()
}

/** A followed session's one action: Stop following (it turns Keep in status bar off). */
internal fun AgentNotifications.sessionAction(context: Context, spec: NoticeAction, pcId: String, sessionId: String): Notification.Action {
    val icon = Icon.createWithResource(context, R.drawable.ic_notification)
    val intent = Intent(context, AgentActionReceiver::class.java)
        .setAction(AgentActionReceiver.ACTION_UNFOLLOW)
        .setData(sessionIntentData("unfollow", pcId, sessionId))
        .putExtra(AgentActionReceiver.EXTRA_PC, pcId)
        .putExtra(AgentActionReceiver.EXTRA_SESSION, sessionId)
    val pending = PendingIntent.getBroadcast(
        context,
        (AgentActionReceiver.ACTION_UNFOLLOW + sessionTag(pcId, sessionId)).hashCode(),
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val label = when (spec.kind) {
        NoticeAction.Kind.UNFOLLOW -> context.getString(R.string.agents_session_stop_following)
        else -> context.getString(R.string.agents_review)
    }
    return Notification.Action.Builder(icon, label, pending).build()
}

/** Opens the thread in the app. Each thread has its own (the data URI), so one never takes another's extras. */
internal fun AgentNotifications.openIntent(context: Context, pcId: String, threadId: String): PendingIntent =
    PendingIntent.getActivity(
        context,
        tag(pcId, threadId).hashCode(),
        Intent(context, MainActivity::class.java)
            .setData(intentData("open", pcId, threadId, null))
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_PC, pcId)
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_THREAD, threadId)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

/** Opens a followed session's view in the app. */
internal fun AgentNotifications.openSessionIntent(context: Context, pcId: String, sessionId: String): PendingIntent =
    PendingIntent.getActivity(
        context,
        sessionTag(pcId, sessionId).hashCode(),
        Intent(context, MainActivity::class.java)
            .setData(sessionIntentData("open", pcId, sessionId))
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_PC, pcId)
            .putExtra(MainActivity.EXTRA_OPEN_AGENT_SESSION, sessionId)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

/** Tells [AgentActionReceiver] the user swiped a Live Update away. */
internal fun AgentNotifications.dismissIntent(context: Context, tag: String, pcId: String, thread: String?, session: String?): PendingIntent {
    val intent = Intent(context, AgentActionReceiver::class.java)
        .setAction(AgentActionReceiver.ACTION_DISMISSED)
        .setData(Uri.Builder().scheme("g7link-agent-dismissed").authority(pcId).appendPath(thread ?: session.orEmpty()).build())
        .putExtra(AgentActionReceiver.EXTRA_PC, pcId)
    if (thread != null) intent.putExtra(AgentActionReceiver.EXTRA_THREAD, thread)
    if (session != null) intent.putExtra(AgentActionReceiver.EXTRA_SESSION, session)
    return PendingIntent.getBroadcast(
        context,
        (AgentActionReceiver.ACTION_DISMISSED + tag).hashCode(),
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
}

private fun AgentNotifications.broadcast(
    context: Context,
    action: String,
    pcId: String,
    threadId: String,
    token: String?,
    mutable: Boolean,
    ask: String? = null,
    option: Int? = null,
): PendingIntent {
    // Each option is its own intent (the data differs), so one never takes another's index.
    val kind = if (option != null) "$action/$option" else action
    val intent = Intent(context, AgentActionReceiver::class.java)
        .setAction(action)
        .setData(intentData(kind, pcId, threadId, token))
        .putExtra(AgentActionReceiver.EXTRA_PC, pcId)
        .putExtra(AgentActionReceiver.EXTRA_THREAD, threadId)
    if (token != null) intent.putExtra(AgentActionReceiver.EXTRA_TOKEN, token)
    if (ask != null) intent.putExtra(AgentActionReceiver.EXTRA_ASK, ask)
    if (option != null) intent.putExtra(AgentActionReceiver.EXTRA_OPTION, option)
    val flags = PendingIntent.FLAG_UPDATE_CURRENT or
        if (mutable && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
    return PendingIntent.getBroadcast(context, (action + tag(pcId, threadId)).hashCode(), intent, flags)
}

private fun AgentNotifications.intentData(kind: String, pcId: String, threadId: String, token: String?): Uri =
    Uri.Builder()
        .scheme("g7link-agent")
        .authority(pcId)
        .appendPath(threadId)
        .appendPath(kind)
        .apply { if (token != null) appendPath(token) }
        .build()

private fun AgentNotifications.sessionIntentData(kind: String, pcId: String, sessionId: String): Uri =
    Uri.Builder()
        .scheme("g7link-agent-session")
        .authority(pcId)
        .appendPath(sessionId)
        .appendPath(kind)
        .build()
