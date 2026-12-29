// SPDX-License-Identifier: MPL-2.0

use super::*;

pub(super) fn agent_thread(id: &str) -> super::AgentThread {
    super::AgentThread {
        id: id.into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        title: "List the files here.".into(),
        state: super::agent::state::WORKING.into(),
        mode: super::agent::mode::ASK.into(),
        from_phone: true,
        updated: 1_795_000_000_000,
        asks: 1,
        summary: None,
        error: None,
        error_code: None,
        step: Some("Run command".into()),
        since: Some(1_794_999_990_000),
        plan: Some(vec![super::AgentPlanStep { text: "Read the tests".into(), status: "completed".into() }]),
        ..Default::default()
    }
}

pub(super) fn agent_item(seq: u64, text: &str) -> super::AgentItem {
    super::AgentItem {
        seq,
        id: format!("msg_01Ab:{seq}"),
        kind: super::agent::item::ASSISTANT.into(),
        when: 1_795_000_000_000 + seq,
        text: Some(text.into()),
        truncated: false,
        tool: None,
        ..Default::default()
    }
}

fn agent_ask() -> super::AgentAsk {
    super::AgentAsk {
        token: "0123456789abcdef0123456789abcdef".into(),
        thread: "a".repeat(32),
        thread_title: "Fix the build".into(),
        agent: "codex".into(),
        kind: super::agent::ask::COMMAND.into(),
        title: "Run command".into(),
        command: Some("cargo test".into()),
        diff: None,
        path: None,
        reason: Some("To check the fix.".into()),
        truncated: false,
        expires: 1_795_007_200_000,
        item: None,
        deny_stops: false,
    }
}

#[test]
fn agent_bodies_round_trip() {
    use super::{
        AgentAnswer, AgentAsked, AgentCancel, AgentCatalog, AgentCatalogAgent, AgentCatalogFolder,
        AgentEvent, AgentItems, AgentRead, AgentSend, AgentStart, AgentThreads, AgentTool, AgentWatch, agent,
        types,
    };
    let catalog = AgentCatalog {
        agents: vec![AgentCatalogAgent {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            login_hint: "claude auth login".into(),
            auth: Some("api_key".into()),
            ..Default::default()
        }],
        folders: vec![AgentCatalogFolder {
            id: "f0123456789ab".into(),
            label: "g7linux".into(),
            checkpoints: true,
            follow_remote: false,
            ..Default::default()
        }],
        push: false,
        add_folders: false,
    };
    assert!(catalog.is_valid());
    round_trip(types::AGENT_CATALOG, &catalog);
    // A catalog from before 0.1.31, with its own list of modes: read, the list skipped.
    let old = ciborium::Value::Map(vec![
        (ciborium::Value::Text("agents".into()), ciborium::Value::Array(vec![])),
        (
            ciborium::Value::Text("modes".into()),
            ciborium::Value::Array(vec![ciborium::Value::Text("supervised".into())]),
        ),
    ]);
    assert_eq!(old.deserialized::<AgentCatalog>().unwrap(), AgentCatalog::default());
    let thread = agent_thread(&"b".repeat(32));
    assert!(thread.is_valid());
    round_trip(types::AGENT_THREAD, &thread);
    round_trip(types::AGENT_THREADS, &AgentThreads { threads: vec![thread.clone()] });
    let mut tool = agent_item(2, "");
    tool.kind = agent::item::TOOL.into();
    tool.text = None;
    tool.tool = Some(AgentTool {
        name: "Bash".into(),
        title: "Run command".into(),
        detail: Some("ls -A".into()),
        status: agent::tool::OK.into(),
        output: Some("Cargo.toml\nsrc".into()),
        ..AgentTool::default()
    });
    let items = AgentItems {
        thread: thread.clone(),
        items: vec![agent_item(1, "Hi"), tool],
        more_before: false,
        asks: vec![agent_ask()],
        ..Default::default()
    };
    assert!(items.is_valid());
    round_trip(types::OK, &items);
    for event in [
        AgentEvent::state(thread.clone()),
        AgentEvent::delta(thread.id.clone(), 3, "msg_01Ab:0".into(), 12, "more".into()),
        AgentEvent::item(thread.id.clone(), agent_item(3, "Done.")),
        AgentEvent::done(thread.clone(), agent::outcome::DONE, "Done.".into()),
        AgentEvent::removed(thread.id.clone()),
    ] {
        assert!(event.is_valid(), "{event:?}");
        round_trip(types::AGENT_EVENT, &event);
    }
    let start = AgentStart {
        agent: "claude".into(),
        folder: "f0123456789ab".into(),
        prompt: "List the files here.".into(),
        mode: agent::mode::ASK.into(),
        ..Default::default()
    };
    assert!(start.is_valid());
    round_trip(types::AGENT_START, &start);
    round_trip(
        types::AGENT_SEND,
        &AgentSend { thread: thread.id.clone(), text: "Go on".into(), ..Default::default() },
    );
    round_trip(types::AGENT_CANCEL, &AgentCancel { thread: thread.id.clone() });
    round_trip(
        types::AGENT_READ,
        &AgentRead { thread: thread.id.clone(), before: Some(4), limit: Some(20), whole: true },
    );
    round_trip(types::AGENT_WATCH, &AgentWatch { thread: None });
    round_trip(
        types::AGENT_ANSWER,
        &AgentAnswer {
            token: "c".repeat(32),
            decision: agent::decision::ALLOW.into(),
            scope: None,
            message: None,
        },
    );
    round_trip(types::AGENT_ASK, &agent_ask());
    round_trip(
        types::AGENT_ASKED,
        &AgentAsked {
            token: "c".repeat(32),
            thread: thread.id,
            outcome: agent::asked::ALLOWED.into(),
            by_name: Some("guchu".into()),
            message: None,
        },
    );
}

#[test]
fn agent_ids_are_short_lowercase_hex_or_words() {
    use super::is_valid_agent_id;
    assert!(is_valid_agent_id("claude"));
    assert!(is_valid_agent_id("f0123456789ab"));
    assert!(is_valid_agent_id(&"a".repeat(40)));
    for bad in ["", "Claude", "f01/23", "../etc", "a b", "a.b", "a-b", &"a".repeat(41)] {
        assert!(!is_valid_agent_id(bad), "{bad}");
    }
}

#[test]
fn agent_requests_over_their_limits_are_invalid() {
    use super::{AgentAnswer, AgentRead, AgentSend, AgentStart, AgentWatch, agent};
    let start = |prompt: String, folder: &str, mode: &str| AgentStart {
        agent: "claude".into(),
        folder: folder.into(),
        prompt,
        mode: mode.into(),
        ..Default::default()
    };
    assert!(start("x".repeat(agent::MAX_PROMPT_BYTES), "f0123456789ab", "supervised").is_valid());
    assert!(!start("x".repeat(agent::MAX_PROMPT_BYTES + 1), "f0123456789ab", "supervised").is_valid());
    assert!(!start(String::new(), "f0123456789ab", "supervised").is_valid());
    assert!(!start("hi".into(), "/home/me", "supervised").is_valid());
    // A mode the PC doesn't offer is its call (DENIED), not a shape error.
    assert!(start("hi".into(), "f0123456789ab", "auto_edit").is_valid());
    assert!(!start("hi".into(), "f0123456789ab", "--dangerously").is_valid());
    assert!(!AgentSend { thread: "a".into(), text: "x".repeat(8193), ..Default::default() }.is_valid());
    assert!(!AgentRead { thread: "a".into(), before: None, limit: Some(0), whole: false }.is_valid());
    assert_eq!(AgentRead { thread: "a".into(), before: None, limit: Some(500), whole: false }.limit(), 200);
    assert_eq!(AgentRead { thread: "a".into(), before: None, limit: None, whole: false }.limit(), 50);
    assert!(!AgentWatch { thread: Some("A".into()) }.is_valid());
    let answer = |decision: &str| AgentAnswer {
        token: "a".repeat(32),
        decision: decision.into(),
        scope: None,
        message: None,
    };
    assert!(answer("allow").is_valid() && answer("deny").is_valid());
    assert!(!answer("allow_thread").is_valid());
}

#[test]
fn agent_text_is_cleaned_cut_and_flagged() {
    use super::{AgentEvent, AgentItems, agent};
    let mut item = agent_item(1, "");
    item.text = Some(format!("a\u{202E}b\u{1b}[31m\nc\td{}", "é".repeat(agent::MAX_ITEM_TEXT_BYTES)));
    let item = item.sanitized().unwrap();
    let text = item.text.as_deref().unwrap();
    assert!(text.starts_with("ab[31m\nc\td"), "{text:?}");
    assert!(text.len() <= agent::MAX_ITEM_TEXT_BYTES && item.truncated);

    let mut ask = agent_ask();
    ask.command = Some("x".repeat(agent::MAX_COMMAND_BYTES + 5));
    ask.thread_title = "line one\nline two".into();
    let ask = ask.sanitized().unwrap();
    assert!(ask.truncated && ask.command.as_ref().unwrap().len() == agent::MAX_COMMAND_BYTES);
    assert_eq!(ask.thread_title, "line oneline two");
    assert!(ask.is_valid());

    let mut bad = agent_ask();
    bad.kind = "sudo".into();
    assert!(bad.sanitized().is_none());

    // A page keeps the newest items, however large, and says there are
    // more: a page past a frame goes in parts.
    let big = "z".repeat(10_000);
    let items: Vec<_> = (1..=210).map(|seq| agent_item(seq, &big)).collect();
    let page = AgentItems { thread: agent_thread("abc"), items, ..Default::default() }.sanitized().unwrap();
    assert!(page.is_valid() && page.more_before);
    assert_eq!(page.items.last().unwrap().seq, 210);
    assert_eq!(page.items.len(), agent::MAX_PAGE_ITEMS);

    // What a page leaves out: in order and apart, with paths a phone may see.
    let file = |path: &str| super::AgentLeftFile { path: path.into(), adds: 2, dels: 1 };
    let run = |from, to, files| super::AgentLeftOut { from, to, steps: 3, files, ..Default::default() };
    let left_out = vec![
        run(20, 30, vec![file("/home/me/secret/a.rs"), file("src/b.rs"), file("")]),
        run(2, 9, (0..150).map(|n| file(&format!("src/{n}.rs"))).collect()),
        run(25, 40, Vec::new()),
        run(50, 45, Vec::new()),
        super::AgentLeftOut { steps: 0, ..run(60, 70, Vec::new()) },
    ];
    let page = AgentItems { thread: agent_thread("abc"), left_out, ..Default::default() };
    assert!(!page.is_valid());
    let page = page.sanitized().unwrap();
    assert!(page.is_valid());
    assert_eq!(page.left_out.iter().map(|l| (l.from, l.to)).collect::<Vec<_>>(), [(2, 9), (25, 40)]);
    let first = &page.left_out[0];
    assert_eq!((first.files.len(), first.more, first.adds, first.dels), (100, 50, 100, 50));
    let left_out = vec![run(20, 30, vec![file("/home/me/secret/a.rs"), file("src/b.rs"), file("")])];
    let page =
        AgentItems { thread: agent_thread("abc"), left_out, ..Default::default() }.sanitized().unwrap();
    let paths: Vec<&str> = page.left_out[0].files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!((paths, page.left_out[0].more), (vec!["a.rs", "src/b.rs"], 1));

    // A delta is never cut: its offsets would no longer add up.
    let long = AgentEvent::delta("abc".into(), 1, "m".into(), 0, "y".repeat(agent::MAX_DELTA_BYTES + 1));
    assert!(!long.is_valid() && long.sanitized().is_none());
    let mut other = agent_thread("abd");
    other.state = "paused".into();
    assert!(AgentEvent::state(other).sanitized().is_none());
    let mut wrong = AgentEvent::state(agent_thread("abc"));
    wrong.thread = "abd".into();
    assert!(!wrong.is_valid());
}

#[test]
fn agent_debug_never_shows_text_or_tokens() {
    use super::{AgentAnswer, AgentEvent, AgentSend, AgentStart};
    let ask = agent_ask();
    let shown = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        ask,
        agent_item(1, "secret words"),
        agent_thread("abc"),
        AgentEvent::delta("abc".into(), 1, "m".into(), 0, "secret words".into()),
        AgentStart {
            agent: "claude".into(),
            folder: "f1".into(),
            prompt: "secret words".into(),
            mode: "supervised".into(),
            ..Default::default()
        },
        AgentSend { thread: "abc".into(), text: "secret words".into(), ..Default::default() },
    );
    assert!(
        !shown.contains("secret") && !shown.contains("cargo test") && !shown.contains(&ask.token),
        "{shown}"
    );
    assert!(!shown.contains("List the files"), "{shown}");
    let answer =
        AgentAnswer { token: ask.token.clone(), decision: "allow".into(), scope: None, message: None };
    assert!(!format!("{answer:?}").contains(&ask.token));
}

/// An item with every field added with `agent.items2`.
fn agent_item2(seq: u64) -> super::AgentItem {
    use super::{AgentTool, agent};
    super::AgentItem {
        kind: agent::item::TOOL.into(),
        text: None,
        tool: Some(AgentTool {
            name: "Edit".into(),
            title: "Edit file".into(),
            detail: Some("-a\n+b".into()),
            status: agent::tool::OK.into(),
            output: None,
            class: Some(agent::tool_class::EDIT.into()),
            path: Some("src/main.rs".into()),
            by_rule: true,
            review: None,
        }),
        turn: Some(2),
        end: Some(1_795_000_000_900),
        group: Some("toolu_01Parent".into()),
        ..agent_item(seq, "")
    }
}

/// Re-reads `body` as another type, as a receiver built from other code would.
fn read_as<A: serde::Serialize, B: serde::de::DeserializeOwned>(body: &A) -> B {
    let env = crate::Envelope::new(super::types::AGENT_EVENT, body).unwrap();
    crate::Envelope::from_cbor(&env.to_cbor()).unwrap().body::<B>().unwrap()
}

#[test]
fn agent_items2_fields_round_trip_and_keep_their_limits() {
    use super::{AgentAsk, AgentEvent, AgentItems, agent, types};
    let tool = agent_item2(2);
    let mut answer = agent_item(3, "Done.");
    answer.turn = Some(2);
    answer.phase = Some(agent::phase::FINAL.into());
    answer.end = Some(1_795_000_001_000);
    let mut denial = agent_item(4, "Use the test runner instead.");
    denial.kind = agent::item::USER.into();
    denial.deny_of = Some("toolu_01Edit".into());
    let mut thinking = agent_item(5, "**Reading the tests**");
    thinking.kind = agent::item::REASONING.into();
    let ask = AgentAsk { item: Some("toolu_01Edit".into()), ..agent_ask() };
    let page = AgentItems {
        thread: agent_thread(&"b".repeat(32)),
        items: vec![tool.clone(), answer.clone(), denial.clone(), thinking.clone()],
        more_before: false,
        asks: vec![ask.clone()],
        ..Default::default()
    };
    assert!(page.is_valid());
    assert_eq!(page.clone().sanitized().unwrap(), page, "nothing to clean");
    round_trip(types::OK, &page);
    let event = AgentEvent::item("b".repeat(32), tool.clone());
    assert!(event.is_valid());
    round_trip(types::AGENT_EVENT, &event);

    // A later word is absent here, not a reason to drop the item.
    let mut later = answer.clone();
    later.phase = Some("closing_remarks".into());
    let mut later_tool = tool.clone();
    later_tool.tool.as_mut().unwrap().class = Some("notebook".into());
    assert!(later.is_valid() && later_tool.is_valid());
    assert_eq!(later.sanitized().unwrap().phase, None);
    assert_eq!(later_tool.sanitized().unwrap().tool.unwrap().class, None);
    let mut long_word = answer.clone();
    long_word.phase = Some("x".repeat(agent::MAX_WORD_BYTES + 1));
    assert!(!long_word.is_valid());

    // Fields that don't belong to the kind go; turn 0 is no turn.
    let mut odd = tool.clone();
    odd.phase = Some(agent::phase::FINAL.into());
    odd.deny_of = Some("toolu_01Edit".into());
    odd.turn = Some(0);
    let odd = odd.sanitized().unwrap();
    assert_eq!((odd.phase, odd.deny_of, odd.turn), (None, None, None));

    // An id that names another item is whole or absent: never cut.
    let mut long_ref = denial.clone();
    long_ref.deny_of = Some("d".repeat(agent::MAX_ITEM_ID_BYTES + 1));
    long_ref.group = Some("g\u{202E}1".into());
    assert!(!long_ref.is_valid());
    let long_ref = long_ref.sanitized().unwrap();
    assert_eq!(long_ref.deny_of, None);
    assert_eq!(long_ref.group.as_deref(), Some("g1"));
    let mut bad_ask = ask.clone();
    bad_ask.item = Some("x".repeat(97));
    assert!(!bad_ask.is_valid());
    assert_eq!(bad_ask.sanitized().unwrap().item, None);
}

#[test]
fn a_tool_path_never_leaves_the_folder() {
    use super::agent;
    let path_of = |path: &str| {
        let mut item = agent_item2(2);
        item.tool.as_mut().unwrap().path = Some(path.into());
        let item = item.sanitized().unwrap();
        (item.tool.unwrap().path, item.truncated)
    };
    assert_eq!(path_of("src/main.rs"), (Some("src/main.rs".into()), false));
    assert_eq!(path_of("/home/me/.ssh/config"), (Some("config".into()), false));
    assert_eq!(path_of("~/notes/plan.md"), (Some("plan.md".into()), false));
    assert_eq!(path_of("C:\\Users\\me\\a.txt"), (Some("a.txt".into()), false));
    assert_eq!(path_of("../../etc/passwd"), (Some("passwd".into()), false));
    assert_eq!(path_of("…/me/Code/other/notes.md"), (Some("notes.md".into()), false));
    assert_eq!(path_of("src/\u{202E}gnp.rs\n"), (Some("src/gnp.rs".into()), false));
    assert_eq!(path_of("/"), (None, false));
    let deep = format!("{}/last.rs", "d".repeat(agent::MAX_TOOL_PATH_BYTES));
    let (cut, truncated) = path_of(&deep);
    let cut = cut.unwrap();
    assert!(truncated && cut.len() <= agent::MAX_TOOL_PATH_BYTES, "{}", cut.len());
    assert!(cut.starts_with('…') && cut.ends_with("/last.rs"));
    let mut over = agent_item2(2);
    over.tool.as_mut().unwrap().path = Some(deep);
    assert!(!over.is_valid());
    // A request's path too.
    let ask = super::AgentAsk { path: Some("/home/me/app/src/lib.rs".into()), ..agent_ask() };
    let ask = ask.sanitized().unwrap();
    assert_eq!((ask.path.as_deref(), ask.truncated), (Some("lib.rs"), false));
}

#[test]
fn a_reasoning_item_is_a_tool_step_for_an_older_phone() {
    use super::{AgentItem, AgentItems, agent};
    let mut thinking = agent_item(5, "**Reading the tests** first.");
    thinking.kind = agent::item::REASONING.into();
    thinking.turn = Some(1);
    let open = thinking.clone().for_legacy();
    assert_eq!(open.kind, agent::item::TOOL);
    assert_eq!((open.seq, open.id.as_str(), open.text.as_deref()), (5, thinking.id.as_str(), None));
    let tool = open.tool.as_ref().unwrap();
    assert_eq!((tool.name.as_str(), tool.title.as_str()), ("reasoning", "Thinking"));
    assert_eq!(tool.status, agent::tool::RUNNING);
    let ended = AgentItem { end: Some(1_795_000_000_100), ..thinking.clone() }.for_legacy();
    assert_eq!(ended.tool.unwrap().status, agent::tool::OK);
    let answer = agent_item(6, "Done.");
    assert_eq!(answer.clone().for_legacy(), answer, "other kinds are unchanged");

    // A 0.1.15 phone takes the page, which it wouldn't with the reasoning item in it.
    let page = |items: Vec<AgentItem>| AgentItems {
        thread: agent_thread(&"b".repeat(32)),
        items,
        ..Default::default()
    };
    let old: old::Items = read_as(&page(vec![thinking.clone(), agent_item2(6)]));
    assert!(!old.is_valid(), "a kind it doesn't know fails the whole page");
    let old: old::Items = read_as(&page(vec![thinking.for_legacy(), agent_item2(6)]));
    assert!(old.is_valid());
    assert_eq!(old.items[0].kind, "tool");
    assert_eq!(old.items[1].tool.as_ref().unwrap().status, "ok");
}

#[test]
fn older_peers_read_the_new_fields_as_nothing_and_the_other_way_round() {
    use super::{AgentAnswer, AgentAsk, AgentAsked, AgentItem, agent};
    // A 0.1.15 phone decodes every new field away.
    let item = agent_item2(2);
    let seen: old::Item = read_as(&item);
    assert!(seen.is_valid());
    assert_eq!(seen.tool.unwrap().name, "Edit");
    let seen: old::Ask = read_as(&AgentAsk { item: Some("toolu_01".into()), ..agent_ask() });
    assert_eq!(seen.token, agent_ask().token);
    let asked = AgentAsked {
        token: "c".repeat(32),
        thread: "a".repeat(32),
        outcome: agent::asked::DENIED.into(),
        by_name: Some("Pixel".into()),
        message: Some("Use the test runner.".into()),
    };
    let seen: old::Asked = read_as(&asked);
    assert_eq!(seen.outcome, "denied");
    // A 0.1.15 PC reads a denial with a message as a plain denial.
    let answer = AgentAnswer {
        token: "c".repeat(32),
        decision: agent::decision::DENY.into(),
        scope: None,
        message: Some("Not that one.".into()),
    };
    let seen: old::Answer = read_as(&answer);
    assert_eq!(seen.decision, "deny");

    // What an older PC sends reads here with the new fields absent.
    let from_old: AgentItem = read_as(&old::Item {
        seq: 3,
        id: "msg_01:3".into(),
        kind: "assistant".into(),
        when: 1,
        text: Some("Hi".into()),
        truncated: false,
        tool: None,
    });
    assert!(from_old.is_valid());
    assert_eq!((from_old.turn, from_old.phase, from_old.end), (None, None, None));
    assert_eq!((from_old.group, from_old.deny_of), (None, None));
}

#[test]
fn deny_messages_go_with_a_denial_only_and_within_their_limit() {
    use super::{AgentAnswer, AgentAsked, agent, clean_deny_message, types};
    let deny = |message: Option<String>| AgentAnswer {
        token: "a".repeat(32),
        decision: agent::decision::DENY.into(),
        scope: None,
        message,
    };
    assert!(deny(None).is_valid());
    assert!(deny(Some("Run the tests first.".into())).is_valid());
    assert!(deny(Some("x".repeat(agent::MAX_DENY_MESSAGE_BYTES))).is_valid());
    assert!(!deny(Some("x".repeat(agent::MAX_DENY_MESSAGE_BYTES + 1))).is_valid());
    assert!(!deny(Some(String::new())).is_valid());
    let allow = AgentAnswer { decision: agent::decision::ALLOW.into(), ..deny(Some("why".into())) };
    assert!(!allow.is_valid(), "a message goes with deny only");
    round_trip(types::AGENT_ANSWER, &deny(Some("Line one\nline two".into())));

    assert_eq!(clean_deny_message("a\u{202E}b\u{7}\nc\td").as_deref(), Some("ab\nc\td"));
    assert_eq!(clean_deny_message(" \n\u{2066}\t"), None);
    assert_eq!(clean_deny_message(&"é".repeat(1500)).unwrap().len(), 2000);

    let asked = |outcome: &str, message: &str| AgentAsked {
        token: "c".repeat(32),
        thread: "a".repeat(32),
        outcome: outcome.into(),
        by_name: Some("Pixel".into()),
        message: Some(message.into()),
    };
    let denied = asked(agent::asked::DENIED, "Use\u{202E} the runner.").sanitized().unwrap();
    assert_eq!(denied.message.as_deref(), Some("Use the runner."));
    round_trip(types::AGENT_ASKED, &denied);
    assert_eq!(asked(agent::asked::ALLOWED, "why").sanitized().unwrap().message, None);
    assert_eq!(asked(agent::asked::DENIED, " ").sanitized().unwrap().message, None);
    assert!(!asked(agent::asked::DENIED, &"x".repeat(2001)).is_valid());
    let shown = format!("{:?} {:?}", deny(Some("secret words".into())), denied);
    assert!(!shown.contains("secret") && !shown.contains("runner"), "{shown}");
}

#[test]
fn a_reviewed_step_and_a_deny_that_stops_round_trip_and_keep_their_limits() {
    use super::{AgentAsk, AgentItems, AgentToolReview, agent, types};
    let mut tool = agent_item2(2);
    let review = AgentToolReview {
        status: agent::review::APPROVED.into(),
        risk: Some("low".into()),
        rationale: Some("The user asked for this exact request.".into()),
    };
    tool.tool.as_mut().unwrap().review = Some(review.clone());
    let ask = AgentAsk { deny_stops: true, ..agent_ask() };
    let page = AgentItems {
        thread: agent_thread(&"b".repeat(32)),
        items: vec![tool.clone()],
        asks: vec![ask.clone()],
        ..Default::default()
    };
    assert!(page.is_valid());
    assert_eq!(page.clone().sanitized().unwrap(), page, "nothing to clean");
    round_trip(types::OK, &page);
    round_trip(types::AGENT_ASK, &ask);

    // Absent from an older PC, and never sent when there's nothing to say.
    let plain: AgentAsk = read_as(&agent_ask());
    assert!(!plain.deny_stops);
    let bytes = crate::Envelope::new(types::AGENT_ASK, &agent_ask()).unwrap().to_cbor();
    assert!(!bytes.windows(b"deny_stops".len()).any(|w| w == b"deny_stops"), "not sent when false");
    let bytes = crate::Envelope::new(types::OK, &agent_item2(2)).unwrap().to_cbor();
    assert!(!bytes.windows(b"review".len()).any(|w| w == b"review"), "not sent when absent");
    let seen: old::Ask = read_as(&ask);
    assert_eq!(seen.token, ask.token, "an older phone reads the ask");

    // A status this build doesn't know leaves the step without a review.
    let mut later = tool.clone();
    later.tool.as_mut().unwrap().review.as_mut().unwrap().status = "escalated".into();
    assert!(!later.is_valid());
    let cleaned = later.sanitized().unwrap();
    assert_eq!(cleaned.tool.unwrap().review, None, "the step stays");

    // Text is cleaned and cut; a risk that isn't a short word goes.
    let mut long = tool.clone();
    let r = long.tool.as_mut().unwrap().review.as_mut().unwrap();
    r.rationale = Some(format!("{}\u{202e}", "why ".repeat(400)));
    r.risk = Some("x".repeat(agent::MAX_WORD_BYTES + 1));
    assert!(!long.is_valid());
    let cleaned = long.sanitized().unwrap().tool.unwrap().review.unwrap();
    assert!(cleaned.rationale.as_ref().unwrap().len() <= agent::MAX_REVIEW_RATIONALE_BYTES);
    assert!(!cleaned.rationale.unwrap().contains('\u{202e}'));
    assert_eq!(cleaned.risk, None);
    assert_eq!(cleaned.status, agent::review::APPROVED);
    let shown = format!("{review:?}");
    assert!(!shown.contains("exact request"), "{shown}");
}

/// The agent bodies as G7 Link 0.1.14 and 0.1.15 read them.
mod old {
    use serde::{Deserialize, Serialize};

    const KINDS: &[&str] = &["user", "assistant", "tool", "notice"];

    #[derive(Debug, Serialize, Deserialize)]
    pub struct Tool {
        pub name: String,
        pub title: String,
        #[serde(default)]
        pub detail: Option<String>,
        pub status: String,
        #[serde(default)]
        pub output: Option<String>,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub struct Item {
        pub seq: u64,
        pub id: String,
        pub kind: String,
        pub when: u64,
        #[serde(default)]
        pub text: Option<String>,
        #[serde(default)]
        pub truncated: bool,
        #[serde(default)]
        pub tool: Option<Tool>,
    }

    impl Item {
        pub fn is_valid(&self) -> bool {
            self.seq >= 1
                && KINDS.contains(&self.kind.as_str())
                && self
                    .tool
                    .as_ref()
                    .is_none_or(|t| ["running", "ok", "error", "denied"].contains(&t.status.as_str()))
        }
    }

    #[derive(Debug, Deserialize)]
    pub struct Items {
        pub items: Vec<Item>,
    }

    impl Items {
        pub fn is_valid(&self) -> bool {
            self.items.iter().all(Item::is_valid)
        }
    }

    #[derive(Debug, Deserialize)]
    pub struct Ask {
        pub token: String,
    }

    #[derive(Debug, Deserialize)]
    pub struct Answer {
        pub decision: String,
    }

    #[derive(Debug, Deserialize)]
    pub struct Asked {
        pub outcome: String,
    }
}
