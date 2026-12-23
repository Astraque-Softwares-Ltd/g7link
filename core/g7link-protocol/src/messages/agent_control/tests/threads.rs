// SPDX-License-Identifier: MPL-2.0
//! Threads and items as each phone takes them.

use super::*;

#[test]
fn a_thread_list_keeps_its_queued_text_whole_and_comes_in_parts() {
    use crate::lanes::{Paged, RPC_PART_TARGET};
    let long = "q".repeat(agent::MAX_QUEUED_TEXT_BYTES);
    let mut thread = full_thread();
    thread.queued =
        (0..agent::MAX_QUEUED).map(|i| AgentQueued { id: format!("{i:016x}"), ..queued(&long) }).collect();
    assert!(thread.is_valid());
    let threads: Vec<AgentThread> =
        (0..agent::MAX_THREADS).map(|i| AgentThread { id: format!("{i:032x}"), ..thread.clone() }).collect();
    let list = AgentThreads { threads }.sanitized();
    assert!(list.is_valid());
    assert!(list.threads.iter().flat_map(|t| &t.queued).all(|q| !q.truncated && q.text.len() == long.len()));
    // More than a frame holds: it goes in parts that each fit one.
    assert!(Envelope::new(types::OK, &list).unwrap().to_cbor().len() > crate::MAX_FRAME_LEN);
    let parts = list.clone().split(RPC_PART_TARGET);
    assert!(parts.len() > 1);
    for part in &parts {
        assert!(part.is_valid());
        assert!(Envelope::new(types::PART, part).unwrap().to_cbor().len() <= RPC_PART_TARGET);
    }
    let mut parts = parts.into_iter();
    let mut whole = parts.next().unwrap();
    parts.for_each(|part| whole.append(part));
    assert_eq!(whole, list);
    // One thread's page or event carries its queue whole.
    assert!(thread.clone().sanitized().unwrap().queued.iter().all(|q| !q.truncated));
    let mut six = thread.clone();
    six.queued.push(AgentQueued { id: "00000000000000ff".into(), ..queued("x") });
    assert!(!six.is_valid());
    assert_eq!(six.sanitized().unwrap().queued.len(), agent::MAX_QUEUED);
}

#[test]
fn words_a_build_doesnt_know_read_as_absent() {
    let mut user = AgentItem {
        seq: 1,
        id: "u:1".into(),
        kind: agent::item::USER.into(),
        text: Some("hi".into()),
        via: Some("teleport".into()),
        images: vec![image("/home/me/Pictures/shot.png"), AgentImage { id: "nope".into(), ..image("x") }],
        plan_state: Some(agent::plan_state::PROPOSED.into()),
        ..Default::default()
    };
    assert!(!user.is_valid(), "an image id that isn't one");
    let clean = user.clone().sanitized().unwrap();
    assert_eq!(clean.via, None);
    assert_eq!(clean.plan_state, None, "a plan state goes with a plan");
    assert_eq!(clean.images.len(), 1, "a bad id is left out");
    assert_eq!(clean.images[0].name, "shot.png", "a name, never a path");
    user.kind = agent::item::ASSISTANT.into();
    user.via = Some(agent::via::STEER.into());
    let clean = user.sanitized().unwrap();
    assert_eq!((clean.via, clean.images.len()), (None, 0), "via and images go with a user item");
    let asked = AgentItem {
        seq: 3,
        id: "q:3".into(),
        kind: agent::item::QUESTION.into(),
        question: Some(AgentItemQuestion {
            count: 9,
            secret: true,
            outcome: Some("forgotten".into()),
            by_name: Some("Pixel\u{1b}".into()),
        }),
        ..Default::default()
    };
    assert!(asked.is_valid());
    let question = asked.clone().sanitized().unwrap().question.unwrap();
    assert_eq!((question.count, question.outcome, question.by_name.as_deref()), (4, None, Some("Pixel")));
    let elsewhere = AgentItem { kind: agent::item::ASSISTANT.into(), ..asked };
    assert_eq!(elsewhere.sanitized().unwrap().question, None, "question state goes with a question");
    let plan = AgentItem {
        seq: 2,
        id: "p:2".into(),
        kind: agent::item::PLAN.into(),
        plan_state: Some("superseded".into()),
        ..Default::default()
    };
    assert!(plan.is_valid());
    assert_eq!(plan.sanitized().unwrap().plan_state, None);
    let long_word = AgentItem { via: Some("v".repeat(agent::MAX_WORD_BYTES + 1)), ..AgentItem::default() };
    assert!(!AgentItem { seq: 1, id: "a".into(), kind: "user".into(), ..long_word }.is_valid());
}

#[test]
fn a_phone_without_control_gets_what_it_knows() {
    let legacy = full_thread().for_legacy();
    assert_eq!(legacy.mode, agent::mode::OLD_SUPERVISED, "plan mode reads as supervised");
    let shown = keys(&legacy);
    for added in ["model", "effort", "answered_model", "queued", "queue_held", "context", "mcp", "asking"] {
        assert!(!shown.contains(&added.to_owned()), "{added} in {shown:?}");
    }
    let edits = AgentThread { mode: agent::mode::ACCEPT_EDITS.into(), ..full_thread() }.for_legacy();
    assert_eq!(edits.mode, agent::mode::OLD_AUTO_EDIT);
    for word in [agent::mode::ASK, agent::mode::AUTO, agent::mode::FULL] {
        let old = AgentThread { mode: word.into(), ..full_thread() }.for_legacy();
        assert_eq!(old.mode, agent::mode::OLD_SUPERVISED, "{word}");
    }

    let catalog = AgentCatalog {
        agents: vec![AgentCatalogAgent {
            id: "claude".into(),
            models: vec![model("opus")],
            can: vec!["plan".into()],
            modes: vec![agent::mode::ASK.into(), agent::mode::PLAN.into()],
            ..Default::default()
        }],
        folders: vec![AgentCatalogFolder {
            id: "f1".into(),
            modes: vec![AgentFolderMode { agent: "claude".into(), mode: agent::mode::FULL.into() }],
            ..Default::default()
        }],
        push: false,
        add_folders: false,
    }
    .for_legacy();
    assert_eq!(keys(&catalog.agents[0]), ["id", "name", "installed", "signed_in", "login_hint"]);
    assert!(catalog.folders[0].modes.is_empty());

    let plan = AgentItem {
        seq: 5,
        id: "p:5".into(),
        kind: agent::item::PLAN.into(),
        text: Some("1. Fix it".into()),
        plan_state: Some(agent::plan_state::PROPOSED.into()),
        ..Default::default()
    };
    let old = plan.clone().for_phone(true, false);
    assert_eq!(old.kind, agent::item::ASSISTANT);
    assert_eq!((old.text.as_deref(), old.plan_state), (Some("1. Fix it"), None));
    assert_eq!(plan.clone().for_phone(true, true), plan, "a phone with control gets it as it is");

    let mut asked = AgentItem {
        seq: 6,
        id: "q:6".into(),
        kind: agent::item::QUESTION.into(),
        text: Some("Auth method: OAuth".into()),
        ..Default::default()
    };
    let old = asked.clone().for_phone(true, false);
    let tool = old.tool.unwrap();
    assert_eq!((old.kind.as_str(), old.text), (agent::item::TOOL, None));
    assert_eq!((tool.name.as_str(), tool.title.as_str()), ("question", "Question"));
    assert_eq!(tool.status, agent::tool::RUNNING);
    asked.end = Some(1_795_000_000_100);
    assert_eq!(asked.clone().for_phone(false, false).tool.unwrap().status, agent::tool::OK);
    assert_eq!(asked.clone().for_phone(true, false).seq, 6, "its seq stays");
    asked.end = None;
    asked.question = Some(AgentItemQuestion {
        count: 2,
        secret: false,
        outcome: Some(agent::questioned::ANSWERED.into()),
        by_name: Some("Pixel".into()),
    });
    assert_eq!(asked.clone().for_phone(true, true), asked, "a phone with control gets it as it is");
    let old = asked.for_phone(true, false);
    assert_eq!((old.tool.unwrap().status.as_str(), old.question), (agent::tool::OK, None), "ended");

    let steered = AgentItem {
        seq: 7,
        id: "u:7".into(),
        kind: agent::item::USER.into(),
        text: Some("and the logout".into()),
        via: Some(agent::via::STEER.into()),
        images: vec![image("a.png")],
        ..Default::default()
    };
    let old = steered.for_phone(true, false);
    assert_eq!(keys(&old), ["seq", "id", "kind", "when", "text"]);
}

#[test]
fn the_plan_file_never_reaches_a_phone() {
    let write = AgentItem {
        seq: 3,
        id: "toolu_01Write".into(),
        kind: agent::item::TOOL.into(),
        tool: Some(AgentTool {
            name: "Write".into(),
            title: "Write /home/me/.claude/plans/fix-login.md".into(),
            detail: Some("# The plan\nsecret steps".into()),
            status: agent::tool::OK.into(),
            output: Some("written".into()),
            class: Some(agent::tool_class::PLAN.into()),
            path: Some("fix-login.md".into()),
            by_rule: false,
            review: None,
        }),
        ..Default::default()
    };
    for (items2, control) in [(true, true), (true, false), (false, false)] {
        let sent = write.clone().for_phone(items2, control);
        let tool = sent.tool.unwrap();
        assert_eq!(sent.seq, 3);
        assert_eq!((tool.name.as_str(), tool.title.as_str()), ("plan", "Plan"));
        assert_eq!((tool.detail, tool.output, tool.path), (None, None, None));
        assert_eq!(tool.class.as_deref(), control.then_some(agent::tool_class::PLAN));
        assert_eq!(tool.status, agent::tool::OK);
    }
}

#[test]
fn an_older_decoder_ignores_what_it_doesnt_know() {
    // The fields of a 0.1.16 phone's thread and item, as it decodes them.
    #[derive(Debug, serde::Deserialize)]
    #[allow(dead_code)]
    struct Phase1Thread {
        id: String,
        agent: String,
        folder: String,
        title: String,
        state: String,
        mode: String,
        #[serde(default)]
        from_phone: bool,
        updated: u64,
        #[serde(default)]
        asks: u32,
        #[serde(default)]
        plan: Option<Vec<serde::de::IgnoredAny>>,
    }
    #[derive(Debug, serde::Deserialize)]
    #[allow(dead_code)]
    struct Phase1Item {
        seq: u64,
        id: String,
        kind: String,
        when: u64,
        #[serde(default)]
        text: Option<String>,
    }
    let env = Envelope::new(types::AGENT_THREAD, &full_thread()).unwrap();
    let old: Phase1Thread = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(old.mode, "plan", "which is why a PC sends such a phone the legacy form");
    let item = AgentItem {
        seq: 1,
        id: "u:1".into(),
        kind: agent::item::USER.into(),
        via: Some(agent::via::QUEUE.into()),
        images: vec![image("a.png")],
        ..Default::default()
    };
    let env = Envelope::new(types::AGENT_EVENT, &item).unwrap();
    let old: Phase1Item = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(old.kind, "user");
}

#[test]
fn a_page_fits_the_phone_it_goes_to() {
    use crate::messages::AgentItems;
    let page = AgentItems {
        thread: full_thread(),
        items: vec![AgentItem {
            seq: 1,
            id: "p:1".into(),
            kind: agent::item::PLAN.into(),
            text: Some("1. Fix it".into()),
            ..Default::default()
        }],
        questions: vec![question(false), AgentQuestion { token: "e".repeat(32), ..question(true) }],
        ..Default::default()
    };
    assert!(page.is_valid());
    let page = page.sanitized().unwrap();
    let with = page.clone().for_phone(true, true);
    assert_eq!(with.questions[0].asks.len(), 1);
    assert!(with.questions[1].secret && with.questions[1].asks.is_empty(), "never a secret's asks");
    assert_eq!((with.thread.mode.as_str(), with.items[0].kind.as_str()), ("plan", "plan"));
    let without = page.for_phone(true, false);
    assert!(without.questions.is_empty());
    assert_eq!((without.thread.mode.as_str(), without.items[0].kind.as_str()), ("supervised", "assistant"));
    assert!(without.thread.queued.is_empty());
}
