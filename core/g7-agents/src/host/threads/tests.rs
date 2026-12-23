// SPDX-License-Identifier: MPL-2.0

use super::entry::summary_of;
use super::*;
use crate::host::agents::{ApprovalSpec, DenyReason, Step, ToolSpec, TurnEnd};
use crate::host::test_host;

fn command(text: &str) -> ApprovalSpec {
    ApprovalSpec {
        kind: ApprovalKind::Command,
        title: "Run command".into(),
        command: Some(text.into()),
        diff: None,
        path: None,
        reason: Some("Codex says why\u{1b}[0m".into()),
        tool_key: Some(format!("tool-{text}")),
        tool: Some(ToolSpec {
            name: "shell".into(),
            title: "Run command".into(),
            detail: Some(text.into()),
            kind: ApprovalKind::Command,
            command: Some(text.into()),
            diff: None,
            path: None,
            description: None,
            class: ToolClass::Command,
            group: None,
        }),
        deny_stops: false,
        phone: None,
    }
}

fn edit(path: &str) -> ApprovalSpec {
    ApprovalSpec {
        kind: ApprovalKind::Edit,
        title: format!("Edit {path}"),
        command: None,
        diff: Some("+a".into()),
        path: Some(path.into()),
        reason: None,
        tool_key: None,
        tool: None,
        deny_stops: false,
        phone: None,
    }
}

#[tokio::test]
async fn an_approval_is_single_use() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let rx = host.test_ask(&id, generation, command("touch a"));
    let pending = host.test_pending(&id);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].reason.as_deref(), Some("Codex says why[0m"), "control characters are stripped");
    assert_eq!(host.test_state(&id).state, State::Waiting);
    assert_eq!(host.test_state(&id).pending, 1);
    let token = pending[0].token.clone();
    assert!(is_valid_thread_id(&token));
    host.approval_answer(&token, Decision::Allow, Origin::launcher(), None).unwrap();
    assert_eq!(rx.await.unwrap(), Answer::Allow);
    assert_eq!(host.test_state(&id).state, State::Working);
    let again = host.approval_answer(&token, Decision::Deny, Origin::launcher(), None).unwrap_err();
    assert_eq!(again.code, ErrorCode::AlreadyAnswered);
    let unknown =
        host.approval_answer(&"0".repeat(32), Decision::Deny, Origin::launcher(), None).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_ninth_waiting_request_is_denied() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let mut waiting = Vec::new();
    for n in 0..MAX_PENDING_PER_THREAD {
        waiting.push(host.test_ask(&id, generation, command(&format!("cmd {n}"))));
    }
    let ninth = host.test_ask(&id, generation, command("one more"));
    assert_eq!(ninth.await.unwrap(), Answer::Deny(DenyReason::TooMany));
    assert_eq!(host.test_pending(&id).len(), MAX_PENDING_PER_THREAD);
    // The turn ending cancels every one of them.
    host.test_finish(&id, TurnEnd::done(None));
    for rx in waiting {
        assert_eq!(rx.await.unwrap(), Answer::Deny(DenyReason::Cancelled));
    }
    assert!(host.test_pending(&id).is_empty());
}

#[tokio::test]
async fn allow_for_the_thread_is_pc_only_and_covers_later_requests() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let first = host.test_ask(&id, generation, command("cargo test"));
    let same = host.test_ask(&id, generation, command("cargo test"));
    let other = host.test_ask(&id, generation, command("rm -rf target"));
    let token = host.test_pending(&id)[0].token.clone();
    let refused =
        host.approval_answer(&token, Decision::AllowThread, Origin::phone("p", "Pixel"), None).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Denied);
    host.approval_answer(&token, Decision::AllowThread, Origin::launcher(), None).unwrap();
    assert_eq!(first.await.unwrap(), Answer::Allow);
    assert_eq!(same.await.unwrap(), Answer::Allow, "a request already waiting that the rule covers");
    assert_eq!(host.test_pending(&id).len(), 1, "a different command still asks");
    let later = host.test_ask(&id, generation, command("cargo test"));
    assert_eq!(later.await.unwrap(), Answer::Allow);
    assert_eq!(host.test_pending(&id).len(), 1);
    let other_token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&other_token, Decision::Deny, Origin::phone("p", "Pixel"), None).unwrap();
    assert_eq!(other.await.unwrap(), Answer::Deny(DenyReason::User));

    let edit_a = host.test_ask(&id, generation, edit("a.txt"));
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::AllowThread, Origin::launcher(), None).unwrap();
    assert_eq!(edit_a.await.unwrap(), Answer::Allow);
    assert_eq!(host.test_ask(&id, generation, edit("b.txt")).await.unwrap(), Answer::Allow);
}

#[tokio::test]
async fn an_unanswered_request_expires_as_denied() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), 50);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let rx = host.test_ask(&id, generation, command("ls"));
    let token = host.test_pending(&id)[0].token.clone();
    assert_eq!(rx.await.unwrap(), Answer::Deny(DenyReason::Expired));
    assert_eq!(
        host.approval_answer(&token, Decision::Allow, Origin::launcher(), None).unwrap_err().code,
        ErrorCode::AlreadyAnswered
    );
    assert_eq!(host.test_state(&id).state, State::Working);
}

#[tokio::test]
async fn requests_from_an_old_session_are_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let rx = host.test_ask(&id, generation + 100, command("ls"));
    assert_eq!(rx.await.unwrap(), Answer::Deny(DenyReason::Cancelled));
    assert!(host.test_pending(&id).is_empty());
}

/// What was posted (`Approval`/`Done` with the command or summary) or
/// taken down, in order.
fn notes(rx: &mut mpsc::UnboundedReceiver<Note>) -> Vec<String> {
    let mut seen = Vec::new();
    while let Ok(note) = rx.try_recv() {
        seen.push(match note {
            Note::Approval { approval, .. } => format!("ask {}", approval.command.unwrap_or_default()),
            Note::ApprovalGone { .. } => "gone".to_owned(),
            Note::Done { summary, .. } => format!("done {summary}"),
            Note::Failed { .. } => "failed".to_owned(),
            Note::PhoneStarted { .. } => "started".to_owned(),
            Note::Removed { .. } => "removed".to_owned(),
            Note::Question { .. } => "question".to_owned(),
            Note::PlanReady { .. } => "plan".to_owned(),
            Note::LimitReset { agent, thread } => {
                format!("limit {} {}", agent.as_str(), thread.map(|t| t.id).unwrap_or_default())
            }
            Note::PhoneGit { device, .. } => format!("git {device}"),
            Note::PhoneScript { device, script, .. } => format!("script {device} {script}"),
            Note::PhoneAddedFolder { device, label, .. } => format!("folder {device} {label}"),
        });
    }
    seen
}

#[tokio::test]
async fn a_thread_on_screen_gets_no_needs_you_or_done_notification() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut rx) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let (other, other_generation, _other_cmds) = host.test_thread(AgentId::Codex);
    // G7 Link's page shows the thread while its window is active.
    let page = host.hub.test_viewer(ClientKind::Link, Some(&id));
    let _first = host.test_ask(&id, generation, command("pnpm exec tsc --noEmit"));
    let _second = host.test_ask(&id, generation, command("rg --files"));
    let _elsewhere = host.test_ask(&other, other_generation, command("ls"));
    assert_eq!(notes(&mut rx), ["removed", "ask ls"], "only the thread not on screen asks");
    assert_eq!(host.test_state(&id).state, State::Waiting, "the list and badge still change");
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::Allow, Origin::launcher(), None).unwrap();
    assert_eq!(notes(&mut rx), ["removed"], "the next request isn't posted either");
    host.test_finish(&id, TurnEnd::done(Some("Checked.".into())));
    assert_eq!(notes(&mut rx), ["gone", "removed"], "the turn ended with one still waiting");

    // The window lost focus: the next turn's request and end are posted.
    host.hub.test_view(page, None);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let _ask = host.test_ask(&id, generation, command("rg --files"));
    assert_eq!(notes(&mut rx), ["ask rg --files"]);
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::Deny, Origin::launcher(), None).unwrap();
    host.test_finish(&id, TurnEnd::done(Some("Stopped there.".into())));
    assert_eq!(notes(&mut rx), ["gone", "done Stopped there."]);
}

#[tokio::test]
async fn a_test_or_cli_connection_viewing_doesnt_count() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut rx) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    host.hub.test_viewer(ClientKind::Cli, Some(&id));
    let _ask = host.test_ask(&id, generation, command("ls"));
    assert_eq!(notes(&mut rx), ["ask ls"]);
    host.hub.test_viewer(ClientKind::Launcher, Some(&id));
    host.test_finish(&id, TurnEnd::done(Some("Listed.".into())));
    assert_eq!(notes(&mut rx), ["gone", "removed"], "the launcher shows it");
}

fn shown_on(device: &str, thread_id: &str) -> UiPresenceParams {
    UiPresenceParams {
        at_pc: false,
        locked: true,
        dnd: false,
        remote: vec![RemoteView {
            device_id: device.into(),
            device_name: "Pixel".into(),
            thread_id: Some(thread_id.to_owned()),
            session_id: None,
            pane: Some(Pane::Thread),
            dnd: false,
        }],
    }
}

#[tokio::test]
async fn a_thread_open_on_a_phone_gets_no_pc_notification_and_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut rx) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let (other, _, _other_cmds) = host.test_thread(AgentId::Codex);
    let link = host.hub.test_viewer(ClientKind::Link, None);
    host.ui_presence(true, link, serde_json::to_value(shown_on("p", &id)).unwrap()).unwrap();
    let _ask = host.test_ask(&id, generation, command("ls"));
    assert_eq!(notes(&mut rx), ["removed"], "the phone shows it");
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::Allow, Origin::phone("p", "Pixel"), None).unwrap();
    host.test_finish(&id, TurnEnd::done(Some("Listed.".into())));
    assert_eq!(notes(&mut rx), ["gone", "removed"], "no Done while the phone shows it");
    assert!(!host.test_state(&id).unread, "read on the phone");
    host.test_step(&other, Step::Notice("Checked.".into()));
    host.test_finish(&other, TurnEnd::done(Some("Elsewhere.".into())));
    assert_eq!(notes(&mut rx), ["done Elsewhere."], "a thread no phone shows");
    assert!(host.test_state(&other).unread);

    // The phone opens the other thread: it is read at once.
    host.ui_presence(true, link, serde_json::to_value(shown_on("p", &other)).unwrap()).unwrap();
    assert!(!host.test_state(&other).unread);
    // G7 Link's connection goes: the phone's view goes with it.
    let (third, generation, _cmds) = host.test_thread(AgentId::Codex);
    host.ui_presence(true, link, serde_json::to_value(shown_on("p", &third)).unwrap()).unwrap();
    let _ask = host.test_ask(&third, generation, command("ls"));
    assert_eq!(notes(&mut rx), ["removed"]);
    host.hub.lock().remove(&link);
    host.hub.lock_presence().closed(link);
    let _ask = host.test_ask(&third, generation, command("rg --files"));
    let token = host.test_pending(&third)[0].token.clone();
    host.approval_answer(&token, Decision::Allow, Origin::launcher(), None).unwrap();
    assert_eq!(notes(&mut rx), ["ask rg --files"], "no phone shows it now");
}

fn deny_saying(host: &Arc<Host>, token: &str, words: &str) -> Result<(), RpcError> {
    host.approval_answer(token, Decision::Deny, Origin::phone("p", "Pixel"), Some(words.to_owned()))
}

#[tokio::test]
async fn words_go_only_with_a_denial_and_within_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let _rx = host.test_ask(&id, generation, command("ls"));
    let token = host.test_pending(&id)[0].token.clone();
    let words = |w: &str| Some(w.to_owned());
    for (decision, message) in [
        (Decision::Allow, words("fine")),
        (Decision::AllowThread, words("fine")),
        (Decision::Deny, words("")),
        (Decision::Deny, words(&"x".repeat(MAX_DENY_MESSAGE + 1))),
        (Decision::Deny, words(" \u{1b}\u{202e}\n")),
    ] {
        let e = host.approval_answer(&token, decision, Origin::launcher(), message).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{decision:?}");
    }
    assert_eq!(host.test_pending(&id).len(), 1, "nothing was answered");
    deny_saying(&host, &token, &"é".repeat(MAX_DENY_MESSAGE / 2)).unwrap();
    assert!(host.test_pending(&id).is_empty());
}

#[tokio::test]
async fn claude_gets_the_words_with_the_denial_in_the_same_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut notes_rx) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let rx = host.test_ask(&id, generation, command("rm -rf build"));
    let asked = host.test_pending(&id)[0].clone();
    assert_eq!(asked.item_id.as_deref(), Some("tool-rm -rf build"));
    deny_saying(&host, &asked.token, " Use a temp dir\u{202e}. ").unwrap();
    assert_eq!(rx.await.unwrap(), Answer::DenySaying("Use a temp dir.".into()));
    assert_eq!(
        Answer::DenySaying("Use a temp dir.".into()).deny_message().as_deref(),
        Some("The user denied this and said: Use a temp dir.")
    );
    let items = host.test_items(&id).await;
    let said = items.last().unwrap();
    assert_eq!(said.kind, ItemKind::User);
    assert_eq!(said.text.as_deref(), Some("Use a temp dir."));
    assert_eq!(said.deny_of.as_deref(), Some("tool-rm -rf build"));
    assert_eq!(said.origin, Some(Origin::phone("p", "Pixel")));
    assert_eq!(said.turn, Some(1), "the turn goes on");
    assert_eq!(items[0].turn, Some(1));
    let state = host.test_state(&id);
    assert_eq!(state.state, State::Working);
    assert!(!notes(&mut notes_rx).iter().any(|n| n.starts_with("done") || n == "failed"));
}

#[tokio::test]
async fn codex_gets_the_words_as_the_next_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut notes_rx) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, mut cmds) = host.test_thread(AgentId::Codex);
    let rx = host.test_ask(&id, generation, command("rm -rf build"));
    let other = host.test_ask(&id, generation, command("ls"));
    let token = host.test_pending(&id)[0].token.clone();
    host.test_step(&id, Step::AssistantOpen { key: "m1".into() });
    deny_saying(&host, &token, "Use a temp dir").unwrap();
    assert_eq!(rx.await.unwrap(), Answer::DenySaying("Use a temp dir".into()));
    assert!(cmds.try_recv().is_err(), "the driver stops the turn itself");
    notes(&mut notes_rx);
    // The stopped turn ends: no end is reported, the words start the next.
    host.test_step(&id, Step::TurnEnded(TurnEnd::interrupted()));
    assert_eq!(other.await.unwrap(), Answer::Deny(DenyReason::Cancelled), "the stop took the other request");
    let SessionCmd::Send(input) = cmds.try_recv().unwrap() else { panic!("not a message") };
    assert_eq!(input.text, "Use a temp dir");
    let state = host.test_state(&id);
    assert_eq!((state.state, state.pending), (State::Working, 0));
    assert!(!notes(&mut notes_rx).iter().any(|n| n.starts_with("done") || n == "removed"));
    let items = host.test_items(&id).await;
    let said = items.last().unwrap();
    assert_eq!((said.kind, said.turn), (ItemKind::User, Some(2)));
    assert_eq!(said.deny_of.as_deref(), Some("tool-rm -rf build"));
    let open = items.iter().find(|i| i.id == "m1").unwrap();
    assert!(open.end_ms.is_some() && open.turn == Some(1), "the stopped turn's text was closed");
    let tool = items.iter().find(|i| i.id == "tool-rm -rf build").unwrap();
    assert_eq!(tool.tool.as_ref().unwrap().status, ToolStatus::Denied);
    assert!(tool.end_ms.is_some());
    // The next turn ends as any turn does.
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(Some("Used a temp dir.".into()))));
    assert_eq!(host.test_state(&id).state, State::Done);
}

#[tokio::test]
async fn stop_drops_words_waiting_for_the_next_turn() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, mut cmds) = host.test_thread(AgentId::Codex);
    let _rx = host.test_ask(&id, generation, command("rm -rf build"));
    let token = host.test_pending(&id)[0].token.clone();
    deny_saying(&host, &token, "Use a temp dir").unwrap();
    host.thread_interrupt(&id).unwrap();
    assert_eq!(cmds.try_recv().unwrap(), SessionCmd::Interrupt);
    host.test_step(&id, Step::TurnEnded(TurnEnd::interrupted()));
    assert!(cmds.try_recv().is_err(), "nothing more was sent");
    assert_eq!(host.test_state(&id).state, State::Interrupted);
    let items = host.test_items(&id).await;
    let notices: Vec<_> =
        items.iter().filter(|i| i.kind == ItemKind::Notice).map(|i| i.text.as_deref()).collect();
    assert_eq!(notices, [Some(REPLY_NOT_SENT)]);
    assert!(!items.iter().any(|i| i.kind == ItemKind::User && i.deny_of.is_some()));

    // A turn that fails meanwhile drops them too.
    let (id, generation, mut cmds) = host.test_thread(AgentId::Codex);
    let _rx = host.test_ask(&id, generation, command("ls"));
    let token = host.test_pending(&id)[0].token.clone();
    deny_saying(&host, &token, "No").unwrap();
    host.test_step(&id, Step::TurnEnded(TurnEnd::failed("usage_limit", "Usage limit reached")));
    assert!(cmds.try_recv().is_err());
    assert_eq!(host.test_state(&id).state, State::Failed);
    let items = host.test_items(&id).await;
    assert_eq!(items.last().unwrap().text.as_deref(), Some(REPLY_NOT_SENT));
}

#[tokio::test]
async fn a_step_allowed_by_a_rule_says_so_and_runs_from_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let ask = |text: &str, key: &str| ApprovalSpec { tool_key: Some(key.into()), ..command(text) };
    let first = host.test_ask(&id, generation, ask("cargo test", "t1"));
    let waiting = host.test_ask(&id, generation, ask("cargo test", "t2"));
    let other = host.test_ask(&id, generation, ask("ls", "t3"));
    let asked_at = host.test_items(&id).await[0].ts_ms;
    tokio::time::sleep(Duration::from_millis(20)).await;
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::AllowThread, Origin::launcher(), None).unwrap();
    assert_eq!(first.await.unwrap(), Answer::Allow);
    assert_eq!(waiting.await.unwrap(), Answer::Allow);
    let later = host.test_ask(&id, generation, ask("cargo test", "t4"));
    assert_eq!(later.await.unwrap(), Answer::Allow);
    let token = host.test_pending(&id)[0].token.clone();
    host.approval_answer(&token, Decision::Allow, Origin::phone("p", "Pixel"), None).unwrap();
    assert_eq!(other.await.unwrap(), Answer::Allow);
    let items = host.test_items(&id).await;
    let by_rule: Vec<(&str, bool, u32)> =
        items.iter().map(|i| (i.id.as_str(), i.tool.as_ref().unwrap().by_rule, i.rev)).collect();
    assert_eq!(by_rule, [("t1", false, 1), ("t2", true, 1), ("t3", false, 1), ("t4", true, 1)]);
    assert!(items[0].ts_ms > asked_at, "the clock starts when it was allowed");
    assert!(items.iter().all(|i| i.tool.as_ref().unwrap().status == ToolStatus::Running));
}

#[tokio::test]
async fn a_sub_agents_steps_name_the_step_they_ran_in() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, _generation, _cmds) = host.test_thread(AgentId::Claude);
    let task = ToolSpec { class: ToolClass::Agent, ..command("x").tool.unwrap() };
    host.test_step(&id, Step::ToolStart { key: "toolu_task".into(), tool: task.clone() });
    let inner = ToolSpec { group: Some(format!("toolu_task{}", "x".repeat(200))), ..task };
    host.test_step(&id, Step::ToolStart { key: "toolu_in".into(), tool: inner });
    let items = host.test_items(&id).await;
    assert_eq!(items[0].group, None);
    let group = items[1].group.as_deref().unwrap();
    assert!(group.starts_with("toolu_task") && group.len() == MAX_ITEM_ID, "cut as item ids are");
}

#[tokio::test]
async fn items_carry_their_turn_phase_and_end() {
    let dir = tempfile::tempdir().unwrap();
    let host = test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, _generation, _cmds) = host.test_thread(AgentId::Claude);
    for step in [
        Step::ReasoningOpen { key: "m:0".into() },
        Step::ReasoningDelta { key: "m:0".into(), text: "Look\u{202e} first.".into() },
        Step::ReasoningDone { key: "m:0".into(), text: String::new() },
        Step::AssistantOpen { key: "m:1".into() },
        Step::AssistantDelta { key: "m:1".into(), text: "I'll look.".into() },
        Step::AssistantPhase { key: "m:1".into(), phase: Phase::Interim },
        Step::AssistantDone { key: "m:1".into(), text: "I'll look.".into(), final_answer: false },
        Step::ToolStart { key: "t1".into(), tool: command("ls").tool.unwrap() },
        Step::ToolEnd { key: "t1".into(), status: ToolStatus::Ok, output: Some("a".into()) },
        Step::AssistantDone { key: "m2:0".into(), text: "Done.".into(), final_answer: false },
        Step::AssistantPhase { key: "m2:0".into(), phase: Phase::Final },
        Step::AssistantPhase { key: "m2:0".into(), phase: Phase::Interim },
        Step::ReasoningOpen { key: "m3:0".into() },
    ] {
        host.test_step(&id, step);
    }
    host.flush_deltas(&id);
    let items = host.test_items(&id).await;
    let summary: Vec<(ItemKind, u32, Option<Phase>, bool)> =
        items.iter().map(|i| (i.kind, i.rev, i.phase, i.end_ms.is_some())).collect();
    assert_eq!(
        summary,
        [
            (ItemKind::Reasoning, 1, None, true),
            (ItemKind::Assistant, 0, Some(Phase::Interim), true),
            (ItemKind::Tool, 1, None, true),
            (ItemKind::Assistant, 1, Some(Phase::Final), true),
            (ItemKind::Reasoning, 0, None, false),
        ],
        "a phase known before the end needs no update; one after is one; a later one is ignored"
    );
    assert!(items.iter().all(|i| i.turn == Some(1)));
    assert_eq!(items[0].text.as_deref(), Some("Look first."), "streamed thinking text, cleaned");
    assert_eq!(items[2].tool.as_ref().unwrap().class, Some(ToolClass::Command));
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    let items = host.test_items(&id).await;
    assert_eq!((items[4].rev, items[4].end_ms.is_some()), (1, true), "the turn's end closed the thinking");
    assert_eq!(host.test_state(&id).summary.as_deref(), Some("Done."), "the answer is the summary");
    // A client without `items2` reads thinking as steps.
    let read = ThreadReadParams { thread_id: id.clone(), ..Default::default() };
    let legacy = host.thread_read(read, crate::host::Caps::default()).await.unwrap().items;
    assert_eq!(legacy[0].kind, ItemKind::Tool);
    assert_eq!(legacy[0].tool.as_ref().unwrap().title, "Thinking");
    assert_eq!(legacy.len(), items.len());
}

#[test]
fn titles_and_summaries() {
    assert_eq!(title_of("\n  Fix the build\nthen test"), "Fix the build");
    assert_eq!(title_of(&"é".repeat(50)).len(), 80);
    assert_eq!(summary_of("Done.\n\n  All\tgood \u{202e}"), "Done. All good");
    assert_eq!(random_hex(16).len(), 32);
    assert!(is_valid_folder_id(&format!("f{}", random_hex(6))));
}
