// SPDX-License-Identifier: MPL-2.0

mod catalog;
mod requests;
mod threads;

use serde::de::DeserializeOwned;

use super::*;
use crate::{
    Envelope,
    messages::{
        AgentCatalog, AgentCatalogAgent, AgentCatalogFolder, AgentFolderMode, AgentItem, AgentSend,
        AgentStart, AgentThread, AgentThreads, AgentTool, types,
    },
};

const THREAD: &str = "0123456789abcdef0123456789abcdef";
const IMAGE: &str = "aaaabbbbccccddddeeeeffff00001111";
const QUEUED: &str = "0123456789abcdef";

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(t: &str, body: &T) {
    let env = Envelope::new(t, body).unwrap();
    let back = Envelope::from_cbor(&env.to_cbor()).unwrap();
    assert_eq!(&back.body::<T>().unwrap(), body);
}

/// The keys of `body` as it goes on the wire.
fn keys<T: Serialize>(body: &T) -> Vec<String> {
    let mut bytes = Vec::new();
    ciborium::into_writer(body, &mut bytes).unwrap();
    let value: ciborium::Value = ciborium::from_reader(bytes.as_slice()).unwrap();
    value.as_map().unwrap().iter().map(|(k, _)| k.as_text().unwrap().to_owned()).collect()
}

fn image(name: &str) -> AgentImage {
    AgentImage { id: IMAGE.into(), name: name.into(), bytes: 120_000, w: 1024, h: 768 }
}

fn model(id: &str) -> AgentModel {
    AgentModel {
        id: id.into(),
        name: "Opus".into(),
        note: Some("The most capable model.".into()),
        is_default: false,
        efforts: vec!["low".into(), "high".into(), "xhigh".into()],
        default_effort: Some("high".into()),
        images: true,
        short: true,
        exact: Some("Opus 5".into()),
    }
}

fn queued(text: &str) -> AgentQueued {
    AgentQueued {
        id: QUEUED.into(),
        text: text.into(),
        truncated: false,
        by_name: Some("Pixel".into()),
        images: vec![image("shot.png")],
        created: 1_795_000_000_000,
    }
}

fn full_thread() -> AgentThread {
    AgentThread {
        id: THREAD.into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        title: "Plan the login fix".into(),
        state: agent::state::WORKING.into(),
        mode: agent::mode::PLAN.into(),
        updated: 1_795_000_000_000,
        model: Some("claude-opus-4-5".into()),
        effort: Some("high".into()),
        answered_model: Some("claude-sonnet-4-5".into()),
        queued: vec![queued("Then run the tests.")],
        queue_held: true,
        context: Some(AgentContext { used: 120_000, max: 1_000_000 }),
        mcp: Some(AgentMcp { on: true, servers: 3, connected: 2, need_login: 1 }),
        asking: 1,
        ..Default::default()
    }
}

fn question(secret: bool) -> AgentQuestion {
    AgentQuestion {
        token: "ffff0000ffff0000ffff0000ffff0000".into(),
        thread: THREAD.into(),
        thread_title: "Plan the login fix".into(),
        agent: "codex".into(),
        item: "q:call_1".into(),
        secret,
        asks: vec![AgentQuestionAsk {
            id: "0".into(),
            header: "Auth method".into(),
            text: "Which sign-in should the app use?".into(),
            multi: false,
            other: true,
            secret,
            options: vec![
                AgentQuestionOption { label: "OAuth".into(), note: Some("Recommended".into()) },
                AgentQuestionOption { label: "Password".into(), note: None },
            ],
        }],
        created: 1_795_000_000_000,
        expires: 1_795_007_200_000,
    }
}

#[test]
fn control_bodies_round_trip() {
    let catalog = AgentCatalog {
        agents: vec![AgentCatalogAgent {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            login_hint: "claude auth login".into(),
            models: vec![model("opus"), AgentModel { is_default: true, ..model("default") }],
            can: agent::can::ALL.iter().map(|c| (*c).to_owned()).collect(),
            limits: vec![AgentLimit {
                window: "five_hour".into(),
                used_pct: Some(41),
                resets: Some(1_795_010_000_000),
                state: agent::limit_state::OK.into(),
            }],
            modes: ["auto", "ask", "accept_edits", "plan", "full"].map(str::to_owned).to_vec(),
            ..Default::default()
        }],
        folders: vec![AgentCatalogFolder {
            id: "f0123456789ab".into(),
            label: "g7linux".into(),
            modes: vec![
                AgentFolderMode { agent: "claude".into(), mode: agent::mode::FULL.into() },
                AgentFolderMode { agent: "codex".into(), mode: agent::mode::AUTO.into() },
            ],
            ..Default::default()
        }],
        push: false,
        add_folders: false,
    };
    assert!(catalog.is_valid());
    assert_eq!(catalog.clone().sanitized(), catalog, "nothing to clean");
    round_trip(types::AGENT_CATALOG, &catalog);
    assert!(keys(&catalog.agents[0].models[1]).contains(&"default".to_owned()));

    let thread = full_thread();
    assert!(thread.is_valid());
    assert_eq!(thread.clone().sanitized(), Some(thread.clone()));
    round_trip(types::AGENT_THREAD, &thread);

    let mut user = AgentItem {
        seq: 4,
        id: "u:4".into(),
        kind: agent::item::USER.into(),
        text: Some("Also check the logout.".into()),
        via: Some(agent::via::STEER.into()),
        images: vec![image("error.png")],
        ..Default::default()
    };
    let plan = AgentItem {
        seq: 5,
        id: "p:5".into(),
        kind: agent::item::PLAN.into(),
        text: Some("1. Read the code\n2. Fix it".into()),
        plan_state: Some(agent::plan_state::PROPOSED.into()),
        ..Default::default()
    };
    for item in [&user, &plan] {
        assert!(item.is_valid());
        assert_eq!(item.clone().sanitized().as_ref(), Some(item));
        round_trip(types::AGENT_EVENT, item);
    }
    user.via = Some(agent::via::QUEUE.into());
    round_trip(types::AGENT_EVENT, &user);

    let start = AgentStart {
        agent: "claude".into(),
        folder: "f0123456789ab".into(),
        prompt: "Plan the login fix".into(),
        mode: agent::mode::PLAN.into(),
        model: Some("my-own-model".into()),
        effort: Some("high".into()),
        images: vec![IMAGE.into()],
        custom_model: true,
        key: None,
    };
    assert!(start.is_valid() && start.uses_control());
    round_trip(types::AGENT_START, &start);
    let send = AgentSend {
        thread: THREAD.into(),
        text: String::new(),
        dispatch: Some(agent::dispatch::STEER.into()),
        images: vec![IMAGE.into()],
        key: None,
    };
    assert!(send.is_valid() && send.uses_control(), "an image needs no words");
    round_trip(types::AGENT_SEND, &send);

    let configure = AgentConfigure {
        thread: THREAD.into(),
        model: Some(String::new()),
        effort: Some("low".into()),
        mode: Some(agent::mode::PLAN.into()),
        custom_model: false,
    };
    assert!(configure.is_valid());
    round_trip(types::AGENT_CONFIGURE, &configure);
    let edit = AgentQueueChange {
        thread: THREAD.into(),
        id: QUEUED.into(),
        op: agent::queue_op::EDIT.into(),
        text: Some("Then run all the tests.".into()),
    };
    assert!(edit.is_valid());
    round_trip(types::AGENT_QUEUE, &edit);
    let implement = AgentImplement { thread: THREAD.into(), item: "p:5".into(), mode: None };
    assert!(implement.is_valid());
    round_trip(types::AGENT_IMPLEMENT, &implement);
    let in_full = AgentImplement { mode: Some(agent::mode::FULL.into()), ..implement.clone() };
    assert!(in_full.is_valid());
    round_trip(types::AGENT_IMPLEMENT, &in_full);
    assert!(!AgentImplement { mode: Some(agent::mode::PLAN.into()), ..implement.clone() }.is_valid());
    assert!(!AgentImplement { mode: Some("Full".into()), ..implement }.is_valid());

    let question = question(false);
    assert!(question.is_valid());
    assert_eq!(question.clone().sanitized(), Some(question.clone()));
    round_trip(types::AGENT_QUESTION, &question);
    let questioned = AgentQuestioned {
        token: question.token.clone(),
        thread: THREAD.into(),
        outcome: agent::questioned::ANSWERED.into(),
        by_name: Some("Pixel".into()),
    };
    assert!(questioned.is_valid());
    round_trip(types::AGENT_QUESTIONED, &questioned);
    let reply = AgentQuestionReply {
        token: question.token.clone(),
        answers: vec![AgentQuestionAnswer {
            id: "0".into(),
            labels: vec!["OAuth".into()],
            other: Some("With the device code flow".into()),
        }],
        dismiss: false,
    };
    assert!(reply.is_valid());
    round_trip(types::AGENT_REPLY, &reply);
    let dismiss = AgentQuestionReply { token: question.token.clone(), answers: Vec::new(), dismiss: true };
    assert!(dismiss.is_valid());
    round_trip(types::AGENT_REPLY, &dismiss);

    let files = AgentFilesRequest {
        thread: Some(THREAD.into()),
        folder: None,
        query: "src/ma".into(),
        limit: Some(8),
    };
    assert!(files.is_valid() && files.limit() == 8);
    round_trip(types::AGENT_FILES, &files);
    let hits = AgentFiles {
        files: vec![
            AgentFileHit { path: "src/main.rs".into(), dir: false },
            AgentFileHit { path: "src/".into(), dir: true },
        ],
        more: true,
    };
    assert!(hits.is_valid());
    assert_eq!(hits.clone().sanitized(), hits);
    round_trip(types::AGENT_FILES, &hits);

    let commands = AgentCommands {
        commands: vec![AgentCommand {
            name: "review".into(),
            note: Some("Review a pull request".into()),
            hint: Some("[pr]".into()),
            kind: agent::command_kind::COMMAND.into(),
        }],
    };
    assert!(commands.is_valid());
    assert_eq!(commands.clone().sanitized(), commands);
    round_trip(types::AGENT_COMMANDS, &commands);
    round_trip(
        types::AGENT_COMMANDS,
        &AgentCommandsRequest { agent: "codex".into(), folder: "f0123456789ab".into() },
    );

    let draft = AgentDraft {
        key: format!("{}f0123456789ab", agent::DRAFT_NEW_PREFIX),
        text: "Half a thought".into(),
        images: vec![image("a.jpg")],
        rev: 3,
        by_name: Some("guchu".into()),
    };
    assert!(draft.is_valid());
    round_trip(types::AGENT_DRAFT_GET, &AgentDraftRequest { key: draft.key.clone() });
    round_trip(types::AGENT_DRAFT_GET, &AgentDraftReply { draft: Some(draft.clone()) });
    let set = AgentDraftSet { key: THREAD.into(), text: "Half".into(), images: vec![IMAGE.into()], rev: 3 };
    assert!(set.is_valid());
    round_trip(types::AGENT_DRAFT_SET, &set);
    round_trip(types::AGENT_DRAFT_SET, &AgentDraftSaved { rev: 4, conflict: Some(draft.clone()) });
    round_trip(types::AGENT_DRAFT, &AgentDraftChanged { key: THREAD.into(), rev: 4 });

    let meta = AgentImageMeta { name: "PXL_0001.jpg".into(), bytes: 3_000_000 };
    assert!(meta.is_valid());
    round_trip(types::AGENT_IMAGE_META, &meta);
    round_trip(types::AGENT_IMAGE, &image("PXL_0001.jpg"));
    let thumb = AgentImageThumb { id: IMAGE.into(), max: None };
    assert!(thumb.is_valid() && thumb.max() == agent::THUMB_DEFAULT_PX);
    round_trip(types::AGENT_IMAGE_THUMB, &thumb);
    round_trip(types::AGENT_IMAGE_THUMB_META, &AgentImageThumbMeta { length: 9_000 });
}
