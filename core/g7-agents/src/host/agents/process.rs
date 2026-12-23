// SPDX-License-Identifier: MPL-2.0
//! One agent process, and the driver that speaks its protocol.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

use super::{
    AgentEvent, Answer, ApprovalSpec, DenyReason, EXIT_GRACE, EventTx, QuestionReply, QuestionSpec,
    STDERR_TAIL, SessionCmd, Step, TERM_GRACE,
};
use crate::api;
use crate::host::caller;
use crate::lines::{self, LineRead};

// ---- One agent process ----

/// What the stdout reader passes on.
#[derive(Debug)]
pub enum OutLine {
    Line(Vec<u8>),
    TooLong,
}

/// A running agent process: its own process group, stdin piped, stdout read
/// line by line on a task, stderr's tail kept for debug logs.
#[derive(Debug)]
pub struct AgentProcess {
    pub child: Child,
    pub stdin: Option<ChildStdin>,
    stderr_tail: Option<tokio::task::JoinHandle<String>>,
    /// What it starts can't connect to this host as G7 Link.
    _known: caller::Agent,
}

impl AgentProcess {
    /// Starts the process; stdout lines arrive on the returned receiver.
    pub fn spawn(
        bin: &Path,
        args: &[String],
        cwd: &Path,
        child_env: &[(OsString, OsString)],
    ) -> std::io::Result<(Self, mpsc::Receiver<OutLine>)> {
        let mut child = Command::new(bin)
            .args(args)
            .env_clear()
            .envs(child_env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        let known = caller::Agent::started(child.id());
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| std::io::Error::other("no stdout"))?;
        let stderr = child.stderr.take();
        let (tx, rx) = mpsc::channel(256);
        tokio::spawn(async move {
            let mut reader = BufReader::with_capacity(64 * 1024, stdout);
            let mut buf = Vec::new();
            loop {
                match lines::read_line(&mut reader, &mut buf, api::MAX_AGENT_LINE).await {
                    Ok(LineRead::Line) => {
                        if tx.send(OutLine::Line(std::mem::take(&mut buf))).await.is_err() {
                            break;
                        }
                    }
                    Ok(LineRead::TooLong) => {
                        let _ = tx.send(OutLine::TooLong).await;
                        break;
                    }
                    Ok(LineRead::Eof) | Err(_) => break,
                }
            }
        });
        let stderr_tail = stderr.map(|stderr| tokio::spawn(read_tail(stderr)));
        Ok((Self { child, stdin, stderr_tail, _known: known }, rx))
    }

    /// Writes one line to stdin. `false` when stdin is closed or broken.
    pub async fn write_line(&mut self, line: &str) -> bool {
        let Some(stdin) = self.stdin.as_mut() else { return false };
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
            self.stdin = None;
            return false;
        }
        true
    }

    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Signals the process group while the child is not yet reaped (so its
    /// pid can't have been reused).
    pub fn signal_group(&self, kill: bool) {
        let Some(pid) = self.child.id().and_then(|id| i32::try_from(id).ok()) else { return };
        let Some(pid) = rustix::process::Pid::from_raw(pid) else { return };
        let signal = if kill { rustix::process::Signal::KILL } else { rustix::process::Signal::TERM };
        let _ = rustix::process::kill_process_group(pid, signal);
    }

    /// Waits for the process to exit after stdin closed: [`EXIT_GRACE`], then
    /// SIGTERM, then SIGKILL after [`TERM_GRACE`]. Returns the exit code.
    pub async fn finish(mut self) -> Option<i32> {
        self.close_stdin();
        let status = match tokio::time::timeout(EXIT_GRACE, self.child.wait()).await {
            Ok(status) => status.ok(),
            Err(_) => {
                self.signal_group(false);
                match tokio::time::timeout(TERM_GRACE, self.child.wait()).await {
                    Ok(status) => status.ok(),
                    Err(_) => {
                        self.signal_group(true);
                        self.child.wait().await.ok()
                    }
                }
            }
        };
        // A program it left running (a dev server it was asked for) stays.
        if let Some(tail) = self.stderr_tail.take()
            && let Ok(Ok(tail)) = tokio::time::timeout(Duration::from_millis(500), tail).await
            && !tail.is_empty()
            && !status.is_some_and(|s| s.success())
        {
            tracing::debug!(stderr = %tail, "agent process stderr");
        }
        status.and_then(|s| s.code())
    }
}

/// The last [`STDERR_TAIL`] bytes of `stderr`, read to its end whatever is in
/// it: an agent whose errors nobody reads would stop.
pub(super) async fn read_tail(mut stderr: impl AsyncRead + Unpin) -> String {
    let mut tail = Vec::new();
    let mut chunk = vec![0; STDERR_TAIL];
    loop {
        match stderr.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => tail.extend_from_slice(&chunk[..read]),
        }
        let extra = tail.len().saturating_sub(STDERR_TAIL);
        tail.drain(..extra);
    }
    api::tail(&String::from_utf8_lossy(&tail), STDERR_TAIL).to_owned()
}

/// What a driver wants done after it handled something.
#[derive(Debug, Default)]
pub struct Output {
    /// Lines to write to the agent's stdin, in order.
    pub stdin: Vec<String>,
    pub steps: Vec<Step>,
    /// Approvals to ask the user for, keyed by the agent's request id.
    pub approvals: Vec<(Value, ApprovalSpec)>,
    /// Questions to ask the user, keyed by the agent's request id.
    pub questions: Vec<(Value, QuestionSpec)>,
    /// Close stdin after writing.
    pub close: bool,
}

/// One agent's protocol, driven by [`run_session`].
pub trait Driver: Send + 'static {
    /// The first lines, written right after the process starts.
    fn start(&mut self, out: &mut Output);
    /// One parsed stdout line.
    fn on_line(&mut self, line: Value, out: &mut Output);
    /// A follow-up or an interrupt (never `Close`/`Kill`).
    fn on_cmd(&mut self, cmd: SessionCmd, out: &mut Output);
    /// The user's answer to an approval this driver asked for.
    fn on_answer(&mut self, _id: Value, _answer: Answer, _out: &mut Output) {}
    /// How a question this driver asked ended.
    fn on_question_reply(&mut self, _id: Value, _reply: QuestionReply, _out: &mut Output) {}
    /// The agent wrote a line over [`api::MAX_AGENT_LINE`]; the process is stopped.
    fn on_too_long(&mut self) -> Vec<Step>;
    /// The process exited; ends a turn that was still running.
    fn on_exit(&mut self, code: Option<i32>) -> Vec<Step>;
}

/// Runs one agent process to its end: feeds its stdout to `driver`, passes
/// the registry's commands on, and reports steps, approvals and the exit.
pub async fn run_session<D: Driver>(
    mut process: AgentProcess,
    mut lines: mpsc::Receiver<OutLine>,
    mut driver: D,
    thread_id: String,
    generation: u64,
    mut cmds: mpsc::UnboundedReceiver<SessionCmd>,
    events: EventTx,
) {
    let (answers_tx, mut answers) = mpsc::unbounded_channel::<(Value, Reply)>();
    let emit = |event: AgentEvent| {
        let _ = events.send((thread_id.clone(), generation, event));
    };
    let mut out = Output::default();
    driver.start(&mut out);
    apply(&mut process, &mut out, &emit, &answers_tx).await;
    let mut kill_at: Option<tokio::time::Instant> = None;
    let mut cmds_open = true;
    loop {
        tokio::select! {
            line = lines.recv() => match line {
                Some(OutLine::Line(bytes)) => {
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { continue };
                    driver.on_line(value, &mut out);
                    apply(&mut process, &mut out, &emit, &answers_tx).await;
                }
                Some(OutLine::TooLong) => {
                    for step in driver.on_too_long() {
                        emit(AgentEvent::Step(step));
                    }
                    process.close_stdin();
                    process.signal_group(false);
                    kill_at = Some(tokio::time::Instant::now() + TERM_GRACE);
                }
                None => break,
            },
            cmd = cmds.recv(), if cmds_open => match cmd {
                None => {
                    cmds_open = false;
                    process.close_stdin();
                }
                Some(SessionCmd::Close) => process.close_stdin(),
                Some(SessionCmd::Kill) => {
                    process.close_stdin();
                    process.signal_group(false);
                    kill_at.get_or_insert(tokio::time::Instant::now() + TERM_GRACE);
                }
                Some(cmd) => {
                    driver.on_cmd(cmd, &mut out);
                    apply(&mut process, &mut out, &emit, &answers_tx).await;
                }
            },
            Some((id, reply)) = answers.recv() => {
                match reply {
                    Reply::Approval(answer) => driver.on_answer(id, answer, &mut out),
                    Reply::Question(reply) => driver.on_question_reply(id, reply, &mut out),
                }
                apply(&mut process, &mut out, &emit, &answers_tx).await;
            }
            () = sleep_until(kill_at), if kill_at.is_some() => {
                process.signal_group(true);
                kill_at = None;
            }
        }
    }
    let code = process.finish().await;
    for step in driver.on_exit(code) {
        emit(AgentEvent::Step(step));
    }
    emit(AgentEvent::Exited { code });
}

async fn sleep_until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The user's answer to something a driver asked, on its way back.
enum Reply {
    Approval(Answer),
    Question(QuestionReply),
}

async fn apply(
    process: &mut AgentProcess,
    out: &mut Output,
    emit: &impl Fn(AgentEvent),
    answers: &mpsc::UnboundedSender<(Value, Reply)>,
) {
    for line in out.stdin.drain(..) {
        if !process.write_line(&line).await {
            break;
        }
    }
    for step in out.steps.drain(..) {
        emit(AgentEvent::Step(step));
    }
    for (id, spec) in out.approvals.drain(..) {
        let (tx, rx) = oneshot::channel();
        emit(AgentEvent::Approval { spec: Box::new(spec), reply: tx });
        let answers = answers.clone();
        tokio::spawn(async move {
            let answer = rx.await.unwrap_or(Answer::Deny(DenyReason::Cancelled));
            let _ = answers.send((id, Reply::Approval(answer)));
        });
    }
    for (id, spec) in out.questions.drain(..) {
        let (tx, rx) = oneshot::channel();
        emit(AgentEvent::Question { spec, reply: tx });
        let answers = answers.clone();
        tokio::spawn(async move {
            let reply = rx.await.unwrap_or(QuestionReply::Cancelled);
            let _ = answers.send((id, Reply::Question(reply)));
        });
    }
    if std::mem::take(&mut out.close) {
        process.close_stdin();
    }
}
