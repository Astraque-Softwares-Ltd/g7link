// SPDX-License-Identifier: MPL-2.0
//! What an agent's process reports, applied to its thread.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::entry::tool_item;
use super::{Entry, Registry, STEP_EVERY, Stream, emit_item, emit_state};
use crate::api::*;
use crate::host::Host;
use crate::host::agents::{AgentEvent, Answer, DenyReason, QuestionReply, Step, TurnEnd, code};
use crate::host::store::now_ms;

impl Host {
    // ---- Agent events ----

    pub fn on_agent_event(self: &Arc<Self>, thread_id: &str, generation: u64, event: AgentEvent) {
        let mut reg = self.lock_reg();
        let current = reg
            .threads
            .get(thread_id)
            .is_some_and(|e| e.session.as_ref().is_some_and(|s| s.generation == generation));
        match event {
            AgentEvent::Exited { code } => {
                if !current {
                    // A process let go when idle, or replaced: what it listened on goes.
                    if let Some(entry) = reg.threads.get_mut(thread_id) {
                        self.ports_ended(entry, generation);
                    }
                    return;
                }
                let Some(entry) = reg.threads.get_mut(thread_id) else { return };
                entry.process_ended_ms = now_ms();
                let token = entry.session.take().and_then(|s| s.bridge_token);
                let interrupted = entry.turn.interrupt_requested;
                let running = entry.info.state.is_running();
                // What its processes listened on goes with them; a script run's stays.
                let had_ports = self.ports_drop(entry, &crate::host::ports::Owner::Agent(generation));
                if had_ports && !running {
                    self.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
                }
                if let Some(token) = token {
                    reg.bridges.remove(&token);
                }
                if running {
                    let end = if interrupted {
                        TurnEnd::interrupted()
                    } else {
                        let text = code.map_or_else(|| "exit signal".to_owned(), |c| format!("exit {c}"));
                        TurnEnd::failed(code::AGENT_EXITED, text)
                    };
                    self.finish_turn(&mut reg, thread_id, end);
                }
            }
            AgentEvent::Approval { reply, .. } if !current => {
                let _ = reply.send(Answer::Deny(DenyReason::Cancelled));
            }
            AgentEvent::Question { reply, .. } if !current => {
                let _ = reply.send(QuestionReply::Cancelled);
            }
            _ if !current => {}
            AgentEvent::Approval { spec, reply } => {
                self.request_approval(&mut reg, thread_id, generation, *spec, reply, None);
            }
            AgentEvent::Question { spec, reply } => {
                self.request_question(&mut reg, thread_id, generation, spec, reply, None);
            }
            AgentEvent::Step(step) => self.apply_step(&mut reg, thread_id, step),
        }
    }

    pub(super) fn apply_step(self: &Arc<Self>, reg: &mut Registry, thread_id: &str, step: Step) {
        if let Step::TurnEnded(end) = step {
            let follow_up = reg
                .threads
                .get(thread_id)
                .is_some_and(|e| e.follow_up.is_some() && e.info.state.is_running());
            if follow_up && end.outcome != Outcome::Failed {
                self.send_follow_up(reg, thread_id);
            } else {
                self.finish_turn(reg, thread_id, end);
            }
            return;
        }
        match step {
            Step::Limits(limits) => {
                if let Some(agent) = reg.threads.get(thread_id).map(|e| e.info.agent) {
                    self.on_limits(agent, limits);
                }
                return;
            }
            Step::Mcp { names, connected, need_login } => {
                return self.on_mcp(reg, thread_id, names, connected, need_login);
            }
            Step::Init(line) => {
                if let Some(folder) = reg.threads.get(thread_id).map(|e| e.info.folder_id.clone()) {
                    self.lock_commands()
                        .set_claude_init(&folder, crate::host::commands::ClaudeInit::from_line(&line));
                }
                return;
            }
            Step::TurnStarted => return self.turn_started(reg, thread_id),
            _ => {}
        }
        if let Step::ToolStart { tool, .. } = &step
            && tool.class == ToolClass::Command
        {
            self.lock_ports().command(thread_id, Instant::now());
        }
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        if let Step::Plan(plan) = step {
            let plan = (!plan.is_empty()).then_some(plan);
            if entry.info.plan != plan {
                entry.info.plan = plan;
                emit_state(self, entry);
            }
            return;
        }
        self.apply_item_step(entry, thread_id, step);
        self.refresh_step(entry, thread_id);
    }

    /// Sends `thread.state` when the running step changed: at once when the
    /// last one went out over a second ago, else once that second is up.
    fn refresh_step(self: &Arc<Self>, entry: &mut Entry, thread_id: &str) {
        let step = entry.current_step();
        entry.info.step = step;
        if entry.info.step == entry.step_announced {
            return;
        }
        let wait = entry.step_sent.map_or(Duration::ZERO, |at| STEP_EVERY.saturating_sub(at.elapsed()));
        if wait.is_zero() {
            entry.step_announced = entry.info.step.clone();
            entry.step_sent = Some(Instant::now());
            self.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
            return;
        }
        if entry.step_timer {
            return;
        }
        entry.step_timer = true;
        let host = Arc::downgrade(self);
        let thread = thread_id.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let Some(host) = host.upgrade() else { return };
            let mut reg = host.lock_reg();
            if let Some(entry) = reg.threads.get_mut(&thread) {
                entry.step_timer = false;
                host.refresh_step(entry, &thread);
            }
        });
    }

    fn apply_item_step(self: &Arc<Self>, entry: &mut Entry, thread_id: &str, step: Step) {
        match step {
            Step::NativeId(id) => {
                entry.info.native_id = Some(cut(&id, MAX_NATIVE_ID).to_owned());
                // The copy started: the next process resumes it as it is.
                entry.pending_fork = None;
                self.store.save_thread(&entry.info, entry.cols());
            }
            Step::AssistantOpen { key } => {
                if !entry.info.state.is_running() || entry.turn.keys.contains_key(&key) {
                    return;
                }
                let item = Item {
                    text: Some(String::new()),
                    ..entry.new_item(|_| cut(&key, MAX_ITEM_ID).into(), ItemKind::Assistant)
                };
                entry.turn.keys.insert(key, item.seq);
                entry.turn.streams.insert(item.seq, Stream::new(item, false));
            }
            Step::ReasoningOpen { key } => {
                if !entry.info.state.is_running() || entry.turn.keys.contains_key(&key) {
                    return;
                }
                let item = Item {
                    text: Some(String::new()),
                    ..entry.new_item(|_| cut(&key, MAX_ITEM_ID).into(), ItemKind::Reasoning)
                };
                entry.turn.keys.insert(key, item.seq);
                // Shown at once: a client without `items2` gets a running step.
                emit_item(self, thread_id, &item);
                entry.turn.streams.insert(item.seq, Stream::new(item, true));
            }
            Step::PlanOpen { key } => {
                if !entry.info.state.is_running() || entry.turn.keys.contains_key(&key) {
                    return;
                }
                let item = Item {
                    text: Some(String::new()),
                    plan_state: Some(PlanState::Proposed),
                    ..entry.new_item(|_| cut(&key, MAX_ITEM_ID).into(), ItemKind::Plan)
                };
                entry.turn.keys.insert(key, item.seq);
                entry.turn.streams.insert(item.seq, Stream::new(item, false));
            }
            Step::PlanDone { key, text } => self.plan_done(entry, thread_id, key, text),
            Step::Delivered { id } => {
                let Some(pos) = entry.steering.iter().position(|i| i.id == id) else { return };
                let mut item = entry.steering.remove(pos);
                item.rev += 1;
                emit_item(self, thread_id, &item);
            }
            Step::Context { used, max } => {
                let context = (max > 0).then_some(ContextUse { used, max });
                if context.is_some() && entry.info.context != context {
                    entry.info.context = context;
                    emit_state(self, entry);
                }
            }
            Step::AnsweredModel(model) => {
                let model = clean_cut(model.trim(), MAX_MODEL_ID).0;
                if model.is_empty() || model == crate::host::catalog::SYNTHETIC_MODEL {
                    return;
                }
                if entry.info.answered_model.as_deref() != Some(model.as_str()) {
                    entry.info.answered_model = Some(model);
                    emit_state(self, entry);
                }
            }
            Step::AssistantDelta { key, text }
            | Step::ReasoningDelta { key, text }
            | Step::PlanDelta { key, text } => {
                let Some(&seq) = entry.turn.keys.get(&key) else { return };
                let Some(stream) = entry.turn.streams.get_mut(&seq) else { return };
                let cleaned = clean(&text);
                let current = stream.item.text.get_or_insert_with(String::new);
                let room = MAX_ITEM_TEXT.saturating_sub(current.len());
                let part = cut(&cleaned, room);
                if part.len() < cleaned.len() {
                    stream.item.truncated = true;
                }
                current.push_str(part);
                stream.pending.push_str(part);
                if stream.pending.len() >= DELTA_FLUSH_BYTES {
                    flush_stream(self, thread_id, stream);
                } else if !entry.turn.flush_scheduled {
                    entry.turn.flush_scheduled = true;
                    let host = Arc::downgrade(self);
                    let thread = thread_id.to_owned();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(DELTA_FLUSH_MS)).await;
                        if let Some(host) = host.upgrade() {
                            host.flush_deltas(&thread);
                        }
                    });
                }
            }
            Step::AssistantDone { key, text, final_answer } => {
                let seq = match entry.turn.keys.get(&key) {
                    Some(&seq) => seq,
                    None => {
                        let seq = entry.alloc();
                        entry.turn.keys.insert(key.clone(), seq);
                        seq
                    }
                };
                let mut item = match entry.turn.streams.remove(&seq) {
                    Some(mut stream) => {
                        flush_stream(self, thread_id, &mut stream);
                        stream.item
                    }
                    None => match entry.turn.unphased.remove(&seq) {
                        Some(done) => Item { rev: done.rev + 1, ..done },
                        None => Item {
                            turn: entry.item_turn(),
                            ..Item::new(seq, cut(&key, MAX_ITEM_ID), ItemKind::Assistant, now_ms())
                        },
                    },
                };
                let (text, truncated) = clean_cut(&text, MAX_ITEM_TEXT);
                if final_answer {
                    item.phase = Some(Phase::Final);
                }
                if !text.trim().is_empty() {
                    entry.turn.last_text = Some(text.clone());
                    if item.phase == Some(Phase::Final) {
                        entry.turn.final_text = Some(text.clone());
                    }
                }
                let now = now_ms();
                item.text = Some(text);
                item.truncated = truncated;
                item.ts_ms = now;
                item.end_ms = Some(now);
                entry.info.updated_ms = now;
                emit_item(self, thread_id, &item);
                if item.phase.is_none() {
                    entry.turn.unphased.insert(seq, item);
                }
            }
            Step::AssistantPhase { key, phase } => {
                let Some(&seq) = entry.turn.keys.get(&key) else { return };
                if let Some(stream) = entry.turn.streams.get_mut(&seq) {
                    if stream.item.kind == ItemKind::Assistant {
                        stream.item.phase = Some(phase);
                    }
                    return;
                }
                // Done already: its phase is an update of it.
                let Some(mut item) = entry.turn.unphased.remove(&seq) else { return };
                item.phase = Some(phase);
                item.rev += 1;
                if phase == Phase::Final
                    && let Some(text) = item.text.as_ref().filter(|t| !t.trim().is_empty())
                {
                    entry.turn.final_text = Some(text.clone());
                }
                emit_item(self, thread_id, &item);
            }
            Step::ReasoningDone { key, text } => {
                let (seq, stream) = match entry.turn.keys.get(&key) {
                    Some(&seq) => match entry.turn.streams.remove(&seq) {
                        Some(stream) => (seq, Some(stream)),
                        // Ended already.
                        None => return,
                    },
                    None => {
                        let seq = entry.alloc();
                        entry.turn.keys.insert(key.clone(), seq);
                        (seq, None)
                    }
                };
                let mut item = match stream {
                    Some(mut stream) => {
                        flush_stream(self, thread_id, &mut stream);
                        let rev = stream.item.rev + u32::from(stream.shown);
                        Item { rev, ..stream.item }
                    }
                    None => Item {
                        turn: entry.item_turn(),
                        ..Item::new(seq, cut(&key, MAX_ITEM_ID), ItemKind::Reasoning, now_ms())
                    },
                };
                // The text it ended with, else what streamed.
                if !text.is_empty() {
                    let (text, truncated) = clean_cut(&text, MAX_ITEM_TEXT);
                    item.text = Some(text);
                    item.truncated = truncated;
                }
                item.text.get_or_insert_with(String::new);
                let now = now_ms();
                item.end_ms = Some(now);
                entry.info.updated_ms = now;
                emit_item(self, thread_id, &item);
            }
            Step::ToolStart { key, tool } => {
                if entry.turn.keys.contains_key(&key) {
                    return;
                }
                let seq = entry.alloc();
                entry.turn.keys.insert(key.clone(), seq);
                let mut item = Item { turn: entry.item_turn(), ..tool_item(seq, &key, &tool) };
                if let Some(tool) = item.tool.as_mut() {
                    tool.review = entry.turn.reviews.remove(&key);
                }
                entry.turn.tools.insert(seq, item.clone());
                entry.turn.tool_steps.insert(seq, tool.step());
                emit_item(self, thread_id, &item);
            }
            Step::ToolEnd { key, status, output } => {
                let Some(&seq) = entry.turn.keys.get(&key) else { return };
                let Some(mut item) = entry.turn.tools.remove(&seq) else { return };
                entry.turn.tool_steps.remove(&seq);
                item.rev += 1;
                if let Some(tool) = item.tool.as_mut() {
                    tool.status = status;
                    if let Some(output) = output {
                        let (output, cut) = clean_tail(&output, MAX_TOOL_OUTPUT);
                        tool.output = Some(output);
                        item.truncated |= cut;
                    }
                }
                let now = now_ms();
                item.end_ms = Some(now);
                entry.info.updated_ms = now;
                emit_item(self, thread_id, &item);
            }
            Step::Notice(text) => {
                let item = entry.notice(&clean_cut(&text, MAX_ITEM_TEXT).0);
                emit_item(self, thread_id, &item);
            }
            Step::ToolReview { key, review } => self.tool_reviewed(entry, thread_id, key, review),
            Step::TurnMark(mark) => self.turn_marked(entry, mark),
            Step::Plan(_)
            | Step::TurnEnded(_)
            | Step::TurnStarted
            | Step::Limits(_)
            | Step::Mcp { .. }
            | Step::Init(_) => {}
        }
    }

    pub fn flush_deltas(&self, thread_id: &str) {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        entry.turn.flush_scheduled = false;
        for stream in entry.turn.streams.values_mut() {
            flush_stream(self, thread_id, stream);
        }
    }

    /// The user's MCP servers a thread's process loaded: the thread shows
    /// them, and the folder keeps their names for Agents setup.
    fn on_mcp(
        self: &Arc<Self>,
        reg: &mut Registry,
        thread_id: &str,
        names: Vec<String>,
        connected: u16,
        need_login: u16,
    ) {
        let names: Vec<String> = names
            .iter()
            .map(|n| clean_cut(n.trim(), MAX_MCP_NAME).0)
            .filter(|n| !n.is_empty())
            .take(MAX_MCP_NAMES)
            .collect();
        let Some(entry) = reg.threads.get_mut(thread_id) else { return };
        let mcp = ThreadMcp { on: entry.mcp_on, connected, need_login, names: names.clone() };
        if entry.info.mcp.as_ref() != Some(&mcp) {
            entry.info.mcp = Some(mcp);
            emit_state(self, entry);
        }
        let (folder_id, agent) = (entry.info.folder_id.clone(), entry.info.agent);
        let Some(folder) = reg.folders.iter_mut().find(|f| f.id == folder_id) else { return };
        let seen = FolderMcp { agent, names };
        if folder.mcp_seen.contains(&seen) {
            return;
        }
        folder.mcp_seen.retain(|s| s.agent != agent);
        folder.mcp_seen.push(seen);
        self.save_folders_soon();
    }
}

pub(super) fn flush_stream(host: &Host, thread_id: &str, stream: &mut Stream) {
    while !stream.pending.is_empty() {
        let chunk = cut(&stream.pending, MAX_DELTA_TEXT).to_owned();
        if chunk.is_empty() {
            stream.pending.clear();
            break;
        }
        let delta = Event::ThreadDelta(ThreadDeltaEvent {
            thread_id: thread_id.to_owned(),
            seq: stream.item.seq,
            item_id: stream.item.id.clone(),
            offset: u32::try_from(stream.sent).unwrap_or(u32::MAX),
            text: chunk.clone(),
        });
        if stream.item.kind == ItemKind::Reasoning {
            host.hub.broadcast_items2(&delta);
        } else {
            host.hub.broadcast(&delta);
        }
        stream.sent += chunk.len();
        stream.pending.drain(..chunk.len());
    }
}
