// SPDX-License-Identifier: MPL-2.0
//! Jobs: opened, run, stopped, and what they leave (§SC5.2, §SC5.3).

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::rounds::unreachable_job;
use super::wording::{notice_text, phone_name, words};
use super::{JOBS, PROGRESS_EVERY, SHUTDOWN_WAIT, Slot, Source, Work, refusal};
use crate::api::*;
use crate::host::Host;
use crate::host::notify::{GitDid, Note};
use crate::host::scm::{Lines, Reason, ScmError, Stop};
use crate::host::store::now_ms;
use crate::host::threads::{emit_item, emit_state, err, notify, random_hex};

impl Host {
    // ---- Jobs (§SC5.2) ----

    /// A new job, unless one runs in the same work tree or four run.
    pub(super) fn open_job(
        &self,
        thread_id: &str,
        kind: JobKind,
        by: Origin,
        tree: &Path,
    ) -> Result<(String, Lines, Stop), RpcError> {
        let mut jobs = self.source.lock_jobs();
        Source::sweep_jobs(&mut jobs);
        if let Some(same) = jobs.values().find(|s| s.running() && s.tree == tree) {
            let kind = serde_json::to_value(same.job.kind).ok();
            let word = kind.as_ref().and_then(Value::as_str).unwrap_or("job");
            let mut busy = refusal(ErrorCode::Busy, "git_busy");
            busy.message = format!("A {} is running in this folder.", word.replace('_', " "));
            return Err(busy);
        }
        if jobs.values().filter(|s| s.running()).count() >= MAX_JOBS_RUNNING {
            return Err(refusal(ErrorCode::Busy, JOBS));
        }
        let mut id = random_hex(GIT_JOB_LEN / 2);
        while jobs.contains_key(&id) {
            id = random_hex(GIT_JOB_LEN / 2);
        }
        let (lines, stop) = (Lines::new(), Stop::new());
        let job = Job {
            id: id.clone(),
            thread_id: thread_id.to_owned(),
            kind,
            phase: JobPhase::Running,
            started_ms: now_ms(),
            ended_ms: None,
            by,
            lines: Vec::new(),
            from: 0,
            dropped: 0,
            result: None,
            error: None,
        };
        let slot = Slot { job, lines: lines.clone(), stop: stop.clone(), tree: tree.to_owned(), ended: None };
        jobs.insert(id.clone(), slot);
        Ok((id, lines, stop))
    }

    /// Runs `work` as job `id`: its lines go out as `git.progress` at most
    /// four times a second, the last with the final phase. The job as it
    /// starts, and its task.
    pub(super) fn run_job(self: &Arc<Self>, id: String, work: Work) -> (Job, tokio::task::JoinHandle<()>) {
        let (job, lines) = {
            let jobs = self.source.lock_jobs();
            let slot = jobs.get(&id);
            (slot.map(|s| s.snapshot(0)), slot.map(|s| s.lines.clone()).unwrap_or_default())
        };
        let host = self.clone();
        let task_id = id.clone();
        let task = tokio::spawn(async move {
            let mut work = work;
            let mut tick = tokio::time::interval(PROGRESS_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tick.tick().await;
            let mut sent = 0u64;
            let outcome = loop {
                tokio::select! {
                    outcome = &mut work => break outcome,
                    _ = tick.tick() => {
                        if lines.next() > sent {
                            sent = host.job_progress(&task_id, sent);
                        }
                    }
                }
            };
            host.end_job(&task_id, outcome, sent);
        });
        let job = job.unwrap_or_else(|| unreachable_job(&id));
        (job, task)
    }

    pub(super) fn job_progress(&self, id: &str, from: u64) -> u64 {
        let (job, next) = {
            let jobs = self.source.lock_jobs();
            let Some(slot) = jobs.get(id) else { return from };
            (slot.snapshot(from), slot.lines.next())
        };
        if !job.lines.is_empty() {
            self.hub.broadcast(&Event::GitProgress(GitProgressEvent { job }));
        }
        next
    }

    pub(super) fn end_job(self: &Arc<Self>, id: &str, outcome: Result<JobResult, ScmError>, sent: u64) {
        let job = {
            let mut jobs = self.source.lock_jobs();
            let Some(slot) = jobs.get_mut(id) else { return };
            slot.ended = Some(Instant::now());
            slot.job.ended_ms = Some(now_ms());
            match outcome {
                Ok(result) => {
                    slot.job.phase = JobPhase::Done;
                    slot.job.result = Some(result);
                }
                Err(e) => {
                    slot.job.phase =
                        if e.reason == Reason::Stopped { JobPhase::Stopped } else { JobPhase::Failed };
                    let names = if e.reason == Reason::PickRemote { e.lines } else { Vec::new() };
                    slot.job.error = Some(JobError {
                        reason: e.reason.as_str().to_owned(),
                        message: words(e.reason.as_str()).to_owned(),
                        names,
                    });
                }
            }
            slot.snapshot(sent)
        };
        self.hub.broadcast(&Event::GitProgress(GitProgressEvent { job: job.clone() }));
        self.after_job(&job);
    }

    /// What a job leaves (§SC5.3): a notice when it went through, the PC's
    /// notification for a phone's commit, push or pull request, and the
    /// folder read again after every Act.
    fn after_job(self: &Arc<Self>, job: &Job) {
        let thread_id = job.thread_id.clone();
        if job.phase == JobPhase::Done {
            if let Some((text, kind)) = notice_text(job) {
                let mut reg = self.lock_reg();
                if let Some(entry) = reg.threads.get_mut(&thread_id) {
                    let item = entry.marked_notice(&text, kind);
                    if matches!(job.kind, JobKind::Commit | JobKind::PrCreate) {
                        entry.info.wrote = None;
                    }
                    emit_state(self, entry);
                    emit_item(self, &thread_id, &item);
                    if let Some(device) = phone_name(&job.by) {
                        let did = match (job.kind, job.result.as_ref()) {
                            (JobKind::Commit, Some(r)) => {
                                Some(GitDid::Committed { files: r.files.unwrap_or(0) })
                            }
                            (JobKind::Push, Some(r)) => {
                                Some(GitDid::Pushed { branch: r.branch.clone().unwrap_or_default() })
                            }
                            (JobKind::PrCreate, Some(r)) => {
                                r.pr.as_ref().map(|p| GitDid::OpenedPr { number: p.number })
                            }
                            _ => None,
                        };
                        if let Some(did) = did {
                            notify(
                                self,
                                Note::PhoneGit { thread: entry.info.clone(), device: device.to_owned(), did },
                            );
                        }
                    }
                }
            }
            if let Some(pr) = job.result.as_ref().and_then(|r| r.pr.as_ref()) {
                self.git_set_pr(&thread_id, Some(pr));
            }
        }
        if job.kind != JobKind::Worktree {
            let host = self.clone();
            tokio::spawn(async move {
                let _ = host.git_refresh(&thread_id).await;
            });
        }
    }

    pub(super) fn job_of(&self, id: &str) -> Result<Job, RpcError> {
        if !is_valid_job_id(id) {
            return Err(err(ErrorCode::NotFound, "That job isn't kept any more."));
        }
        let mut jobs = self.source.lock_jobs();
        Source::sweep_jobs(&mut jobs);
        jobs.get(id)
            .map(|s| s.snapshot(0))
            .ok_or_else(|| err(ErrorCode::NotFound, "That job isn't kept any more."))
    }

    /// `git.stop`: by the job's own device, or by G7 Link on this PC.
    pub(super) fn job_stop(&self, kind: ClientKind, p: GitJobParams) -> Result<Job, RpcError> {
        if p.by.as_ref().is_some_and(|b| !b.is_valid()) {
            return Err(err(ErrorCode::BadRequest, "Bad origin."));
        }
        let jobs = self.source.lock_jobs();
        let slot =
            jobs.get(&p.job).ok_or_else(|| err(ErrorCode::NotFound, "That job isn't kept any more."))?;
        let asker_phone = p.by.as_ref().filter(|b| b.kind == OriginKind::Phone);
        let allowed = match (kind, asker_phone) {
            (ClientKind::Link, None) => true,
            (ClientKind::Link, Some(phone)) => {
                phone.device_id.is_some()
                    && slot.job.by.kind == OriginKind::Phone
                    && phone.device_id == slot.job.by.device_id
            }
            (ClientKind::Launcher, None) => slot.job.by.kind != OriginKind::Phone,
            _ => false,
        };
        if !allowed {
            return Err(err(ErrorCode::Denied, "Only who started it, or G7 Link on this PC, can stop it."));
        }
        slot.stop.stop();
        Ok(slot.snapshot(0))
    }

    /// At shutdown: running jobs are stopped, and their kills waited for
    /// up to five seconds.
    pub(crate) async fn stop_jobs(&self) {
        for slot in self.source.lock_jobs().values().filter(|s| s.running()) {
            slot.stop.stop();
        }
        let until = Instant::now() + SHUTDOWN_WAIT;
        while self.source.running_jobs() > 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
