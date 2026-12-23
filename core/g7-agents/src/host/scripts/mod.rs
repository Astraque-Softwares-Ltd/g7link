// SPDX-License-Identifier: MPL-2.0
//! Project scripts in the host (phase 6, §X3): a folder's own commands, typed
//! in G7 Link and kept in `folders.json` (never read from the folder itself),
//! run when a person asks from a thread. One run of a script per place at a
//! time, four running in a thread and eight in the host; each keeps its
//! newest output in memory and nothing is stored.
//!
//! Who may ask is checked here on every request (§X3.4), the folder's
//! "Phones can run these" switch read each time. Nothing starts a run but a
//! person's `script.run`: no timer, turn, agent, queued message or bridge.
//! The process itself is `spawn`'s.

mod rules;
pub mod spawn;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::api::*;
use crate::host::Host;
use crate::host::notify::Note;
use crate::host::scm::{Lines, Stop, clean};
use crate::host::store::now_ms;
use crate::host::threads::{emit_state, err, notify, random_hex};
use rules::{phone_of, refusal, refused};
use spawn::Ended;

pub use rules::{Bad, Refused, Want, command_ok, loaded, may, name_ok, wanted};

/// The methods that are this module's.
pub const METHODS: [&str; 4] =
    [method::SCRIPT_RUN, method::SCRIPT_STOP, method::SCRIPT_RUNS, method::SCRIPT_OUTPUT];

/// Refusal words (`data.reason`).
pub const NO_SCRIPT: &str = "no_script";
pub const SCRIPT_RUNNING: &str = "script_running";
pub const RUNS: &str = "runs";
pub const FOLDER_MISSING: &str = "folder_missing";
pub const PHONE_SCRIPTS_OFF: &str = "phone_scripts_off";

/// Lines in one second past which the rest of that second is only counted.
pub const FLOOD_LINES: u32 = 5_000;
const FLOOD_WINDOW: Duration = Duration::from_secs(1);
const PROGRESS_EVERY: Duration = Duration::from_millis(1000 / JOB_EVENTS_PER_SECOND as u64);
const KEPT: Duration = Duration::from_millis(RUN_KEPT_MS);
const STOP_GRACE: Duration = Duration::from_millis(RUN_STOP_GRACE_MS);
/// At shutdown every run's `KILL` is sent by then, and the runs are waited
/// for until [`SHUTDOWN_WAIT`].
const SHUTDOWN_KILL: Duration = Duration::from_secs(4);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

const NO_RUN: &str = "That run isn't kept any more.";
const PHONE_OFF: &str = "This folder's scripts can't be run from a phone.";
const READ_ONLY: &str = "This thread can be read, not continued.";
const SPAWN_FAILED: &str = "The shell couldn't be started.";
const SIGNALLED: &str = "A signal ended it.";

// ---- Runs ----

struct Slot {
    /// Without its lines: those are in `lines`.
    run: ScriptRun,
    /// Its output; lines dropped in a flood are counted there too.
    lines: Lines,
    stop: Stop,
    /// Where it runs: one run of a script each.
    cwd: PathBuf,
    ended: Option<Instant>,
}

impl Slot {
    fn running(&self) -> bool {
        self.run.phase == RunPhase::Running
    }

    fn kept_at(&self, now: Instant) -> bool {
        self.ended.is_none_or(|at| now.saturating_duration_since(at) < KEPT)
    }

    fn dropped(&self) -> u32 {
        self.lines.dropped()
    }

    /// The run with its kept lines numbered `from` and later.
    fn snapshot(&self, from: u64) -> ScriptRun {
        let (lines, next) = self.lines.since(from);
        let first = next.saturating_sub(lines.len() as u64);
        ScriptRun { lines, from: first, dropped: self.dropped(), ..self.run.clone() }
    }

    /// [`Slot::snapshot`] with only its newest lines within an event's bounds.
    fn event(&self, from: u64) -> ScriptRun {
        let (mut lines, next) = self.lines.since(from);
        let (mut count, mut bytes) = (0usize, 0usize);
        let keep = lines
            .iter()
            .rev()
            .take_while(|line| {
                count += 1;
                bytes += line.len();
                count <= MAX_RUN_EVENT_LINES && bytes <= MAX_RUN_EVENT_BYTES
            })
            .count();
        lines.drain(..lines.len() - keep);
        let first = next.saturating_sub(lines.len() as u64);
        ScriptRun { lines, from: first, dropped: self.dropped(), ..self.run.clone() }
    }

    /// The run without its lines.
    fn bare(&self) -> ScriptRun {
        ScriptRun { lines: Vec::new(), from: self.lines.next(), dropped: self.dropped(), ..self.run.clone() }
    }

    fn end(&mut self, phase: RunPhase, exit: Option<i32>, error: Option<RunError>) {
        self.ended = Some(Instant::now());
        self.run.ended_ms = Some(now_ms());
        self.run.phase = phase;
        self.run.exit = exit;
        self.run.error = error;
    }
}

/// The host's runs.
#[derive(Default)]
pub struct Scripts {
    runs: Mutex<HashMap<String, Slot>>,
    /// Set at shutdown: every stop's `KILL` is sent by then.
    hurry: Arc<Mutex<Option<Instant>>>,
}

impl std::fmt::Debug for Scripts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scripts").field("runs", &self.lock().len()).finish_non_exhaustive()
    }
}

impl Scripts {
    /// Taken after the registry's lock, never before it.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs running now.
    pub fn running(&self) -> usize {
        self.lock().values().filter(|s| s.running()).count()
    }

    /// `ThreadInfo.runs` of a thread: running ones, then ended ones still
    /// kept, newest first in each; at most [`MAX_RUN_BRIEFS`].
    pub(crate) fn briefs(&self, thread_id: &str) -> Vec<RunBrief> {
        let now = Instant::now();
        let runs = self.lock();
        let mut mine: Vec<&Slot> =
            runs.values().filter(|s| s.run.thread_id == thread_id && s.kept_at(now)).collect();
        mine.sort_by(|a, b| {
            b.running()
                .cmp(&a.running())
                .then(b.run.started_ms.cmp(&a.run.started_ms))
                .then_with(|| b.run.id.cmp(&a.run.id))
        });
        mine.into_iter().take(MAX_RUN_BRIEFS).map(|s| s.run.brief()).collect()
    }

    /// Stops the running runs `which` picks. Whether there was one.
    fn stop_where(&self, which: impl Fn(&ScriptRun) -> bool) -> bool {
        let mut any = false;
        for slot in self.lock().values().filter(|s| s.running() && which(&s.run)) {
            slot.stop.stop();
            any = true;
        }
        any
    }

    /// A thread is deleted: its runs stop.
    pub(crate) fn stop_thread(&self, thread_id: &str) -> bool {
        self.stop_where(|run| run.thread_id == thread_id)
    }

    /// A folder is removed: its runs stop.
    pub(crate) fn stop_folder(&self, folder_id: &str) -> bool {
        self.stop_where(|run| run.folder_id == folder_id)
    }

    /// Ended runs past [`RUN_KEPT_MS`] at `now`, and the oldest past
    /// [`MAX_RUNS_KEPT`], are forgotten. The threads whose runs changed.
    fn sweep(runs: &mut HashMap<String, Slot>, now: Instant) -> HashSet<String> {
        let mut changed = HashSet::new();
        runs.retain(|_, slot| {
            let kept = slot.kept_at(now);
            if !kept {
                changed.insert(slot.run.thread_id.clone());
            }
            kept
        });
        let mut ended: Vec<(Instant, String)> =
            runs.iter().filter_map(|(id, s)| Some((s.ended?, id.clone()))).collect();
        if ended.len() > MAX_RUNS_KEPT {
            ended.sort();
            let excess = ended.len() - MAX_RUNS_KEPT;
            for (_, id) in ended.into_iter().take(excess) {
                if let Some(slot) = runs.remove(&id) {
                    changed.insert(slot.run.thread_id);
                }
            }
        }
        changed
    }

    /// How long a stop waits before `KILL`: [`RUN_STOP_GRACE_MS`], less at shutdown.
    fn grace(hurry: &Mutex<Option<Instant>>) -> Duration {
        match *hurry.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(by) => STOP_GRACE.min(by.saturating_duration_since(Instant::now())),
            None => STOP_GRACE,
        }
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params).map_err(|e| err(ErrorCode::BadRequest, e.to_string()))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| err(ErrorCode::Internal, e.to_string()))
}

fn no_run() -> RpcError {
    err(ErrorCode::NotFound, NO_RUN)
}

impl Host {
    /// One of [`METHODS`], for a connection of `kind`: who it is is checked first.
    pub(crate) async fn script_call(
        self: &Arc<Self>,
        kind: ClientKind,
        method_name: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        match method_name {
            method::SCRIPT_RUN => {
                may(kind, false, Want::Run, true, true).map_err(refused)?;
                let p: ScriptRunParams = parse(params)?;
                to_value(&ScriptRunResult { run: self.script_run(kind, p).await? })
            }
            method::SCRIPT_STOP => {
                may(kind, false, Want::Stop, true, true).map_err(refused)?;
                let p: ScriptStopParams = parse(params)?;
                to_value(&ScriptRunResult { run: self.script_stop(kind, &p)? })
            }
            method::SCRIPT_RUNS => {
                may(kind, false, Want::Read, true, true).map_err(refused)?;
                let p: ScriptRunsParams = parse(params)?;
                to_value(&ScriptRunsResult { runs: self.script_runs(&p.thread_id)? })
            }
            method::SCRIPT_OUTPUT => {
                may(kind, false, Want::Read, true, true).map_err(refused)?;
                let p: ScriptOutputParams = parse(params)?;
                to_value(&ScriptRunResult { run: self.script_output(&p)? })
            }
            _ => Err(err(ErrorCode::BadRequest, UNKNOWN_METHOD)),
        }
    }

    /// `script.run`: a person's request only. The run as it starts, or
    /// `failed` when its shell couldn't be started.
    async fn script_run(
        self: &Arc<Self>,
        kind: ClientKind,
        p: ScriptRunParams,
    ) -> Result<ScriptRun, RpcError> {
        let phone = phone_of(p.by.as_ref())?;
        may(kind, phone, Want::Run, true, false).map_err(refused)?;
        if !is_valid_thread_id(&p.thread_id) || !is_valid_script_id(&p.script_id) {
            return Err(err(ErrorCode::BadRequest, "Bad id."));
        }
        let by = p.by.clone().unwrap_or_else(Origin::launcher);
        let (id, command, cwd, stop, lines, thread) = {
            let reg = self.lock_reg();
            let entry =
                reg.threads.get(&p.thread_id).ok_or_else(|| err(ErrorCode::NotFound, "No such thread."))?;
            if entry.info.readonly.is_some() {
                return Err(err(ErrorCode::Denied, READ_ONLY));
            }
            let missing = || refusal(ErrorCode::Unavailable, FOLDER_MISSING, "This folder is missing.");
            let folder = reg.folders.iter().find(|f| f.id == entry.info.folder_id).ok_or_else(missing)?;
            may(kind, phone, Want::Run, folder.phone_scripts, false).map_err(refused)?;
            let script = folder.scripts.iter().find(|s| s.id == p.script_id).ok_or_else(|| {
                refusal(ErrorCode::NotFound, NO_SCRIPT, "That script isn't in this folder's list any more.")
            })?;
            let cwd = if entry.info.worktree.is_some() {
                entry.worktree_dir.clone()
            } else {
                Some(PathBuf::from(&folder.path))
            };
            let cwd = cwd.filter(|dir| dir.is_dir()).ok_or_else(missing)?;
            let mut runs = self.scripts.lock();
            if let Some(same) =
                runs.values().find(|s| s.running() && s.run.script_id == script.id && s.cwd == cwd)
            {
                let mut busy = refusal(
                    ErrorCode::Busy,
                    SCRIPT_RUNNING,
                    &format!("\u{201c}{}\u{201d} is already running here.", script.name),
                );
                busy.data = Some(json!({ "reason": SCRIPT_RUNNING, "run": same.run.id }));
                return Err(busy);
            }
            let here = runs.values().filter(|s| s.running() && s.run.thread_id == p.thread_id).count();
            let all = runs.values().filter(|s| s.running()).count();
            if here >= MAX_RUNS_THREAD || all >= MAX_RUNS_HOST {
                return Err(refusal(ErrorCode::Limit, RUNS, "Too many scripts are running. Stop one first."));
            }
            let mut id = random_hex(RUN_ID_LEN / 2);
            while runs.contains_key(&id) {
                id = random_hex(RUN_ID_LEN / 2);
            }
            let (stop, lines) = (Stop::new(), Lines::with_caps(MAX_RUN_LINES, MAX_RUN_BYTES));
            let run = ScriptRun {
                id: id.clone(),
                thread_id: p.thread_id.clone(),
                folder_id: folder.id.clone(),
                script_id: script.id.clone(),
                name: script.name.clone(),
                command: script.command.clone(),
                phase: RunPhase::Running,
                exit: None,
                started_ms: now_ms(),
                ended_ms: None,
                by: by.clone(),
                lines: Vec::new(),
                from: 0,
                dropped: 0,
                error: None,
            };
            let slot = Slot { run, lines: lines.clone(), stop: stop.clone(), cwd: cwd.clone(), ended: None };
            runs.insert(id.clone(), slot);
            (id, script.command.clone(), cwd, stop, lines, entry.info.clone())
        };
        let shell = spawn::shell(&self.config.env);
        let started = spawn::start(&shell, &command, &cwd, &self.config.env).await;
        let running = match started {
            Ok(running) => {
                if let Some(pid) = running.pid() {
                    self.ports_run_started(&thread.id, &id, pid);
                }
                Some(running)
            }
            Err(e) => {
                self.run_not_started(&id, &e);
                None
            }
        };
        // Its start is told before its task can tell its end.
        let run = self.scripts.lock().get(&id).map(|s| s.event(0)).ok_or_else(no_run)?;
        self.runs_changed(&thread.id);
        self.hub.broadcast(&Event::ScriptProgress(ScriptProgressEvent { run: run.clone() }));
        if let Some(running) = running {
            self.watch_run(id.clone(), running, stop, lines);
        }
        if phone && let Some(device) = by.device_name.clone().or(by.device_id.clone()) {
            notify(self, Note::PhoneScript { thread, device, script: run.name.clone() });
        }
        Ok(ScriptRun { lines: Vec::new(), ..run })
    }

    /// The run's task: its output kept, cleaned, as it arrives; its new
    /// lines sent at most [`JOB_EVENTS_PER_SECOND`] a second; its end.
    fn watch_run(self: &Arc<Self>, id: String, running: spawn::Running, stop: Stop, lines: Lines) {
        let host = Arc::downgrade(self);
        let hurry = self.scripts.hurry.clone();
        let home = crate::host::env::lookup(&self.config.env, "HOME")
            .and_then(|h| h.to_str())
            .filter(|h| h.starts_with('/'))
            .map(str::to_owned);
        tokio::spawn(async move {
            let kept = lines.clone();
            let mut window = (Instant::now(), 0u32);
            let sink = move |raw: Vec<u8>| {
                let now = Instant::now();
                if now.saturating_duration_since(window.0) >= FLOOD_WINDOW {
                    window = (now, 0);
                }
                window.1 = window.1.saturating_add(1);
                if window.1 > FLOOD_LINES {
                    kept.count_dropped(1);
                    return;
                }
                kept.push(&clean::line(&raw, home.as_deref()));
            };
            let finish = running.finish(&stop, || Scripts::grace(&hurry), sink);
            let mut finish = std::pin::pin!(finish);
            let mut tick = tokio::time::interval(PROGRESS_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tick.tick().await;
            let mut sent = 0u64;
            let ended = loop {
                tokio::select! {
                    ended = &mut finish => break ended,
                    _ = tick.tick() => {
                        if lines.next() > sent && let Some(host) = host.upgrade() {
                            sent = host.run_progress(&id, sent);
                        }
                    }
                }
            };
            if let Some(host) = host.upgrade() {
                host.end_run(&id, ended, sent);
            }
        });
    }

    /// Sends the run's lines numbered `from` and later; the number after them.
    fn run_progress(&self, id: &str, from: u64) -> u64 {
        let (run, next) = {
            let runs = self.scripts.lock();
            let Some(slot) = runs.get(id) else { return from };
            (slot.event(from), slot.lines.next())
        };
        if !run.lines.is_empty() {
            self.hub.broadcast(&Event::ScriptProgress(ScriptProgressEvent { run }));
        }
        next
    }

    fn end_run(&self, id: &str, ended: Ended, sent: u64) {
        let (run, swept) = {
            let mut runs = self.scripts.lock();
            let Some(slot) = runs.get_mut(id) else { return };
            match ended {
                Ended::Exit(0) => slot.end(RunPhase::Done, Some(0), None),
                Ended::Exit(code) => slot.end(RunPhase::Failed, Some(code), None),
                Ended::Signal => slot.end(
                    RunPhase::Failed,
                    None,
                    Some(RunError { reason: "signal".into(), message: SIGNALLED.into() }),
                ),
                Ended::Stopped => slot.end(RunPhase::Stopped, None, None),
            }
            let run = slot.event(sent);
            (run, Scripts::sweep(&mut runs, Instant::now()))
        };
        self.ports_run_ended(&run.thread_id, id);
        self.runs_changed(&run.thread_id);
        for thread in swept.iter().filter(|t| **t != run.thread_id) {
            self.runs_changed(thread);
        }
        // Last: a client that hears the end finds the thread already says so.
        self.hub.broadcast(&Event::ScriptProgress(ScriptProgressEvent { run }));
    }

    /// The shell couldn't be started: the run is still kept, `failed`, with
    /// one line saying so.
    fn run_not_started(&self, id: &str, e: &std::io::Error) {
        let mut runs = self.scripts.lock();
        let Some(slot) = runs.get_mut(id) else { return };
        slot.lines.push(&clean_cut(&format!("{SPAWN_FAILED} {e}"), MAX_ERROR_MESSAGE).0);
        slot.end(
            RunPhase::Failed,
            None,
            Some(RunError { reason: "spawn".into(), message: SPAWN_FAILED.into() }),
        );
    }

    /// `script.stop`: by a PC client, or by the phone that started it, or
    /// any phone while its folder's switch is on. A run that ended already is
    /// answered as it is.
    fn script_stop(&self, kind: ClientKind, p: &ScriptStopParams) -> Result<ScriptRun, RpcError> {
        let phone = phone_of(p.by.as_ref())?;
        may(kind, phone, Want::Stop, true, true).map_err(refused)?;
        if !is_valid_run_id(&p.run) {
            return Err(no_run());
        }
        let reg = self.lock_reg();
        let runs = self.scripts.lock();
        let slot = runs.get(&p.run).filter(|s| s.kept_at(Instant::now())).ok_or_else(no_run)?;
        let switch = reg.folders.iter().any(|f| f.id == slot.run.folder_id && f.phone_scripts);
        let started_here = phone
            && slot.run.by.kind == OriginKind::Phone
            && slot.run.by.device_id.is_some()
            && slot.run.by.device_id == p.by.as_ref().and_then(|b| b.device_id.clone());
        may(kind, phone, Want::Stop, switch, started_here).map_err(refused)?;
        slot.stop.stop();
        Ok(slot.bare())
    }

    /// `script.runs`: a thread's runs still kept, newest first, without lines.
    fn script_runs(&self, thread_id: &str) -> Result<Vec<ScriptRun>, RpcError> {
        let reg = self.lock_reg();
        if !is_valid_thread_id(thread_id) || !reg.threads.contains_key(thread_id) {
            return Err(err(ErrorCode::NotFound, "No such thread."));
        }
        let now = Instant::now();
        let runs = self.scripts.lock();
        let mut list: Vec<ScriptRun> = runs
            .values()
            .filter(|s| s.run.thread_id == thread_id && s.kept_at(now))
            .map(Slot::bare)
            .collect();
        list.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then_with(|| b.id.cmp(&a.id)));
        Ok(list)
    }

    /// `script.output`: the run with its kept lines numbered `from` and later.
    fn script_output(&self, p: &ScriptOutputParams) -> Result<ScriptRun, RpcError> {
        if !is_valid_run_id(&p.run) {
            return Err(no_run());
        }
        let runs = self.scripts.lock();
        let slot = runs.get(&p.run).filter(|s| s.kept_at(Instant::now())).ok_or_else(no_run)?;
        Ok(slot.snapshot(p.from.unwrap_or(0)))
    }

    /// The thread's `runs` brought up to date: `thread.state` when they changed.
    pub(crate) fn runs_changed(&self, thread_id: &str) {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let briefs = self.scripts.briefs(thread_id);
        if entry.info.runs != briefs {
            entry.info.runs = briefs;
            emit_state(self, entry);
        }
    }

    /// Every few seconds: ended runs past their time are forgotten.
    pub(crate) fn scripts_tick(&self) {
        let swept = Scripts::sweep(&mut self.scripts.lock(), Instant::now());
        for thread in swept {
            self.runs_changed(&thread);
        }
    }

    /// At shutdown, before the threads: every run is stopped, `KILL`ed
    /// within four seconds, and waited for up to five in all.
    pub(crate) async fn stop_runs(&self) {
        *self.scripts.hurry.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Instant::now() + SHUTDOWN_KILL);
        self.scripts.stop_where(|_| true);
        let until = Instant::now() + SHUTDOWN_WAIT;
        while self.scripts.running() > 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(test)]
mod tests;
