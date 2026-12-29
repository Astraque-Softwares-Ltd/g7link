// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use g7_agents_render as render;

use super::timeline::inputs;
use super::*;
use crate::{
    AgentCheckpoint, AgentItem, AgentItemKind, AgentItemPhase, AgentPlanState, AgentThreadState, AgentTool,
    AgentToolClass, AgentToolStatus, AgentTurn, AgentTurnPaths, AgentVia,
};

fn item(seq: u64, kind: AgentItemKind, text: &str) -> AgentItem {
    AgentItem {
        seq,
        id: format!("i{seq}"),
        kind,
        when_ms: 1_000 * seq as i64,
        text: (!text.is_empty()).then(|| text.to_owned()),
        truncated: false,
        tool: None,
        turn: 1,
        phase: None,
        end_ms: None,
        group: None,
        deny_of: None,
        via: None,
        images: Vec::new(),
        plan_state: None,
        question: None,
        notice: None,
    }
}

/// A finished turn: the prompt, a command that ran, a denied edit and
/// the answer in two paragraphs.
fn finished_turn() -> Vec<AgentItem> {
    let tool = |seq, class, detail: &str, status| AgentItem {
        tool: Some(AgentTool {
            name: "Bash".into(),
            title: "Run command".into(),
            detail: Some(detail.into()),
            status,
            output: None,
            tool_class: Some(class),
            path: (class == AgentToolClass::Edit).then(|| "src/lib.rs".into()),
            by_rule: false,
            review: None,
        }),
        end_ms: Some(1_000 * seq as i64 + 2_500),
        ..item(seq, AgentItemKind::Tool, "")
    };
    vec![
        item(1, AgentItemKind::User, "Fix the test."),
        tool(2, AgentToolClass::Command, "cargo test", AgentToolStatus::Ok),
        tool(3, AgentToolClass::Edit, "-a\n+b\n+c", AgentToolStatus::Ok),
        AgentItem {
            phase: Some(AgentItemPhase::Final),
            end_ms: Some(9_000),
            ..item(4, AgentItemKind::Assistant, "Fixed.\n\nAll **green**.")
        },
    ]
}

fn keys(rows: &[AgentRow]) -> Vec<&str> {
    rows.iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn a_finished_turn_folds_behind_its_answer_as_the_render_crate_says() {
    let timeline = AgentTimeline::new();
    let rows = |open: Vec<String>| {
        timeline.rows(
            finished_turn(),
            vec![],
            AgentThreadState::Done,
            9_000,
            10_000,
            vec![],
            open,
            vec![],
            vec![],
            vec![],
        )
    };
    let closed = rows(vec![]);
    assert_eq!(keys(&closed), ["i:i1", "f:1", "b:i4:0", "b:i4:1", "c:1"]);
    match &closed[1].kind {
        AgentRowKind::Fold { worked_ms, hidden, open, .. } => {
            assert_eq!((*worked_ms, *open), (8_000, false));
            assert!(*hidden >= 1);
        }
        other => panic!("{other:?}"),
    }
    match &closed[3].kind {
        AgentRowKind::Block { block, index, last, phase } => {
            assert_eq!((*index, *last, *phase), (1, true, Some(AgentItemPhase::Final)));
            assert_eq!(block.text, "All green.");
            assert_eq!(block.spans.len(), 1);
            assert!(block.spans[0].style.strong);
        }
        other => panic!("{other:?}"),
    }
    match &closed[4].kind {
        AgentRowKind::Changes { files, adds, dels, .. } => {
            assert_eq!((files.len(), *adds, *dels), (1, 2, 1));
            assert_eq!(files[0].path, "src/lib.rs");
        }
        other => panic!("{other:?}"),
    }

    // Opened, the two steps show inside it as a group, and opened, the
    // group shows them one deeper.
    let open = rows(vec!["f:1".into()]);
    assert_eq!(keys(&open), ["i:i1", "f:1", "g:i2", "b:i4:0", "b:i4:1", "c:1"]);
    assert!(matches!(open[2].kind, AgentRowKind::Group { count: 2, failed: false, .. }));
    let open = rows(vec!["f:1".into(), "g:i2".into()]);
    let tool = open.iter().find(|row| row.key == "i:i3").expect("the edit inside the group");
    assert_eq!(tool.depth, 2);
    match &tool.kind {
        AgentRowKind::Tool { label, status, adds, dels, ms, .. } => {
            assert_eq!((label.tool_class, label.target.as_str()), (AgentToolClass::Edit, "src/lib.rs"));
            assert_eq!((*status, *adds, *dels, *ms), (AgentRowStatus::Ok, 2, 1, 2_500));
        }
        other => panic!("{other:?}"),
    }

    // The rows are the render crate's, field for field.
    let items = finished_turn();
    let direct = render::Timeline::new().rows(
        &inputs(&items, &[]),
        &render::Ctx {
            state: render::ThreadState::Done,
            state_since_ms: 9_000,
            now_ms: 10_000,
            marks: &[],
            open: &["f:1".to_owned(), "g:i2".to_owned()],
            turns: &[],
            left_out: &[],
        },
    );
    assert_eq!(open, direct.into_iter().map(AgentRow::from).collect::<Vec<_>>());
}

#[test]
fn text_still_arriving_shows_as_an_open_block_and_the_live_line_waits_for_it() {
    let timeline = AgentTimeline::new();
    let prompt = vec![item(1, AgentItemKind::User, "Fix the test.")];
    let starting = timeline.rows(
        prompt.clone(),
        vec![],
        AgentThreadState::Working,
        1_000,
        3_000,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(keys(&starting), ["i:i1", "live"]);
    assert!(matches!(
        starting[1].kind,
        AgentRowKind::Live { label: AgentLiveLabel::Starting, since_ms: 1_000, .. }
    ));

    let arriving = |text: &str| AgentStreaming {
        item_id: "m2".into(),
        seq: 2,
        kind: AgentItemKind::Assistant,
        text: text.into(),
    };
    let rows = timeline.rows(
        prompt.clone(),
        vec![arriving("First.\n\nSecond, so f")],
        AgentThreadState::Working,
        1_000,
        3_000,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(keys(&rows), ["i:i1", "b:m2:0", "b:m2:1"], "no live line while text arrives");
    match &rows[2].kind {
        AgentRowKind::Block { block, .. } => assert!(block.open),
        other => panic!("{other:?}"),
    }
    assert_eq!(rows[2].turn, 1, "it takes the turn of the item before it");

    // A request waiting on a step: the step asks, and no live line.
    let mut items = prompt;
    items.push(AgentItem {
        tool: Some(AgentTool {
            name: "Bash".into(),
            title: "Run command".into(),
            detail: Some("rm -rf target".into()),
            status: AgentToolStatus::Running,
            output: None,
            tool_class: Some(AgentToolClass::Command),
            path: None,
            by_rule: false,
            review: None,
        }),
        ..item(2, AgentItemKind::Tool, "")
    });
    let marks = vec![AgentMark { item_id: "i2".into(), kind: AgentMarkKind::Waiting, by: String::new() }];
    let rows = timeline.rows(
        items,
        vec![],
        AgentThreadState::Waiting,
        1_000,
        3_000,
        marks,
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(keys(&rows), ["i:i1", "i:i2", "m:i2"]);
    assert!(matches!(rows[1].kind, AgentRowKind::Tool { status: AgentRowStatus::Asking, .. }));
    assert!(matches!(rows[2].kind, AgentRowKind::Mark { kind: AgentMarkKind::Waiting, .. }));
}

#[test]
fn a_step_the_pcs_rule_allowed_says_so_rather_than_where() {
    let allowed_on_pc = vec![
        AgentMark { item_id: "i2".into(), kind: AgentMarkKind::Allowed, by: "Desktop".into() },
        AgentMark { item_id: "i3".into(), kind: AgentMarkKind::Allowed, by: "Desktop".into() },
    ];
    let open = vec!["f:1".into(), "g:i2".into()];
    let mut items = finished_turn();
    if let Some(tool) = items[1].tool.as_mut() {
        tool.by_rule = true;
    }
    let rows = AgentTimeline::new().rows(
        items,
        vec![],
        AgentThreadState::Done,
        9_000,
        10_000,
        allowed_on_pc,
        open,
        vec![],
        vec![],
        vec![],
    );
    let marks: Vec<(&str, AgentMarkKind)> = rows
        .iter()
        .filter_map(|row| match &row.kind {
            AgentRowKind::Mark { kind, .. } => Some((row.key.as_str(), *kind)),
            _ => None,
        })
        .collect();
    assert_eq!(marks, [("m:i2", AgentMarkKind::Rule), ("m:i3", AgentMarkKind::Allowed)]);
}

#[test]
fn a_step_the_agents_reviewer_approved_says_so_while_it_shows() {
    let review = |status| Some(crate::AgentToolReview { status, risk: Some("low".into()), rationale: None });
    let mut items = finished_turn();
    items[1].tool.as_mut().unwrap().review = review(crate::AgentReviewStatus::Approved);
    items[2].tool.as_mut().unwrap().review = review(crate::AgentReviewStatus::Denied);
    let marks = |open: Vec<String>| {
        let rows = AgentTimeline::new().rows(
            items.clone(),
            vec![],
            AgentThreadState::Done,
            9_000,
            10_000,
            vec![],
            open,
            vec![],
            vec![],
            vec![],
        );
        rows.iter()
            .filter_map(|row| match &row.kind {
                AgentRowKind::Mark { kind, .. } => Some((row.key.clone(), *kind)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(marks(vec!["f:1".into(), "g:i2".into()]), [("m:i2".to_owned(), AgentMarkKind::Reviewed)]);
    assert_eq!(marks(vec!["f:1".into()]), [], "a closed group keeps its steps' approvals inside");
}

#[test]
fn plans_questions_and_steered_messages_have_rows_of_their_own() {
    let mut steered = item(1, AgentItemKind::User, "And the logout.");
    steered.via = Some(AgentVia::Steer);
    let plan_file = AgentItem {
        tool: Some(AgentTool {
            name: "plan".into(),
            title: "Plan".into(),
            detail: None,
            status: AgentToolStatus::Ok,
            output: None,
            tool_class: Some(AgentToolClass::Plan),
            path: None,
            by_rule: false,
            review: None,
        }),
        ..item(2, AgentItemKind::Tool, "")
    };
    let mut plan = item(3, AgentItemKind::Plan, "1. Read the code\n2. Fix it");
    plan.plan_state = Some(AgentPlanState::Proposed);
    let question = |outcome, by_name: Option<&str>| crate::AgentItemQuestion {
        count: 2,
        secret: false,
        outcome,
        by_name: by_name.map(Into::into),
    };
    let mut asked = item(4, AgentItemKind::Question, "");
    asked.question = Some(question(None, None));
    let mut answered = item(5, AgentItemKind::Question, "Auth: OAuth");
    answered.question = Some(question(Some(crate::AgentQuestionOutcome::Answered), Some("Pixel")));
    let rows = AgentTimeline::new().rows(
        vec![steered, plan_file, plan, asked, answered],
        vec![],
        AgentThreadState::Waiting,
        1_000,
        3_000,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert!(rows.iter().all(|r| r.item_id != "i2"), "the plan file makes no row: {rows:?}");
    assert!(rows.iter().any(|r| matches!(r.kind, AgentRowKind::User { via: Some(AgentVia::Steer), .. })));
    assert!(
        rows.iter().any(|r| r.item_id == "i3"
            && matches!(r.kind, AgentRowKind::Plan { state: AgentPlanState::Proposed, .. }))
    );
    assert!(rows.iter().any(|r| r.item_id == "i4"
        && matches!(r.kind, AgentRowKind::Question { state: AgentQuestionState::Asked, count: 2, .. })));
    assert!(rows.iter().any(|r| r.item_id == "i5"
        && matches!(&r.kind, AgentRowKind::Question { state: AgentQuestionState::Answered, by, .. } if by == "Pixel")));

    // Opened again in a finished turn, from a PC that sends no state: its
    // answers say it was answered.
    let mut answered = item(2, AgentItemKind::Question, "Auth: OAuth");
    answered.end_ms = Some(2_500);
    let rows = AgentTimeline::new().rows(
        vec![item(1, AgentItemKind::User, "Fix it."), answered, item(3, AgentItemKind::Assistant, "Done.")],
        vec![],
        AgentThreadState::Done,
        1_000,
        9_000,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert!(
        rows.iter()
            .all(|r| !matches!(r.kind, AgentRowKind::Question { state: AgentQuestionState::Expired, .. })),
        "{rows:?}"
    );
}

#[test]
fn the_composer_finds_its_trigger_and_writes_the_pick() {
    let trigger = agent_trigger("see @src/ma".into(), 11).unwrap();
    assert_eq!(
        (trigger.kind, trigger.start, trigger.query.as_str()),
        (AgentTriggerKind::Mention, 4, "src/ma")
    );
    let applied = agent_trigger_apply("see @src/ma".into(), trigger, 11, "src/main.rs".into());
    assert!(applied.text.starts_with("see @src/main.rs"), "{}", applied.text);
    assert!(applied.cursor as usize >= "see @src/main.rs".len());
    assert_eq!(agent_mentions(applied.text).first().map(|m| m.start), Some(4));
    assert_eq!(agent_trigger("/rev".into(), 4).map(|t| t.kind), Some(AgentTriggerKind::Slash));
    assert!(agent_trigger("mail me@example.com".into(), 19).is_none(), "an address isn't a mention");
}

#[test]
fn a_reasoning_item_without_text_makes_no_row_of_its_own() {
    let items = vec![
        item(1, AgentItemKind::User, "Fix the test."),
        AgentItem { end_ms: None, ..item(2, AgentItemKind::Reasoning, "") },
    ];
    let rows = AgentTimeline::new().rows(
        items,
        vec![],
        AgentThreadState::Working,
        1_000,
        3_000,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(keys(&rows), ["i:i1", "live"]);
    assert!(matches!(rows[1].kind, AgentRowKind::Live { label: AgentLiveLabel::Thinking, .. }));
}

#[test]
fn the_typing_guard_holds_what_arrives_while_you_type() {
    let guard = AgentTypingGuard::new();
    guard.focus();
    guard.typed(10_000);
    guard.requests(vec!["t1".into()], 10_500);
    assert!(guard.held("t1".into()));
    assert_eq!(guard.idle_at_ms(), Some(11_500));
    guard.idle();
    assert!(!guard.held("t1".into()));
    assert_eq!(guard.idle_at_ms(), None);
    guard.typed(20_000);
    guard.requests(vec!["t1".into(), "t2".into()], 20_100);
    assert!(!guard.held("t1".into()), "seen before");
    assert!(guard.held("t2".into()));
    guard.blur();
    assert!(!guard.held("t2".into()));
    guard.typed(-5);
    guard.requests(vec!["t3".into()], -1);
    assert!(!guard.held("t3".into()), "not focused");
}

#[test]
fn an_edit_reads_as_a_diff() {
    let doc = agent_diff("-old line\n+new line\n context".into());
    assert_eq!((doc.adds, doc.dels, doc.more, doc.files.len()), (1, 1, false, 1));
    let rows = &doc.files[0].rows;
    assert_eq!(
        rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
        [AgentDiffKind::Del, AgentDiffKind::Add, AgentDiffKind::Context]
    );
    assert!(rows.iter().all(|r| r.old_no == 0 && r.new_no == 0), "no hunk header, no numbers");
    assert!(!rows[1].marks.is_empty(), "the changed word is marked");
}

#[test]
fn rows_cross_the_boundary_intact_and_never_print_text() {
    fn round_trip<T>(value: T) -> T
    where
        T: uniffi::Lower<crate::UniFfiTag, FfiType = uniffi::RustBuffer>
            + uniffi::Lift<crate::UniFfiTag, FfiType = uniffi::RustBuffer>,
    {
        <T as uniffi::Lift<crate::UniFfiTag>>::try_lift(<T as uniffi::Lower<crate::UniFfiTag>>::lower(value))
            .unwrap()
    }
    let mut items = finished_turn();
    items[3].text = Some(
        "# secret\n\n| a | b |\n|---|--:|\n| [x](https://e.example) | `y` |\n\n```rust\nfn f() {}\n```"
            .into(),
    );
    let rows = AgentTimeline::new().rows(
        items,
        vec![],
        AgentThreadState::Done,
        9_000,
        10_000,
        vec![],
        vec!["f:1".into(), "g:i2".into(), "i:i2".into(), "i:i3".into(), "c:1:0".into()],
        vec![],
        vec![],
        vec![],
    );
    assert!(rows.len() > 10, "{rows:?}");
    assert!(
        rows.iter()
            .any(|r| matches!(&r.kind, AgentRowKind::Detail { of: AgentDetailOf::Diff { edits: 1, .. } }))
    );
    for row in &rows {
        assert_eq!(&round_trip(row.clone()), row);
        assert!(!format!("{row:?}").contains("secret"));
    }
    let doc = agent_diff("+secret".into());
    assert_eq!(round_trip(doc.clone()), doc);
    assert!(!format!("{doc:?}").contains("secret"));
}

#[test]
fn acts_restore_point_notes_and_diff_notes_reach_the_app() {
    let row = |kind: render::RowKind, acts: render::Acts| {
        AgentRow::from(render::Row {
            key: "k".into(),
            kind,
            turn: 2,
            depth: 0,
            item_id: "i1".into(),
            seq: 1,
            acts,
        })
    };
    let notice = || render::RowKind::Notice { text: "x".into(), notice: None };
    assert_eq!(row(notice(), render::Acts::default()).acts, None, "all hidden: nothing offered");
    let acts = render::Acts {
        fork: render::Act::On,
        rewind: render::Act::NoRestorePoint,
        edit: render::Act::LatestOnly,
        restore: render::Act::NotGit,
    };
    assert_eq!(
        row(notice(), acts).acts,
        Some(AgentActs {
            fork: AgentAct::On,
            rewind: AgentAct::NoRestorePoint,
            edit: AgentAct::LatestOnly,
            restore: AgentAct::NotGit,
        })
    );
    let recorded = render::RowKind::Changes {
        files: Vec::new(),
        adds: 3,
        dels: 1,
        more: 0,
        recorded: true,
        left: Vec::new(),
    };
    assert!(matches!(
        row(recorded, render::Acts::default()).kind,
        AgentRowKind::Changes { recorded: true, .. }
    ));
    let note = render::RowKind::ChangesNote {
        note: render::NoteKind::Missing,
        why: Some(render::CheckpointWhy::Large),
        count: 0,
    };
    assert!(matches!(
        row(note, render::Acts::default()).kind,
        AgentRowKind::ChangesNote {
            note: AgentChangesNote::Missing,
            why: Some(AgentCheckpointWhy::Large),
            count: 0
        }
    ));
    let unrecorded = render::RowKind::ChangesNote { note: render::NoteKind::Unrecorded, why: None, count: 4 };
    assert!(matches!(
        row(unrecorded, render::Acts::default()).kind,
        AgentRowKind::ChangesNote { note: AgentChangesNote::Unrecorded, why: None, count: 4 }
    ));

    let binary = agent_diff("diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n".into());
    assert_eq!(binary.files.first().and_then(|f| f.note), Some(AgentDiffNote::Binary));
    let cut = agent_diff("--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,3 @@\n a\n-b\n".into());
    assert_eq!(cut.files.first().and_then(|f| f.note), Some(AgentDiffNote::Truncated));
    let whole = agent_diff("--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b\n".into());
    assert_eq!(whole.files.first().and_then(|f| f.note), None);
}

#[test]
fn a_turns_restore_point_and_verdicts_reach_its_rows() {
    let turn = AgentTurn {
        turn: 1,
        prompt_seq: 1,
        last_seq: Some(4),
        started_ms: 1_000,
        ended_ms: Some(9_000),
        ended: None,
        checkpoint: Some(crate::AgentCheckpoint::Ready),
        why: None,
        files: 1,
        adds: 2,
        dels: 1,
        more_files: false,
        skipped: 0,
        can_fork: true,
        can_rewind: true,
    };
    let files = AgentTurnPaths {
        turn: 1,
        files: vec![crate::AgentTurnFile {
            path: "src/lib.rs".into(),
            status: Some(crate::AgentFileStatus::Modified),
            from: None,
            adds: 2,
            dels: 1,
            binary: false,
        }],
    };
    let rows = AgentTimeline::new().rows(
        finished_turn(),
        vec![],
        AgentThreadState::Done,
        9_000,
        10_000,
        vec![],
        vec![],
        vec![turn.clone()],
        vec![files],
        vec![],
    );
    assert!(
        rows.iter().any(|r| matches!(r.kind, AgentRowKind::Changes { recorded: true, adds: 2, dels: 1, .. }))
    );
    let user = rows.iter().find(|r| matches!(r.kind, AgentRowKind::User { .. })).expect("the message");
    let acts = user.acts.expect("acts on the message");
    assert_eq!((acts.fork, acts.rewind), (AgentAct::On, AgentAct::On));
    assert_ne!(acts.restore, AgentAct::On, "a phone never puts files back");

    let missing = AgentTurn {
        checkpoint: Some(crate::AgentCheckpoint::Missing),
        why: Some(AgentCheckpointWhy::Busy),
        ..turn
    };
    let rows = AgentTimeline::new().rows(
        finished_turn(),
        vec![],
        AgentThreadState::Done,
        9_000,
        10_000,
        vec![],
        vec![],
        vec![missing],
        vec![],
        vec![],
    );
    assert!(rows.iter().any(|r| matches!(
        r.kind,
        AgentRowKind::ChangesNote {
            note: AgentChangesNote::Missing,
            why: Some(AgentCheckpointWhy::Busy),
            ..
        }
    )));
}

#[test]
fn the_colours_of_labels_commands_output_and_paths_reach_the_app() {
    let tok = |len, class| render::Tok { len, class };
    let label = AgentToolLabel::from(render::ToolLabel {
        class: render::ToolClass::Edit,
        object: "src/secret.rs:4".into(),
        more: 0,
        toks: vec![
            tok(4, render::TokClass::Dir),
            tok(9, render::TokClass::File),
            tok(2, render::TokClass::Pos),
        ],
    });
    let classes: Vec<AgentTokClass> = label.toks.iter().map(|t| t.tok_class).collect();
    assert_eq!(classes, [AgentTokClass::Dir, AgentTokClass::File, AgentTokClass::Pos]);
    assert_eq!(label.toks.iter().map(|t| t.len).sum::<u32>(), 15, "the runs cover the target");

    let line = |text: &str, class| render::CodeLine { text: text.into(), toks: vec![tok(4, class)] };
    let command = AgentDetailOf::from(render::DetailOf::Command {
        text: "echo secret".into(),
        lines: vec![line("echo secret", render::TokClass::Function)],
    });
    assert!(matches!(&command, AgentDetailOf::Command { lines, .. } if lines.len() == 1));
    let output = AgentDetailOf::from(render::DetailOf::Output {
        text: "error: secret\nwarning: x\nok".into(),
        cut: false,
        lines: vec![
            line("error: secret", render::TokClass::Error),
            line("warning: x", render::TokClass::Warn),
            line("ok", render::TokClass::Ok),
        ],
    });
    let AgentDetailOf::Output { lines, .. } = &output else { panic!("{output:?}") };
    let classes: Vec<AgentTokClass> = lines.iter().map(|l| l.toks[0].tok_class).collect();
    assert_eq!(classes, [AgentTokClass::Error, AgentTokClass::Warn, AgentTokClass::Ok]);
    let plain =
        AgentDetailOf::from(render::DetailOf::Output { text: "x".into(), cut: true, lines: Vec::new() });
    assert!(matches!(&plain, AgentDetailOf::Output { lines, cut: true, .. } if lines.is_empty()));

    let style = AgentStyle::from(render::Style { code: true, path: true, ..Default::default() });
    assert!(style.code && style.path);
    let block = AgentBlock::from(render::Block {
        lang: "rust".into(),
        lang_guessed: true,
        text: "fn secret() {}".into(),
        ..Default::default()
    });
    assert!(block.lang_guessed);

    let shown = format!("{label:?} {command:?} {output:?} {block:?}");
    assert!(!shown.contains("secret") && !shown.contains("warning"), "{shown}");
}

// ---- What one update costs (run by hand) ----

/// About 1 KB of Markdown, different for each `n`.
fn prose(n: u64) -> String {
    format!(
        "## Step {n}\n\nThe worker in `src/worker_{n}.rs` held the lock while it **waited** for the \
         queue, so every caller behind it waited too. See [the notes](https://example.com/notes/{n}) for \
         how the queue is drained and why the order matters here.\n\n\
         - The lock is taken once, before the queue is read\n\
         - The queue is drained into a local list, *without* the lock\n\
         - Callers that come in between see the old list, which is still right\n\n\
         ```rust\nfn drain_{n}(queue: &Queue) -> Vec<Job> {{\n    let mut jobs = Vec::new();\n    \
         while let Some(job) = queue.pop() {{\n        jobs.push(job);\n    }}\n    jobs\n}}\n```\n\n\
         The test that failed now passes, and the two beside it that only passed by luck do so for a \
         reason. Nothing outside this file calls `drain_{n}` yet, so the change stays small. The next \
         step is to use it from the scheduler, where the same wait shows up under load.\n"
    )
}

/// A thread of `count` finished items of about 1 KB: prompts and answers
/// (every one of them shows), or, with `steps`, turns whose tool steps
/// sit behind their fold.
fn long_thread(count: u64, steps: bool) -> (Vec<AgentItem>, Vec<AgentTurn>) {
    let per_turn = if steps { 10 } else { 2 };
    let items: Vec<AgentItem> = (1..=count)
        .map(|seq| {
            let turn = ((seq - 1) / per_turn + 1) as u32;
            let end_ms = Some(1_000 * seq as i64 + 900);
            match (seq - 1) % per_turn {
                0 => AgentItem { turn, ..item(seq, AgentItemKind::User, &prose(seq)) },
                n if n == per_turn - 1 => AgentItem {
                    turn,
                    end_ms,
                    phase: Some(AgentItemPhase::Final),
                    ..item(seq, AgentItemKind::Assistant, &prose(seq))
                },
                _ => AgentItem {
                    turn,
                    end_ms,
                    tool: Some(AgentTool {
                        name: "Bash".into(),
                        title: "Run command".into(),
                        detail: Some(format!("cargo test -p worker_{seq}")),
                        status: AgentToolStatus::Ok,
                        output: Some(prose(seq)),
                        tool_class: Some(AgentToolClass::Command),
                        path: None,
                        by_rule: false,
                        review: None,
                    }),
                    ..item(seq, AgentItemKind::Tool, "")
                },
            }
        })
        .collect();
    let turns = (1..=items.last().map_or(0, |i| i.turn))
        .map(|turn| AgentTurn {
            turn,
            prompt_seq: u64::from(turn - 1) * per_turn + 1,
            last_seq: Some(u64::from(turn) * per_turn),
            started_ms: 1_000,
            ended_ms: Some(9_000),
            ended: None,
            checkpoint: Some(AgentCheckpoint::Ready),
            why: None,
            files: 0,
            adds: 0,
            dels: 0,
            more_files: false,
            skipped: 0,
            can_fork: true,
            can_rewind: true,
        })
        .collect();
    (items, turns)
}

/// `value` as UniFFI writes it for the other side.
fn wire<T: uniffi::Lower<crate::UniFfiTag>>(value: T) -> Vec<u8> {
    let mut bytes = Vec::new();
    T::write(value, &mut bytes);
    bytes
}

fn unwire<T: uniffi::Lift<crate::UniFfiTag>>(bytes: &[u8]) -> T {
    T::try_read(&mut &bytes[..]).expect("what `wire` wrote")
}

fn median(mut times: Vec<std::time::Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1_000.0
}

/// What one update costs while text arrives, for threads of 50, 200 and
/// 1,000 items. The app's halves of the crossing (writing the arguments,
/// reading the rows) are timed as Rust does them: Kotlin is slower.
///
/// `cargo test -p g7link-ffi --release -- --ignored rows_cost --nocapture`
#[test]
#[ignore = "prints times; run by hand in release mode"]
fn rows_cost() {
    const UPDATES: usize = 40;
    for steps in [false, true] {
        for count in [50, 200, 1_000] {
            let (items, turns) = long_thread(count, steps);
            let last_turn = turns.last().map_or(1, |t| t.turn);
            let timeline = AgentTimeline::new();
            let (mut read, mut made, mut written, mut theirs) = (vec![], vec![], vec![], vec![]);
            let (mut bytes_in, mut bytes_out, mut bytes_changed, mut changed_rows) = (0, 0, 0, 0);
            let mut before: HashMap<String, AgentRow> = HashMap::new();
            let source = prose(count + 1).repeat(4);
            for update in 0..=UPDATES {
                let text = source[..source.floor_char_boundary(400 + update * 60)].to_owned();
                let streaming = vec![AgentStreaming {
                    item_id: "arriving".into(),
                    seq: count + 1,
                    kind: AgentItemKind::Assistant,
                    text,
                }];
                let small = wire(streaming.clone()).len() + wire(turns.clone()).len();
                let (held, held_turns) = (items.clone(), turns.clone());
                let at = std::time::Instant::now();
                let args = (wire(held), wire(streaming), wire(held_turns));
                let sent_in = at.elapsed();

                let at = std::time::Instant::now();
                let items: Vec<AgentItem> = unwire(&args.0);
                let streaming: Vec<AgentStreaming> = unwire(&args.1);
                let turns: Vec<AgentTurn> = unwire(&args.2);
                let read_in = at.elapsed();

                let at = std::time::Instant::now();
                let rows = timeline.rows(
                    items,
                    streaming,
                    AgentThreadState::Working,
                    1_000,
                    2_000_000 + 100 * update as i64,
                    vec![],
                    vec![],
                    turns,
                    vec![],
                    vec![],
                );
                let made_in = at.elapsed();

                let kept = rows.clone();
                let at = std::time::Instant::now();
                let out = wire(rows);
                let written_in = at.elapsed();

                let at = std::time::Instant::now();
                let taken: Vec<AgentRow> = unwire(&out);
                let taken_in = at.elapsed();
                assert!(taken == kept, "the rows cross whole");

                let changed: Vec<AgentRow> =
                    kept.iter().filter(|r| before.get(&r.key) != Some(*r)).cloned().collect();
                before = kept.into_iter().map(|r| (r.key.clone(), r)).collect();
                // The first one parses the whole thread: not what an update costs.
                if update == 0 {
                    continue;
                }
                read.push(read_in);
                made.push(made_in);
                written.push(written_in);
                theirs.push(sent_in + taken_in);
                bytes_in += args.0.len() + args.1.len() + args.2.len();
                bytes_out += out.len();
                changed_rows += changed.len();
                bytes_changed += small + wire(changed).len();
            }
            let (read, made, written, theirs) = (median(read), median(made), median(written), median(theirs));
            println!(
                "{count:>5} items, {}, turn {last_turn}, {} rows: read {read:.3} ms, rows() {made:.3} ms, \
                 write {written:.3} ms, the app's halves {theirs:.3} ms; rows() is {:.0}% of Rust's time, \
                 {:.0}% of all; {} KB in + {} KB out; only what \
                 changed ({} rows) {} KB, {:.0} times less",
                if steps { "steps folded" } else { "all shown" },
                before.len(),
                100.0 * made / (read + made + written),
                100.0 * made / (read + made + written + theirs),
                bytes_in / UPDATES / 1024,
                bytes_out / UPDATES / 1024,
                changed_rows / UPDATES,
                bytes_changed / UPDATES / 1024,
                (bytes_in + bytes_out) as f64 / bytes_changed as f64,
            );
        }
    }
}

#[test]
fn a_summary_is_read_aloud_without_its_code() {
    let summary =
        "## Done\n\nFixed [the retry](https://example.com) in `queue.rs`.\n\n```rust\nfn main() {}\n```";
    assert_eq!(agent_speakable(summary.into(), 200), "Done. Fixed the retry in queue.rs.");
    assert_eq!(agent_speakable("One. Two three.".into(), 10), "One.");
    assert_eq!(agent_speakable(String::new(), 200), "");
}

#[test]
fn a_long_turn_is_shown_without_its_steps_until_they_are_read() {
    let mut items = vec![item(1, AgentItemKind::User, "Fix them all.")];
    items.extend((2..=301).map(|seq| AgentItem {
        tool: finished_turn()[1].tool.clone(),
        ..item(seq, AgentItemKind::Tool, "")
    }));
    items.push(item(302, AgentItemKind::Assistant, "All fixed."));
    items.push(AgentItem { turn: 2, ..item(303, AgentItemKind::User, "Thanks") });
    let short = agent_items_shorten(items.clone(), vec![], AgentThreadState::Working, 40, vec![]);
    assert_eq!(short.drop, (2..=301).collect::<Vec<u64>>());
    assert_eq!((short.left_out.len(), short.left_out[0].steps), (1, 300));
    let held: Vec<AgentItem> = items.iter().filter(|i| !short.drop.contains(&i.seq)).cloned().collect();
    let rows = AgentTimeline::new().rows(
        held.clone(),
        vec![],
        AgentThreadState::Done,
        0,
        0,
        vec![],
        vec!["f:1".into()],
        vec![],
        vec![],
        short.left_out.clone(),
    );
    assert!(matches!(&rows[1].kind, AgentRowKind::Fold { left, .. } if *left == [2]));
    assert_eq!((rows[2].kind.clone(), rows[2].seq), (AgentRowKind::LeftOut { from: 2, steps: 300 }, 301));
    // The page read again changes nothing of it.
    let met = agent_items_meet(held, short.left_out.clone(), short.left_out.clone(), 1);
    assert_eq!(met, AgentKept { drop: vec![], left_out: short.left_out });
}
