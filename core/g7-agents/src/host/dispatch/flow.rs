// SPDX-License-Identifier: MPL-2.0

mod questions;

use super::*;
use crate::host::agents::{ApprovalSpec, QuestionReply, QuestionSpec, Step, TurnEnd};
use crate::host::store::Store;
use crate::host::threads::{Registry, test_info};
use crate::host::{Caps, test_host};
use std::time::Duration;
use tokio::sync::mpsc;

fn info(agent: AgentId, can: &[Can]) -> AgentInfo {
    let model = |id: &str, default: bool| ModelInfo {
        id: id.into(),
        name: id.into(),
        note: None,
        default,
        efforts: vec!["low".into(), "high".into()],
        default_effort: Some("low".into()),
        images: true,
        short: true,
        exact: None,
        auto: default,
    };
    AgentInfo {
        installed: true,
        signed_in: true,
        models: vec![model("default", true), model("haiku", false)],
        can: can.to_vec(),
        ..AgentInfo::missing(agent)
    }
}

const ALL: [Can; 4] = [Can::Plan, Can::Questions, Can::Steer, Can::Images];

async fn host(dir: &std::path::Path, can: &[Can], lifetime: u64) -> Arc<Host> {
    let host = test_host(dir, lifetime);
    host.test_agents(info(AgentId::Claude, can), info(AgentId::Codex, can)).await;
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    host.test_folder(&work);
    host
}

fn send(thread: &str, text: &str, dispatch: Option<Dispatch>) -> ThreadSendParams {
    ThreadSendParams { dispatch, ..ThreadSendParams::new(thread.into(), text.into(), Origin::launcher()) }
}

/// What the thread's agent was told since last asked: `(steer, text)`.
fn told(cmds: &mut mpsc::UnboundedReceiver<SessionCmd>) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    while let Ok(cmd) = cmds.try_recv() {
        match cmd {
            SessionCmd::Send(input) => out.push((false, input.text)),
            SessionCmd::Steer(input) => out.push((true, input.text)),
            SessionCmd::Close => out.push((false, "<close>".into())),
            SessionCmd::Interrupt | SessionCmd::Kill => {}
        }
    }
    out
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

fn ask(command: &str) -> ApprovalSpec {
    ApprovalSpec {
        kind: ApprovalKind::Command,
        title: "Run command".into(),
        command: Some(command.into()),
        diff: None,
        path: None,
        reason: None,
        tool_key: None,
        tool: None,
        deny_stops: false,
        phone: None,
    }
}

#[tokio::test]
async fn a_message_sent_while_it_works_steers_or_waits_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, generation, mut cmds) = host.test_thread(AgentId::Claude);
    // Steer: written at once, and the agent gets it now.
    let steered =
        host.thread_send(send(&id, "Use the other file", Some(Dispatch::Steer)), "test").await.unwrap();
    assert_eq!(steered.queued, None);
    assert_eq!(told(&mut cmds), [(true, "Use the other file".to_owned())]);
    let items = host.test_items(&id).await;
    let user = items.last().unwrap();
    assert_eq!((user.kind, user.via, user.turn), (ItemKind::User, Some(Via::Steer), Some(1)));
    // Queue, and a bare `auto` or nothing: the queue.
    for dispatch in [Some(Dispatch::Queue), Some(Dispatch::Auto), None] {
        let queued = host.thread_send(send(&id, "Then run the tests", dispatch), "test").await.unwrap();
        assert!(queued.queued.is_some_and(|q| q.text == "Then run the tests" && q.id.len() == QUEUED_ID_LEN));
    }
    assert!(told(&mut cmds).is_empty(), "nothing queued reaches the agent while it works");
    let state = host.test_state(&id);
    assert_eq!((state.queued.len(), state.queue_held), (3, false));
    // Settings change between turns only.
    let with_model = ThreadSendParams { model: Some("haiku".into()), ..send(&id, "x", None) };
    assert_eq!(host.thread_send(with_model, "test").await.unwrap_err().code, ErrorCode::BadRequest);
    // At most five wait.
    for n in 0..2 {
        host.thread_send(send(&id, &format!("m{n}"), None), "test").await.unwrap();
    }
    assert_eq!(host.thread_send(send(&id, "sixth", None), "test").await.unwrap_err().code, ErrorCode::Limit);
    // Waiting on a request: answer it first.
    let _approval = host.test_ask(&id, generation, ask("ls"));
    let busy = host.thread_send(send(&id, "hello?", Some(Dispatch::Steer)), "test").await.unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);

    // An agent that can't be steered: the steer waits in the queue.
    let dir = tempfile::tempdir().unwrap();
    let host = super::flow::host(dir.path(), &[], APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Codex);
    let result = host.thread_send(send(&id, "Stop after this", Some(Dispatch::Steer)), "test").await.unwrap();
    assert!(result.queued.is_some(), "the result tells the client it was queued");
    assert!(told(&mut cmds).is_empty());
}

#[tokio::test]
async fn a_done_turn_starts_the_next_queued_message_one_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Codex);
    host.thread_send(send(&id, "first", Some(Dispatch::Queue)), "test").await.unwrap();
    host.thread_send(send(&id, "second", Some(Dispatch::Queue)), "test").await.unwrap();
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(Some("Done.".into()))));
    settle().await;
    assert_eq!(told(&mut cmds), [(false, "first".to_owned())]);
    let state = host.test_state(&id);
    assert_eq!((state.state, state.queued.len()), (State::Working, 1));
    let user = host.test_items(&id).await.into_iter().rfind(|i| i.kind == ItemKind::User).unwrap();
    assert_eq!((user.text.as_deref(), user.via, user.turn), (Some("first"), Some(Via::Queue), Some(2)));
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    settle().await;
    assert_eq!(told(&mut cmds), [(false, "second".to_owned())]);
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    settle().await;
    assert!(told(&mut cmds).is_empty());
    assert_eq!(host.test_state(&id).state, State::Done);
}

#[tokio::test]
async fn a_failed_or_stopped_turn_holds_the_queue_until_the_user_acts() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Claude);
    let first = host.thread_send(send(&id, "first", None), "test").await.unwrap().queued.unwrap();
    let second = host.thread_send(send(&id, "second", None), "test").await.unwrap().queued.unwrap();
    host.test_step(&id, Step::TurnEnded(TurnEnd::failed("usage_limit", "Usage limit reached")));
    settle().await;
    assert!(told(&mut cmds).is_empty(), "never resumed by itself");
    assert!(host.test_state(&id).queue_held);
    // A new message goes first; the queue stays held.
    host.thread_send(send(&id, "go on", None), "test").await.unwrap();
    assert_eq!(told(&mut cmds), [(false, "go on".to_owned())]);
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    settle().await;
    assert!(told(&mut cmds).is_empty());
    assert_eq!(host.test_state(&id).queued.len(), 2);
    // Send now: that one starts a turn.
    host.queue_send_now(QueueItemParams { thread_id: id.clone(), id: first.id.clone(), by: None })
        .await
        .unwrap();
    assert_eq!(told(&mut cmds), [(false, "first".to_owned())]);
    // Stopped: held again; edit and remove what is left.
    host.test_step(&id, Step::TurnEnded(TurnEnd::interrupted()));
    assert!(host.test_state(&id).queue_held);
    let edit = |id: &str, q: &str| QueueEditParams {
        thread_id: id.into(),
        id: q.into(),
        text: "second, edited".into(),
        by: Some(Origin::phone("p", "Pixel")),
    };
    host.queue_edit(edit(&id, &second.id)).unwrap();
    let queued = host.test_state(&id).queued;
    assert_eq!(queued[0].text, "second, edited");
    assert_eq!(queued[0].origin, Origin::phone("p", "Pixel"), "the PC shows who edited it");
    assert_eq!(host.queue_edit(edit(&id, &first.id)).unwrap_err().code, ErrorCode::NotFound, "already sent");
    host.queue_remove(QueueItemParams { thread_id: id.clone(), id: second.id, by: None }).unwrap();
    let state = host.test_state(&id);
    assert!(state.queued.is_empty() && !state.queue_held);
}

#[tokio::test]
async fn send_now_steers_a_working_thread() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Claude);
    let queued = host.thread_send(send(&id, "later", None), "test").await.unwrap().queued.unwrap();
    host.queue_send_now(QueueItemParams { thread_id: id.clone(), id: queued.id, by: None }).await.unwrap();
    assert_eq!(told(&mut cmds), [(true, "later".to_owned())]);
    assert!(host.test_state(&id).queued.is_empty());
}

#[tokio::test]
async fn the_queue_outlives_a_host_restart_held() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().to_owned()).unwrap();
    let mut db = crate::host::db::Db::open(dir.path()).unwrap();
    let queued = Queued {
        id: "0123456789abcdef".into(),
        text: "Then run the tests".into(),
        origin: Origin::launcher(),
        images: Vec::new(),
        created_ms: 1,
    };
    for (id, state) in [("a".repeat(32), State::Done), ("b".repeat(32), State::Working)] {
        let info = ThreadInfo { id, state, queued: vec![queued.clone()], ..test_info(AgentId::Claude) };
        db.save_thread(
            &info,
            &crate::host::db::ThreadCols { next_seq: 1, next_turn: 1, ..Default::default() },
        )
        .unwrap();
    }
    let reg = Registry::load(&store, Some(&mut db), APPROVAL_LIFETIME_MS);
    for entry in reg.threads.values() {
        assert_eq!(entry.info.queued, std::slice::from_ref(&queued));
        assert!(entry.info.queue_held, "nothing is sent until the user says");
    }
}

#[tokio::test]
async fn configure_applies_between_turns_and_lets_the_idle_process_go() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Claude);
    let configure = |model: Option<&str>, mode: Option<Mode>, by: Option<Origin>| ThreadConfigureParams {
        thread_id: id.clone(),
        model: model.map(str::to_owned),
        effort: None,
        mode,
        custom_model: false,
        by,
    };
    let busy = host.thread_configure(configure(Some("haiku"), None, None)).await.unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy, "never during a turn");
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    // No change: the process stays.
    host.thread_configure(configure(None, Some(Mode::Ask), None)).await.unwrap();
    assert!(told(&mut cmds).is_empty());
    let thread = host.thread_configure(configure(Some("haiku"), None, None)).await.unwrap();
    assert_eq!(thread.model.as_deref(), Some("haiku"));
    assert_eq!(told(&mut cmds), [(false, "<close>".to_owned())], "restarted with the new flags next turn");
    assert!(host.test_entry(&id, |e| e.session.is_none()));
    // A phone may choose any mode the agent offers, Full too.
    let phone = Some(Origin::phone("p", "Pixel"));
    let full = host.thread_configure(configure(None, Some(Mode::Full), phone.clone())).await.unwrap();
    assert_eq!(full.mode, Mode::Full);
    assert!(host.test_entry(&id, |e| e.session.is_none()), "the next turn starts a process in it");
    let last = |host: &Arc<Host>| host.folders_list()[0].last_mode(AgentId::Claude);
    assert_eq!(last(&host), Some(Mode::Full), "remembered on the folder");
    let plan = host.thread_configure(configure(None, Some(Mode::Plan), phone.clone())).await.unwrap();
    assert_eq!(plan.mode, Mode::Plan);
    assert_eq!(last(&host), Some(Mode::Full), "plan is never remembered");
    assert_eq!(host.folders_list()[0].last_mode(AgentId::Codex), None, "per agent");
    // An older client reads plan mode as ask.
    assert_eq!(plan.for_client(false).mode, Mode::Ask);
    // Auto, with the thread's model: Haiku can't.
    let auto = host.thread_configure(configure(None, Some(Mode::Auto), phone.clone())).await;
    assert_eq!(auto.unwrap_err().code, ErrorCode::BadRequest, "the thread runs Haiku");
    let auto = host.thread_configure(configure(Some("default"), Some(Mode::Auto), phone)).await.unwrap();
    assert_eq!((auto.mode, auto.model.as_deref()), (Mode::Auto, Some("default")));
    assert_eq!(last(&host), Some(Mode::Auto));
}

#[tokio::test]
async fn a_review_lands_on_its_step_and_a_denial_is_said() {
    use crate::host::agents::ToolSpec;
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, _cmds) = host.test_thread(AgentId::Codex);
    let review =
        |status| ToolReview { status, risk: Some("low".into()), rationale: Some("Asked for.".into()) };
    let start = |key: &str| Step::ToolStart {
        key: key.into(),
        tool: ToolSpec::other("shell", "Run command", ToolClass::Command),
    };
    // Before Codex reported its step: kept for it.
    host.test_step(
        &id,
        Step::ToolReview { key: Some("exec-1".into()), review: review(ReviewStatus::Approved) },
    );
    host.test_step(&id, start("exec-1"));
    // After.
    host.test_step(&id, start("exec-2"));
    host.test_step(
        &id,
        Step::ToolReview { key: Some("exec-2".into()), review: review(ReviewStatus::Denied) },
    );
    // About no step (network access).
    host.test_step(&id, Step::ToolReview { key: None, review: review(ReviewStatus::Approved) });
    let items = host.test_items(&id).await;
    let of = |key: &str| {
        items.iter().find(|i| i.id == key).and_then(|i| i.tool.as_ref()).and_then(|t| t.review.clone())
    };
    assert_eq!(of("exec-1"), Some(review(ReviewStatus::Approved)));
    assert_eq!(of("exec-2"), Some(review(ReviewStatus::Denied)));
    let notices: Vec<&str> =
        items.iter().filter(|i| i.kind == ItemKind::Notice).filter_map(|i| i.text.as_deref()).collect();
    assert_eq!(
        notices,
        ["Codex's reviewer denied a step: Asked for.", "Codex's reviewer allowed a request: Asked for."]
    );
}

#[tokio::test]
async fn a_phone_starts_and_implements_in_any_mode_the_agent_offers() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    // Codex offers no "accept edits": refused for anyone.
    let start = ThreadStartParams::new(
        AgentId::Codex,
        "f000000000001".into(),
        "hi".into(),
        Mode::AcceptEdits,
        Origin::phone("p", "Pixel"),
    );
    assert_eq!(host.thread_start(start, "link").await.unwrap_err().code, ErrorCode::Unavailable);
    let (id, _generation, _cmds) = host.test_thread(AgentId::Claude);
    host.test_step(&id, Step::PlanDone { key: "p1".into(), text: "1. Do it".into() });
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    let implement = |mode| PlanImplementParams {
        thread_id: id.clone(),
        item_id: "p1".into(),
        mode,
        by: Origin::phone("p", "Pixel"),
    };
    assert_eq!(host.plan_implement(implement(Mode::Plan)).await.unwrap_err().code, ErrorCode::BadRequest);
    host.plan_implement(implement(Mode::Full)).await.unwrap();
    let state = host.test_state(&id);
    assert_eq!((state.mode, state.state), (Mode::Full, State::Working));
    assert_eq!(host.folders_list()[0].last_mode(AgentId::Claude), Some(Mode::Full));
}

#[tokio::test]
async fn a_plan_is_proposed_replaced_then_implemented() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Codex);
    host.test_entry(&id, |e| e.info.mode = Mode::Plan);
    host.test_step(&id, Step::PlanOpen { key: "p1".into() });
    host.test_step(&id, Step::PlanDelta { key: "p1".into(), text: "1. Add notes".into() });
    host.test_step(&id, Step::PlanDone { key: "p1".into(), text: "1. Add notes.txt".into() });
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(Some("Here is the plan.".into()))));
    assert_eq!(host.test_state(&id).summary.as_deref(), Some(crate::host::plan::PLAN_READY));
    // Refine: a new plan replaces it.
    host.thread_send(send(&id, "Also update the README", None), "test").await.unwrap();
    host.test_step(&id, Step::PlanDone { key: "p2".into(), text: "1. Add notes.txt\n2. README".into() });
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    let plans: Vec<(String, Option<PlanState>, u32)> = host
        .test_items(&id)
        .await
        .into_iter()
        .filter(|i| i.kind == ItemKind::Plan)
        .map(|i| (i.id, i.plan_state, i.rev))
        .collect();
    assert_eq!(
        plans,
        [("p1".into(), Some(PlanState::Replaced), 1), ("p2".into(), Some(PlanState::Proposed), 0)]
    );
    let implement = |item: &str| PlanImplementParams {
        thread_id: id.clone(),
        item_id: item.into(),
        mode: Mode::Ask,
        by: Origin::launcher(),
    };
    assert_eq!(host.plan_implement(implement("p1")).await.unwrap_err().code, ErrorCode::NotFound);
    told(&mut cmds);
    host.plan_implement(implement("p2")).await.unwrap();
    let state = host.test_state(&id);
    assert_eq!((state.mode, state.state), (Mode::Ask, State::Working));
    assert_eq!(host.folders_list()[0].last_mode(AgentId::Codex), Some(Mode::Ask), "implement remembers it");
    let items = host.test_items(&id).await;
    let plan = items.iter().find(|i| i.id == "p2").unwrap();
    assert_eq!((plan.plan_state, plan.rev), (Some(PlanState::Implemented), 1));
    let user = items.last().unwrap();
    assert_eq!(user.text.as_deref(), Some(IMPLEMENT_PLAN_TEXT));
    assert_eq!(told(&mut cmds).first().map(|c| c.1.as_str()), Some("<close>"), "the plan-mode process went");
    assert_eq!(host.plan_implement(implement("p2")).await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_steer_is_marked_taken_or_starts_its_own_turn() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, mut cmds) = host.test_thread(AgentId::Claude);
    host.thread_send(send(&id, "Use b.txt", Some(Dispatch::Steer)), "test").await.unwrap();
    let steered = host.test_items(&id).await.pop().unwrap();
    host.test_step(&id, Step::Delivered { id: steered.id.clone() });
    let taken = host.test_items(&id).await.pop().unwrap();
    assert_eq!((taken.id, taken.rev), (steered.id, 1));
    // A steer still waiting when the turn ends holds the queue back
    // until the agent starts a turn for it.
    host.thread_send(send(&id, "And then c.txt", Some(Dispatch::Steer)), "test").await.unwrap();
    host.thread_send(send(&id, "queued", Some(Dispatch::Queue)), "test").await.unwrap();
    told(&mut cmds);
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    settle().await;
    assert!(told(&mut cmds).is_empty(), "the queue waits for the steer's turn");
    host.test_step(&id, Step::TurnStarted);
    let state = host.test_state(&id);
    assert_eq!(state.state, State::Working);
    let moved = host.test_items(&id).await.into_iter().rfind(|i| i.via == Some(Via::Steer)).unwrap();
    assert_eq!((moved.turn, moved.rev), (Some(2), 1), "the steer is that turn's");
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    settle().await;
    assert_eq!(told(&mut cmds), [(false, "queued".to_owned())]);
}

#[tokio::test]
async fn context_mcp_and_the_answering_model_reach_the_thread() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, _generation, _cmds) = host.test_thread(AgentId::Claude);
    host.test_step(&id, Step::Context { used: 120_000, max: 1_000_000 });
    host.test_step(&id, Step::AnsweredModel("claude-opus-5".into()));
    host.test_step(&id, Step::AnsweredModel(crate::host::catalog::SYNTHETIC_MODEL.into()));
    host.test_step(
        &id,
        Step::Mcp { names: vec!["github".into(), "\u{1b}linear".into()], connected: 1, need_login: 1 },
    );
    let state = host.test_state(&id);
    assert_eq!(state.context, Some(ContextUse { used: 120_000, max: 1_000_000 }));
    assert_eq!(state.answered_model.as_deref(), Some("claude-opus-5"), "a synthetic reply doesn't count");
    let mcp = state.mcp.unwrap();
    assert_eq!(
        (mcp.on, mcp.connected, mcp.need_login, mcp.names),
        (true, 1, 1, vec!["github".into(), "linear".into()])
    );
    settle().await;
    let folder = host.folders_list().pop().unwrap();
    assert_eq!(
        folder.mcp_seen,
        [FolderMcp { agent: AgentId::Claude, names: vec!["github".into(), "linear".into()] }]
    );
    // The switch: stored, and used from the next process.
    let set = FoldersSetParams { id: "f000000000001".into(), mcp: Some(false), ..Default::default() };
    let off = host.folders_set(&set).await.unwrap();
    assert!(!off.mcp);
    assert_eq!(off.mcp_seen.len(), 1, "what threads reported stays");
}

#[tokio::test]
async fn drafts_reach_the_other_connections_and_go_when_sent() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let me = host.hub.test_subscriber(Caps::default());
    let other = host.hub.test_subscriber(Caps::default());
    let (id, _generation, _cmds) = host.test_thread(AgentId::Claude);
    let set = |text: &str, rev: u64| DraftSetParams {
        key: id.clone(),
        text: text.into(),
        images: vec![],
        rev,
        by: Some(Origin::launcher()),
    };
    assert_eq!(host.draft_set(set("Fix the", 0), vec![], me).unwrap(), 1);
    assert!(host.hub.test_lines(me).is_empty(), "the writer isn't told");
    assert!(host.hub.test_lines(other).iter().any(|l| l.contains("draft.changed")));
    let conflict = host.draft_set(set("Fix it", 0), vec![], other).unwrap_err();
    assert_eq!(conflict.code, ErrorCode::Conflict);
    assert_eq!(conflict.conflict_draft().map(|d| (d.text, d.rev)), Some(("Fix the".into(), 1)));
    host.thread_send(send(&id, "Fix the build", None), "test").await.unwrap();
    let draft = host.draft_get(&id).unwrap().unwrap();
    assert_eq!((draft.text.as_str(), draft.rev), ("", 2), "sent: emptied everywhere");
    assert_eq!(host.history_list(None), ["Fix the build"], "a launcher's prompt is kept");
    let phone = ThreadSendParams { origin: Origin::phone("p", "Pixel"), ..send(&id, "from the phone", None) };
    host.thread_send(phone, "link").await.unwrap();
    assert_eq!(host.history_list(None), ["Fix the build"], "a phone's never is");
}
