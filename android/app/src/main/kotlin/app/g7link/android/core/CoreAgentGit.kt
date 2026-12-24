// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import app.g7link.core.AgentThread
import app.g7link.core.G7LinkException
import app.g7link.core.G7LinkNode
import app.g7link.android.ui.agents.AgentCall
import app.g7link.android.ui.agents.AgentFailure
import app.g7link.android.ui.agents.AgentsModel
import kotlinx.coroutines.launch

// ---- Source control (contract §SC6): read freely; commit after a review, push and pull requests behind the PC's switch ----

/** The thread's folder as git sees it; the strip under its status line follows it. */
suspend fun Core.agentGitStatus(pcId: String, threadId: String): AgentCall<app.g7link.android.ui.agents.GitStatus> =
    when (val result = agentCall { it.agentGitStatus(pcId, threadId) }) {
        is AgentCall.Ok -> {
            val status = app.g7link.android.ui.agents.AgentGitFfi.status(result.value)
            updateAgents(pcId) { AgentsModel.withGitStatus(it, threadId, status) }
            AgentCall.Ok(status)
        }
        is AgentCall.Failed -> result
    }

/**
 * What this phone kept of the folder from the PC, for the strip while it's away ("as of 12 min
 * ago"): the strip goes into the thread's state; the answer is when it was kept, null when nothing was.
 */
suspend fun Core.agentGitCached(pcId: String, threadId: String): Long? {
    val cached = (agentCall { it.agentCachedGit(pcId, threadId) } as? AgentCall.Ok)?.value ?: return null
    val strip = cached.strip?.let(app.g7link.android.ui.agents.AgentGitFfi::strip) ?: return null
    updateAgents(pcId) { AgentsModel.withGitStrip(it, threadId, strip) }
    return cached.savedMs
}

/** One file's uncommitted change; with [review], the PC counts it read for that review once all of it went. */
suspend fun Core.agentGitPatch(pcId: String, threadId: String, path: String, review: String?): AgentCall<app.g7link.android.ui.agents.GitPatch> =
    when (val result = agentCall { it.agentGitPatch(pcId, threadId, path, review) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.patch(result.value))
        is AgentCall.Failed -> result
    }

/** Pins the files about to be read and committed, as they are now. */
suspend fun Core.agentGitReview(pcId: String, threadId: String, paths: List<String>): AgentCall<app.g7link.android.ui.agents.GitReviewAnswer> =
    when (val result = agentCall { it.agentGitReview(pcId, threadId, paths) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.review(result.value))
        is AgentCall.Failed -> result
    }

/** Commits the files of a review read whole on this phone. */
suspend fun Core.agentGitCommit(pcId: String, threadId: String, review: String, message: String): app.g7link.android.ui.agents.GitStart =
    agentGitStart(pcId, commit = true) { it.agentGitCommit(pcId, threadId, review, message) }

/** Pushes the branch (needs this phone's switch on the PC); [remote] after the PC asked which. */
suspend fun Core.agentGitPush(pcId: String, threadId: String, remote: String?): app.g7link.android.ui.agents.GitStart =
    agentGitStart(pcId) { it.agentGitPush(pcId, threadId, remote) }

/** Refresh: fetches from the remote. */
suspend fun Core.agentGitFetch(pcId: String, threadId: String): app.g7link.android.ui.agents.GitStart =
    agentGitStart(pcId) { it.agentGitFetch(pcId, threadId) }

suspend fun Core.agentGitBranches(pcId: String, threadId: String): AgentCall<List<app.g7link.android.ui.agents.GitBranch>> =
    when (val result = agentCall { it.agentGitBranches(pcId, threadId, null) }) {
        is AgentCall.Ok -> AgentCall.Ok(result.value.branches.map(app.g7link.android.ui.agents.AgentGitFfi::branch))
        is AgentCall.Failed -> result
    }

/** Switches to a branch, one only on a remote ([track]), or a new one ([create]); never with changes from a phone. */
suspend fun Core.agentGitSwitch(pcId: String, threadId: String, branch: String, create: Boolean, track: Boolean): app.g7link.android.ui.agents.GitStart =
    agentGitStart(pcId) { it.agentGitSwitch(pcId, threadId, branch, create, track) }

/** Stop while a commit or a push runs. */
suspend fun Core.agentGitStop(pcId: String, job: String): AgentCall<app.g7link.android.ui.agents.GitJob> =
    when (val result = agentCall { it.agentGitStop(pcId, job) }) {
        is AgentCall.Ok -> {
            val stopped = app.g7link.android.ui.agents.AgentGitFfi.job(result.value)
            updateAgents(pcId) { AgentsModel.withJobRead(it, stopped) }
            AgentCall.Ok(stopped)
        }
        is AgentCall.Failed -> result
    }

/** Lines went missing between a job's updates: the job as the PC keeps it. */
internal fun Core.agentGitJobRead(pcId: String, job: String) {
    scope.launch {
        val read = agentCall { it.agentGitJob(pcId, job) } as? AgentCall.Ok ?: return@launch
        updateAgents(pcId) { AgentsModel.withJobRead(it, app.g7link.android.ui.agents.AgentGitFfi.job(read.value)) }
    }
}

/** The branch's pull request and the PC's GitHub CLI; [refresh] reads GitHub again. */
suspend fun Core.agentPrView(pcId: String, threadId: String, refresh: Boolean): AgentCall<app.g7link.android.ui.agents.PrView> =
    when (val result = agentCall { it.agentPrView(pcId, threadId, refresh) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.view(result.value))
        is AgentCall.Failed -> result
    }

/** Opens a pull request from the pushed branch (needs this phone's switch on the PC). */
suspend fun Core.agentPrCreate(pcId: String, threadId: String, title: String, body: String, base: String?, draft: Boolean): app.g7link.android.ui.agents.GitStart =
    agentGitStart(pcId) { it.agentPrCreate(pcId, threadId, title, body, base, draft) }

/** The Pull requests list: mine, review requested, or an agent folder's ([folder]). */
suspend fun Core.agentPrList(pcId: String, show: app.g7link.android.ui.agents.PrShow, folder: String?): AgentCall<app.g7link.android.ui.agents.PrList> =
    when (val result = agentCall { it.agentPrList(pcId, app.g7link.android.ui.agents.AgentGitFfi.show(show), folder, false) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.rows(result.value))
        is AgentCall.Failed -> result
    }

/** "Ask <agent> to write it": a fixed message in the thread; its answer comes back as the thread's `wrote`. */
suspend fun Core.agentAsk(pcId: String, threadId: String, purpose: app.g7link.android.ui.agents.WritePurpose): AgentCall<AgentThread> {
    val result = agentCall { it.agentAsk(pcId, threadId, app.g7link.android.ui.agents.AgentGitFfi.purpose(purpose)) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

// ---- Pull request detail and project scripts (phase 6 §X5.2, §X6.6): read freely; a run behind the folder's switch on the PC ----

/**
 * A pull request in full: the thread's branch's ([threadId]), or one the PC listed ([repo] and
 * [number]); [refresh] reads GitHub again.
 */
suspend fun Core.agentPrDetail(pcId: String, threadId: String?, repo: String?, number: Int?, refresh: Boolean): AgentCall<app.g7link.android.ui.agents.PrDetail> =
    when (val result = agentCall { it.agentPrDetail(pcId, threadId, repo, number?.takeIf { n -> n > 0 }?.toUInt(), refresh) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.detail(result.value))
        is AgentCall.Failed -> result
    }

/** One file of a pull request's diff (the PC sends a phone at most 1 MiB of it). */
suspend fun Core.agentPrDiff(pcId: String, repo: String, number: Int, path: String): AgentCall<app.g7link.android.ui.agents.GitPatch> {
    if (number <= 0) return AgentCall.Failed(AgentFailure.OTHER)
    return when (val result = agentCall { it.agentPrDiff(pcId, repo, number.toUInt(), path) }) {
        is AgentCall.Ok -> AgentCall.Ok(app.g7link.android.ui.agents.AgentGitFfi.patch(result.value))
        is AgentCall.Failed -> result
    }
}

/** "Ask <agent> to review it": one fixed message in the thread, naming the pull request by number. */
suspend fun Core.agentPrAsk(pcId: String, threadId: String, number: Int): AgentCall<AgentThread> {
    if (number <= 0) return AgentCall.Failed(AgentFailure.OTHER)
    val result = agentCall { it.agentPrAsk(pcId, threadId, number.toUInt()) }
    if (result is AgentCall.Ok) updateAgents(pcId) { AgentsModel.withThread(it, result.value) }
    return result
}

/** A thread's runs as the PC keeps them (no lines); each goes into the thread's state. */
suspend fun Core.agentScriptRuns(pcId: String, threadId: String): AgentCall<List<app.g7link.android.ui.agents.ScriptRun>> =
    when (val result = agentCall { it.agentScriptRuns(pcId, threadId) }) {
        is AgentCall.Ok -> {
            val runs = result.value.map(app.g7link.android.ui.agents.AgentGitFfi::scriptRun)
            // Newest first from the PC: kept oldest first, so the newest outlast the cap.
            updateAgents(pcId) { state -> runs.asReversed().fold(state) { acc, run -> AgentsModel.withRunRead(acc, run) } }
            AgentCall.Ok(runs)
        }
        is AgentCall.Failed -> result
    }

/** A run with its newest lines, read whole (on opening its output, or after lines went missing). */
suspend fun Core.agentScriptOutput(pcId: String, runId: String): AgentCall<app.g7link.android.ui.agents.ScriptRun> =
    when (val result = agentCall { it.agentScriptOutput(pcId, runId) }) {
        is AgentCall.Ok -> {
            val run = app.g7link.android.ui.agents.AgentGitFfi.scriptRun(result.value)
            updateAgents(pcId) { AgentsModel.withRunRead(it, run) }
            AgentCall.Ok(run)
        }
        is AgentCall.Failed -> result
    }

/**
 * Runs a folder's script in the thread, after the confirmation on this phone. The PC checks the
 * folder's "Phones can run these" itself each time; its refusal comes back with why.
 */
suspend fun Core.agentScriptRun(pcId: String, threadId: String, scriptId: String): app.g7link.android.ui.agents.ScriptStart {
    startJob?.join()
    val current = node ?: return app.g7link.android.ui.agents.ScriptStart.Refused(app.g7link.android.ui.agents.ScriptRefusal.NEEDS_PC)
    return try {
        val run = app.g7link.android.ui.agents.AgentGitFfi.scriptRun(current.agentScriptRun(pcId, threadId, scriptId))
        updateAgents(pcId) { AgentsModel.withRunRead(it, run) }
        app.g7link.android.ui.agents.ScriptStart.Started(run)
    } catch (e: G7LinkException) {
        val word = app.g7link.android.ui.agents.AgentGitFfi.refusal(e)?.reason
        app.g7link.android.ui.agents.ScriptStart.Refused(app.g7link.android.ui.agents.AgentScripts.refusal(agentFailure(e), word))
    }
}

/** Stop on a run this phone started, or on any run of a folder whose switch is on. */
suspend fun Core.agentScriptStop(pcId: String, runId: String): AgentCall<app.g7link.android.ui.agents.ScriptRun> =
    when (val result = agentCall { it.agentScriptStop(pcId, runId) }) {
        is AgentCall.Ok -> {
            val run = app.g7link.android.ui.agents.AgentGitFfi.scriptRun(result.value)
            updateAgents(pcId) { AgentsModel.withRunRead(it, run) }
            AgentCall.Ok(run)
        }
        is AgentCall.Failed -> result
    }

/**
 * A job started on the PC (kept with the thread's state as its lines come), or its refusal and
 * reason: one refused before anything ran comes back already failed, with the PC's word.
 */
private suspend fun Core.agentGitStart(
    pcId: String,
    commit: Boolean = false,
    block: suspend (G7LinkNode) -> app.g7link.core.AgentJob,
): app.g7link.android.ui.agents.GitStart {
    startJob?.join()
    val current = node ?: return app.g7link.android.ui.agents.GitStart.Refused(null, AgentFailure.OFFLINE)
    return try {
        val job = app.g7link.android.ui.agents.AgentGitFfi.job(block(current))
        updateAgents(pcId) { AgentsModel.withJobRead(it, job) }
        val error = job.error
        if (job.phase == app.g7link.android.ui.agents.JobPhase.FAILED && error != null) {
            app.g7link.android.ui.agents.GitStart.Refused(error, AgentFailure.OTHER)
        } else {
            app.g7link.android.ui.agents.GitStart.Started(job)
        }
    } catch (e: G7LinkException) {
        app.g7link.android.ui.agents.GitStart.Refused(app.g7link.android.ui.agents.AgentGitFfi.refusal(e, commit), agentFailure(e))
    }
}
