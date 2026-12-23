// SPDX-License-Identifier: MPL-2.0
//! What an agent asks through the bridge.

use std::sync::Arc;

use tokio::sync::oneshot;

use crate::api::*;
use crate::host::agents::{Answer, ApprovalSpec, DenyReason, QuestionReply};
use crate::host::{Host, claude};

impl Host {
    // ---- The bridge ----

    pub fn bridge_lookup(&self, token: &str) -> Option<(String, u64)> {
        self.lock_reg().bridges.get(token).cloned()
    }

    pub async fn bridge_ask(
        self: &Arc<Self>,
        thread_id: &str,
        generation: u64,
        p: BridgeAskParams,
    ) -> BridgeAskResult {
        if p.tool_name == crate::host::plan::EXIT_PLAN_TOOL {
            let mut reg = self.lock_reg();
            if let Some(entry) = reg.threads.get_mut(thread_id).filter(|e| {
                e.info.state.is_running() && e.session.as_ref().is_some_and(|s| s.generation == generation)
            }) && let Some(text) = crate::host::plan::claude_plan(&p.input)
            {
                let key =
                    if p.tool_use_id.is_empty() { format!("plan-{}", entry.next_seq) } else { p.tool_use_id };
                self.plan_done(entry, thread_id, format!("plan:{key}"), text);
            }
            return crate::host::plan::claude_exit_reply();
        }
        if p.tool_name == crate::host::questions::ASK_TOOL {
            let Some(mut spec) = crate::host::questions::claude_spec(&p.input, "") else {
                return BridgeAskResult::deny(crate::host::questions::NOT_ANSWERED);
            };
            // The tool step has the tool use id; the question item its own.
            spec.key = (!p.tool_use_id.is_empty()).then(|| format!("question:{}", p.tool_use_id));
            let (tx, rx) = oneshot::channel();
            {
                let mut reg = self.lock_reg();
                let tool_use_id = (!p.tool_use_id.is_empty()).then(|| p.tool_use_id.clone());
                self.request_question(&mut reg, thread_id, generation, spec, tx, tool_use_id);
            }
            let reply = rx.await.unwrap_or(QuestionReply::Cancelled);
            return crate::host::questions::claude_reply(&p.input, &reply);
        }
        // Asked about when it opens an app (`phone_use`), in every mode.
        if p.tool_name.starts_with(crate::host::phone_use::CLAUDE_PREFIX) {
            return BridgeAskResult::allow();
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut reg = self.lock_reg();
            let cwd = reg.threads.get(thread_id).and_then(|e| e.cwd.clone()).unwrap_or_default();
            let tool = claude::tool_spec(&p.tool_name, &p.input, &cwd);
            let key = (!p.tool_use_id.is_empty()).then(|| p.tool_use_id.clone());
            let spec = ApprovalSpec::from_tool(&tool, key.clone());
            self.request_approval(&mut reg, thread_id, generation, spec, tx, key);
        }
        let answer = rx.await.unwrap_or(Answer::Deny(DenyReason::Cancelled));
        match answer.deny_message() {
            None => BridgeAskResult::allow(),
            Some(message) => BridgeAskResult::deny(message),
        }
    }

    pub fn bridge_cancel(&self, thread_id: &str, generation: u64, tool_use_id: &str) {
        let mut reg = self.lock_reg();
        let questions: Vec<String> = reg
            .questions
            .iter()
            .filter(|(_, q)| {
                q.question.thread_id == thread_id
                    && q.generation == generation
                    && q.bridge_tool_use_id.as_deref() == Some(tool_use_id)
            })
            .map(|(t, _)| t.clone())
            .collect();
        for token in questions {
            self.resolve_question(
                &mut reg,
                &token,
                QuestionOutcome::Cancelled,
                None,
                QuestionReply::Cancelled,
                None,
            );
        }
        let tokens: Vec<String> = reg
            .approvals
            .iter()
            .filter(|(_, p)| {
                p.approval.thread_id == thread_id
                    && p.generation == generation
                    && p.bridge_tool_use_id.as_deref() == Some(tool_use_id)
            })
            .map(|(t, _)| t.clone())
            .collect();
        for token in tokens {
            self.resolve(
                &mut reg,
                &token,
                ApprovalOutcome::Cancelled,
                None,
                Answer::Deny(DenyReason::Cancelled),
                true,
            );
        }
    }

    /// The bridge went away: what it was asking can't be answered any more.
    pub fn bridge_closed(&self, thread_id: &str, generation: u64) {
        let mut reg = self.lock_reg();
        let questions: Vec<String> = reg
            .questions
            .iter()
            .filter(|(_, q)| {
                q.question.thread_id == thread_id
                    && q.generation == generation
                    && q.bridge_tool_use_id.is_some()
            })
            .map(|(t, _)| t.clone())
            .collect();
        for token in questions {
            self.resolve_question(
                &mut reg,
                &token,
                QuestionOutcome::Cancelled,
                None,
                QuestionReply::Cancelled,
                None,
            );
        }
        let tokens: Vec<String> = reg
            .approvals
            .iter()
            .filter(|(_, p)| {
                p.approval.thread_id == thread_id
                    && p.generation == generation
                    && p.bridge_tool_use_id.is_some()
            })
            .map(|(t, _)| t.clone())
            .collect();
        for token in tokens {
            self.resolve(
                &mut reg,
                &token,
                ApprovalOutcome::Cancelled,
                None,
                Answer::Deny(DenyReason::Cancelled),
                true,
            );
        }
    }
}
