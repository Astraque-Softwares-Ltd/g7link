// SPDX-License-Identifier: GPL-3.0-or-later
//! The host's events, into what the bridge keeps, the open view and phones.

use std::time::{Duration, Instant};

use g7_agents::{
    api::{self, ApprovalOutcome, Event, Item, OriginKind, Session, ThreadReadParams},
    client::Client,
};
use g7_agents_render::GuardEvent;
use g7link_core::{AgentAsked, AgentCut, AgentEvent, AgentImportProgress, AgentQuestioned};

use super::*;
use crate::core_host;

pub(super) async fn relay_event<R: Relay>(bridge: &Bridge, relay: &R, client: &Client, event: Event) {
    match event {
        Event::ThreadState(e) => {
            bridge.remember(&e.thread);
            history_page::shelf_update(bridge, &e.thread);
            source::thread_state(&e.thread);
            scripts::thread_state(&e.thread);
            relay.event(AgentEvent::state(thread(&e.thread, None)), started_by(&e.thread)).await;
            if bridge.lock().open_is(OpenKind::Thread, &e.thread.id) {
                changed();
                rerender();
            }
            lists_changed();
            if let Some(catalog) = bridge.catalog_if_lasts_changed() {
                relay.catalog(Some(catalog)).await;
            }
        }
        Event::ThreadItem(e) => {
            open_item(bridge, OpenKind::Thread, &e.thread_id, &e.item);
            relay.event(AgentEvent::item(e.thread_id, item(&e.item)), None).await;
        }
        Event::ThreadDelta(e) => {
            open_delta(bridge, &e.thread_id, e.seq, &e.item_id, e.offset as usize, &e.text);
            relay.event(AgentEvent::delta(e.thread_id, e.seq, e.item_id, e.offset, e.text), None).await;
        }
        Event::ThreadDone(e) => {
            source::turn_ended(&e.thread_id);
            if let Some(info) = bridge.known(&e.thread_id) {
                let outcome = word(&e.outcome);
                relay
                    .event(AgentEvent::done(thread(&info, None), &outcome, e.summary), started_by(&info))
                    .await;
            }
            lists_changed();
        }
        Event::ThreadRemoved(e) => {
            let was_open = {
                let mut s = bridge.lock();
                s.threads.remove(&e.thread_id);
                s.questions.remove(&e.thread_id);
                if let Some((_, list)) = s.shelf.as_mut() {
                    list.retain(|t| t.id != e.thread_id);
                }
                if s.open_is(OpenKind::Thread, &e.thread_id) {
                    s.open.take().map(|o| o.generation)
                } else {
                    None
                }
            };
            if let Some(generation) = was_open {
                reset_rows(bridge, generation);
                changed();
                sync_viewing();
            }
            lists_changed();
            relay.event(AgentEvent::removed(e.thread_id), None).await;
            if let Some(catalog) = bridge.catalog_if_lasts_changed() {
                relay.catalog(Some(catalog)).await;
            }
        }
        Event::ApprovalRequested(e) => {
            let mut info = bridge.known(&e.approval.thread_id);
            if info.is_none() {
                let read = ThreadReadParams {
                    thread_id: e.approval.thread_id.clone(),
                    limit: Some(1),
                    ..Default::default()
                };
                if let Ok(page) = client.thread_read(read).await {
                    bridge.remember(&page.thread);
                    info = Some(page.thread);
                }
            }
            {
                let mut s = bridge.lock();
                if let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, &e.approval.thread_id))
                    && !open.asks.iter().any(|a| a.token == e.approval.token)
                {
                    open.asks.push(e.approval.clone());
                    open.guard_requests(now_ms());
                    let guard = guard_followup(open);
                    drop(s);
                    guard.run();
                    changed();
                    rerender();
                }
            }
            relay.ask(ask(&e.approval, info.as_ref())).await;
        }
        Event::ApprovalResolved(e) => {
            {
                let mut s = bridge.lock();
                if let Some(open) = s.open.as_mut()
                    && open.resolve(&e.token, e.outcome, e.by.as_ref())
                {
                    open.guard_requests(now_ms());
                    drop(s);
                    changed();
                    rerender();
                }
            }
            // Whether a rule allowed it reaches phones with its step (`by_rule`).
            let asked = AgentAsked {
                token: e.token,
                thread: e.thread_id,
                outcome: asked_outcome(e.outcome),
                by_name: e.by.as_ref().and_then(|by| answered_by(by, this_pc_name)),
                message: e.message.filter(|_| e.outcome == ApprovalOutcome::Denied),
            };
            relay.asked(asked).await;
        }
        Event::AgentsChanged(e) => {
            bridge.lock().agents = e.agents;
            changed();
            relay.catalog(Some(bridge.catalog())).await;
        }
        Event::FoldersChanged(e) => {
            bridge.lock().folders = e.folders;
            changed();
            relay.catalog(Some(bridge.catalog())).await;
        }
        Event::SettingsChanged(e) => {
            let mut s = bridge.lock();
            s.following = Some(e.follow_sessions);
            if s.control {
                s.keep_awake = Some(e.keep_awake);
            }
            if s.limit_alarm.is_some() {
                s.limit_alarm = Some(e.limit_alarm);
            }
            drop(s);
            changed();
        }
        // Who is at this PC and what it shows (launchers' views included):
        // phones hear it without the phones' views.
        Event::UiPresence(e) => {
            if let Some(told) = presence::heard(&e) {
                relay.presence(told).await;
            }
        }
        Event::QuestionRequested(e) => {
            let info = bridge.known(&e.question.thread_id);
            let wire = wire_question(&e.question, info.as_ref());
            question_requested(bridge, e.question);
            relay.question(wire).await;
        }
        Event::QuestionResolved(e) => {
            question_resolved(bridge, &e.token, &e.thread_id);
            let questioned = AgentQuestioned {
                token: e.token,
                thread: e.thread_id,
                outcome: word(&e.outcome),
                by_name: e.by.as_ref().and_then(|by| answered_by(by, this_pc_name)),
            };
            relay.questioned(questioned).await;
        }
        Event::DraftChanged(e) => {
            let generation = bridge
                .lock()
                .open
                .as_ref()
                .filter(|o| o.is(OpenKind::Thread, &e.key) && o.composer.draft_rev != e.rev)
                .map(|o| o.generation);
            if let Some(generation) = generation {
                core_host::spawn(read_draft(client.clone(), generation, e.key.clone()));
            }
            let except =
                e.by.as_ref()
                    .filter(|o| o.kind == OriginKind::Phone)
                    .and_then(|o| o.device_id.as_deref()?.parse().ok());
            relay.draft(e.key, e.rev, except).await;
        }
        Event::ThreadTurn(e) => {
            history_page::turn_event(bridge, client, &e.thread_id, &e.turn);
            relay.turn(e.thread_id, history::wire_turn(&e.turn)).await;
        }
        Event::ThreadCut(e) => {
            history_page::cut_event(bridge, client, &e);
            let cut = AgentCut {
                thread: e.thread_id,
                from_seq: e.from_seq,
                to_seq: e.to_seq,
                restored: e.restored,
            };
            relay.cut(cut).await;
        }
        Event::ImportProgress(e) => {
            history_page::import_progress(bridge, client, &e);
            let progress = AgentImportProgress {
                job: e.job,
                done: e.done,
                failed: e.failed,
                total: e.total,
                thread: e.thread_id,
            };
            relay.import(progress).await;
        }
        // Only the import screen asks again; phones ask again on their own.
        Event::SessionsScanned(e) => history_page::sessions_scanned(bridge, client, &e),
        // The host asks the PC to show a thread (a notification's Open).
        Event::UiOpen(e) => {
            if core_host::try_host().is_some() {
                crate::bridge::app::show_page("agents");
                open_thread(e.thread_id);
            }
        }
        Event::SessionState(e) => {
            let open = {
                let mut s = bridge.lock();
                upsert_session(&mut s.sessions, e.session.clone());
                s.open_is(OpenKind::Session, &e.session.id)
            };
            if open {
                changed();
            }
            lists_changed();
            relay.session(Some(session(&e.session)), None).await;
        }
        Event::SessionRemoved(e) => {
            bridge.lock().sessions.retain(|s| s.id != e.session_id);
            lists_changed();
            relay.session(None, Some(e.session_id)).await;
        }
        // Only the session the page shows: phones watch on their own connections.
        Event::SessionItem(e) => open_item(bridge, OpenKind::Session, &e.session_id, &e.item),
        Event::GitChanged(e) => {
            relay.git_changed(source_relay::wire_changed(&e)).await;
            source::git_changed(e);
        }
        Event::GitProgress(e) => {
            relay.git_progress(source_relay::wire_job(&e.job), source_relay::job_by(&e.job)).await;
            source::git_progress(e.job);
        }
        Event::ScriptProgress(e) => {
            relay.script_progress(scripts::wire_run(&e.run), scripts::run_by(&e.run)).await;
            scripts::progress(e.run);
        }
        // The launcher's "Continue on": it saved its draft first.
        Event::UiHandoff(e) => {
            if core_host::try_host().is_some() {
                handoff::from_launcher(e.thread_id, e.device_id, e.seq);
            }
        }
        // The launcher's "Take a Photo with Phone".
        Event::UiPhoto(e) => {
            if core_host::try_host().is_some() {
                photo::launcher(e.request);
            }
        }
        Event::UiPhotoCancel(e) => photo::launcher_cancel(&e.request),
        // An agent uses an app on the phone. What the host stops waiting for
        // ends by itself on the phone.
        Event::UiPhone(e) => {
            if core_host::try_host().is_some() {
                phone_use::request(e);
            }
        }
        Event::UiPhoneCancel(_) => {}
        // The header's pick, through the host: the phone beside the PC shows that pane.
        Event::UiBeside(e) => {
            if core_host::try_host().is_some() {
                beside::from_host(e);
            }
        }
    }
}

/// Puts a changed session in its place: exact "needs you" first, then
/// working, guessed "needs you", idle and ended; the newest first in each.
pub(super) fn upsert_session(sessions: &mut Vec<Session>, session: Session) {
    match sessions.iter_mut().find(|s| s.id == session.id) {
        Some(s) => *s = session,
        None => sessions.push(session),
    }
    sessions.sort_by(|a, b| a.rank().cmp(&b.rank()).then(b.updated_ms.cmp(&a.updated_ms)));
    sessions.truncate(api::MAX_SESSIONS);
}

/// An item of a thread or session: shown when it's the open one.
fn open_item(bridge: &Bridge, kind: OpenKind, id: &str, item: &Item) {
    let mut s = bridge.lock();
    let Some(open) = s.open.as_mut().filter(|o| o.is(kind, id)) else { return };
    let tool_changed = item.tool.is_some();
    if open.apply(Entry::from_item(item)) {
        drop(s);
        rerender();
        if tool_changed {
            // The inspector's steps and changes.
            changed();
        }
    }
}

/// Streaming text of a thread: the rows follow at most 10 times a second,
/// or the thread is read again when some went missing.
fn open_delta(bridge: &Bridge, thread_id: &str, seq: u64, item_id: &str, offset: usize, text: &str) {
    let now = Instant::now();
    let mut s = bridge.lock();
    let client = s.client.clone();
    let Some(open) = s.open.as_mut().filter(|o| o.is(OpenKind::Thread, thread_id)) else { return };
    match open.delta(seq, item_id, offset, text, now) {
        DeltaOutcome::New => {
            drop(s);
            rerender();
        }
        DeltaOutcome::Text(Some(wait)) => {
            let generation = open.generation;
            drop(s);
            if core_host::try_host().is_some() {
                core_host::spawn(async move {
                    tokio::time::sleep(wait).await;
                    flush_deltas(generation);
                });
            }
        }
        DeltaOutcome::Text(None) | DeltaOutcome::Ignored => {}
        DeltaOutcome::Gap => {
            if std::mem::replace(&mut open.mending, true) {
                return;
            }
            let (generation, id) = (open.generation, open.id.clone());
            drop(s);
            if let Some(client) = client
                && core_host::try_host().is_some()
            {
                core_host::spawn(async move {
                    let params = ThreadReadParams {
                        thread_id: id,
                        after_seq: Some(seq.saturating_sub(1)),
                        limit: Some(READ_PAGE),
                        ..Default::default()
                    };
                    let items = client.thread_read(params).await.map(|page| page.items).unwrap_or_default();
                    {
                        let mut s = lock();
                        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else {
                            return;
                        };
                        open.mending = false;
                        for item in &items {
                            open.apply(Entry::from_item(item));
                        }
                    }
                    rerender();
                });
            }
        }
    }
}

/// The streaming text joined since the last time reaches the rows.
fn flush_deltas(generation: u64) {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
        open.gate.flush(Instant::now());
    }
    rerender();
}

/// What follows a change to the typing guard once the lock is let go: a
/// timer that lets held requests go when the user stops typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GuardFollowup {
    generation: u64,
    pub(super) idle_at: Option<u64>,
}

pub(super) fn guard_followup(open: &OpenView) -> GuardFollowup {
    GuardFollowup { generation: open.generation, idle_at: open.guard.idle_at() }
}

impl GuardFollowup {
    pub(super) fn run(self) {
        let Some(at) = self.idle_at else { return };
        if core_host::try_host().is_none() {
            return;
        }
        let wait = Duration::from_millis(at.saturating_sub(now_ms()));
        core_host::spawn(async move {
            tokio::time::sleep(wait).await;
            guard_idle(self.generation, at);
        });
    }
}

/// The user stopped typing at `at`: held requests take the dock. A later
/// keystroke moved the time on, and its own timer comes later.
fn guard_idle(generation: u64, at: u64) {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut().filter(|o| o.generation == generation) else { return };
        if open.guard.idle_at() != Some(at) {
            return;
        }
        open.guard.on(GuardEvent::Idle);
        open.follow_question();
    }
    changed();
    rerender();
}
