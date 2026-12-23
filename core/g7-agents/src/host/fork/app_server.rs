// SPDX-License-Identifier: MPL-2.0
//! Codex's side: `thread/fork` on a fresh `app-server`.

use std::path::Path;

use serde_json::{Value, json};

use super::{CODEX_WAIT, Job, NativeMark, copy_failed, is_native_id, missing, not_found};
use crate::api::{AgentId, RpcError};
use crate::host::agents::{AgentProcess, OutLine};
use crate::host::codex;

// ---- Codex: thread/fork ----

/// One `thread/fork` exchange with a fresh `app-server` [spike S-5.2]:
/// `initialize` (with the experimental API as the adapter asks, without it
/// when refused), `initialized`, then the fork. Requests Codex sends are
/// refused; notifications (the fork's own `thread/started` among them) are
/// ignored.
#[derive(Debug)]
pub struct CodexFork {
    params: Value,
    forked: bool,
}

/// What [`CodexFork`] wants after a line.
#[derive(Debug, PartialEq)]
pub enum CodexStep {
    /// Write these lines and read on.
    Write(Vec<Value>),
    /// The copy's thread id.
    Done(String),
    Failed(RpcError),
}

pub(super) const INIT_ID: u64 = 1;
pub(super) const PLAIN_INIT_ID: u64 = 2;
pub(super) const FORK_ID: u64 = 3;

impl CodexFork {
    pub fn new(params: Value) -> Self {
        Self { params, forked: false }
    }

    /// The first line.
    pub fn start(&self) -> Value {
        codex::initialize_request_with(INIT_ID, true)
    }

    pub fn on_line(&mut self, line: &Value) -> CodexStep {
        let id = line.get("id").filter(|id| !id.is_null());
        if line.get("method").is_some() {
            return match id {
                Some(id) => CodexStep::Write(vec![
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "not supported"}}),
                ]),
                None => CodexStep::Write(Vec::new()),
            };
        }
        let error = line.get("error");
        match id.and_then(Value::as_u64) {
            Some(INIT_ID) if error.is_some() => {
                CodexStep::Write(vec![codex::initialize_request_with(PLAIN_INIT_ID, false)])
            }
            Some(INIT_ID | PLAIN_INIT_ID) if error.is_none() && !self.forked => {
                self.forked = true;
                CodexStep::Write(vec![
                    codex::initialized(),
                    codex::fork_request(FORK_ID, self.params.clone()),
                ])
            }
            Some(PLAIN_INIT_ID) if error.is_some() => CodexStep::Failed(copy_failed(AgentId::Codex)),
            Some(FORK_ID) => match error {
                Some(e) if codex::is_turn_not_found(e) => CodexStep::Failed(not_found(AgentId::Codex)),
                Some(e) => {
                    let message = e.get("message").and_then(Value::as_str).unwrap_or_default();
                    tracing::warn!("Codex refused a fork: {}", crate::api::cut(message, 200));
                    CodexStep::Failed(copy_failed(AgentId::Codex))
                }
                None => match line.pointer("/result/thread/id").and_then(Value::as_str) {
                    Some(id) if is_native_id(AgentId::Codex, id) => CodexStep::Done(id.to_owned()),
                    _ => CodexStep::Failed(copy_failed(AgentId::Codex)),
                },
            },
            _ => CodexStep::Write(Vec::new()),
        }
    }
}

pub(super) async fn codex_fork(bin: &Path, job: &Job) -> Result<String, RpcError> {
    let cwd = job.cwd.to_string_lossy();
    let last = job.hint.mark.as_ref().map(NativeMark::as_str);
    let mut fork = CodexFork::new(codex::fork_params(&job.hint.from, last, &cwd, job.mode));
    let (mut process, mut lines) = AgentProcess::spawn(bin, &["app-server".to_owned()], &job.cwd, &job.env)
        .map_err(|e| {
        tracing::warn!("couldn't start Codex to fork: {}", e.kind());
        missing(AgentId::Codex)
    })?;
    let exchange = async {
        if !process.write_line(&fork.start().to_string()).await {
            return Err(copy_failed(AgentId::Codex));
        }
        while let Some(line) = lines.recv().await {
            let OutLine::Line(bytes) = line else { break };
            let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { continue };
            match fork.on_line(&value) {
                CodexStep::Write(out) => {
                    for line in out {
                        if !process.write_line(&line.to_string()).await {
                            return Err(copy_failed(AgentId::Codex));
                        }
                    }
                }
                CodexStep::Done(id) => return Ok(id),
                CodexStep::Failed(e) => return Err(e),
            }
        }
        Err(copy_failed(AgentId::Codex))
    };
    let result =
        tokio::time::timeout(CODEX_WAIT, exchange).await.unwrap_or_else(|_| Err(copy_failed(AgentId::Codex)));
    let _ = process.finish().await;
    result
}
