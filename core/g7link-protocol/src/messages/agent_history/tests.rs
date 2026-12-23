// SPDX-License-Identifier: MPL-2.0

mod limits;

use serde::de::DeserializeOwned;

use super::*;
use crate::{
    Envelope,
    lanes::{Paged, RPC_PART_TARGET},
    messages::types,
};

const THREAD: &str = "0123456789abcdef0123456789abcdef";
const TOKEN: &str = "ffff0000ffff0000ffff0000ffff0000";
const JOB: &str = "0123456789abcdef";
const FOUND: &str = "sc0123456789abcdef0123456789abcdef";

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

fn turn(n: u32) -> AgentTurn {
    AgentTurn {
        turn: n,
        prompt_seq: u64::from(n) * 10,
        last_seq: Some(u64::from(n) * 10 + 9),
        started_ms: 1_795_000_000_000,
        ended_ms: Some(1_795_000_060_000),
        ended: Some(history::turn_end::DONE.into()),
        checkpoint: Some(history::checkpoint::READY.into()),
        why: None,
        files: 3,
        adds: 40,
        dels: 2,
        more_files: false,
        skipped: 1,
        can_fork: true,
        can_rewind: true,
    }
}

fn hit() -> AgentHit {
    AgentHit {
        thread: THREAD.into(),
        title: "Fix the login test".into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        state: agent::state::DONE.into(),
        archived: false,
        seq: 12,
        kind: Some(agent::item::ASSISTANT.into()),
        when: 1_795_000_000_000,
        snippet: "…the login test fails because the token expired".into(),
        marks: vec![(5, 5), (11, 4)],
        more_in_thread: 2,
    }
}

fn found() -> AgentFound {
    AgentFound {
        id: FOUND.into(),
        agent: "claude".into(),
        title: "Fix the login test".into(),
        folder: "g7linux".into(),
        folder_id: Some("f1".into()),
        first_ms: Some(1_794_000_000_000),
        updated_ms: 1_795_000_000_000,
        bytes: 120_000,
        packed: true,
        source: agent::session_source::TERMINAL.into(),
        open: false,
        thread: None,
        damaged: false,
    }
}

#[test]
fn every_body_round_trips() {
    round_trip(types::OK, &AgentSent { duplicate: true });
    round_trip(
        types::AGENT_THREADS,
        &AgentThreadsRequest { show: Some(history::show::ARCHIVED.into()), before_ms: Some(1) },
    );
    round_trip(
        types::AGENT_TURNS,
        &AgentTurnsRequest { thread: THREAD.into(), before: Some(9), limit: Some(5) },
    );
    round_trip(types::OK, &AgentTurns { turns: vec![turn(2), turn(1)] });
    round_trip(
        types::AGENT_DIFF_FILES,
        &AgentDiffRequest { thread: THREAD.into(), from: Some(1), to: Some(3), ..Default::default() },
    );
    let file = AgentTurnFile {
        path: "src/a b.rs".into(),
        status: Some(history::file_status::RENAMED.into()),
        from: Some("src/old.rs".into()),
        adds: 4,
        dels: 1,
        binary: false,
    };
    round_trip(types::OK, &AgentTurnFiles { files: vec![file], more: true, adds: 4, dels: 1 });
    round_trip(
        types::AGENT_DIFF_PATCH,
        &AgentPatchRequest {
            thread: THREAD.into(),
            turn: Some(2),
            path: "-leading.txt".into(),
            ..Default::default()
        },
    );
    round_trip(
        types::OK,
        &AgentPatch { patch: "@@ -1 +1 @@\n-a\n+b\n".into(), truncated: false, binary: false },
    );
    round_trip(
        types::AGENT_SEARCH,
        &AgentSearchRequest {
            query: "login token".into(),
            limit: Some(10),
            cursor: Some("c1".into()),
            archived: true,
        },
    );
    round_trip(types::OK, &AgentHits { hits: vec![hit()], next: Some("c2".into()), titles_only: true });
    round_trip(
        types::AGENT_MARK,
        &AgentMark {
            threads: vec![THREAD.into()],
            pinned: Some(true),
            snooze: Some(1_795_000_000_000),
            ..Default::default()
        },
    );
    round_trip(types::AGENT_RENAME, &AgentRename { thread: THREAD.into(), title: "Login".into() });
    round_trip(types::AGENT_FORK, &AgentForkRequest { thread: THREAD.into(), turn: Some(3) });
    round_trip(
        types::AGENT_REWIND_PREVIEW,
        &AgentRewindPreview { thread: THREAD.into(), turn: 3, files: false },
    );
    round_trip(
        types::OK,
        &AgentRewindPlan {
            token: TOKEN.into(),
            expires_ms: 1_795_000_120_000,
            turns: 2,
            messages: 9,
            blocked: Some(history::rewind_blocked::SHARED.into()),
        },
    );
    round_trip(
        types::AGENT_REWIND_APPLY,
        &AgentRewindApply { token: TOKEN.into(), refill: true, include_later: false },
    );
    round_trip(types::AGENT_REWIND_UNDO, &AgentRewindUndo { thread: THREAD.into() });
    round_trip(
        types::AGENT_FOUND,
        &AgentFoundRequest {
            query: Some("login".into()),
            agent: Some("codex".into()),
            show: Some(history::found_show::NEW.into()),
            before_ms: Some(5),
            limit: Some(20),
        },
    );
    round_trip(
        types::OK,
        &AgentFoundList {
            found: vec![found()],
            next_ms: Some(4),
            total: 330,
            scanning: true,
            partial: false,
        },
    );
    round_trip(types::AGENT_FOUND_PREVIEW, &AgentFoundPreview { id: FOUND.into(), limit: Some(10) });
    round_trip(types::AGENT_IMPORT, &AgentImportRequest { ids: vec![FOUND.into()], cancel: None });
    round_trip(types::AGENT_IMPORT, &AgentImportRequest { ids: Vec::new(), cancel: Some(JOB.into()) });
    round_trip(types::OK, &AgentImportJob { job: JOB.into(), total: 1 });
    round_trip(types::AGENT_TURN, &AgentTurnEvent { thread: THREAD.into(), turn: turn(1) });
    round_trip(types::AGENT_CUT, &AgentCut { thread: THREAD.into(), from_seq: 4, to_seq: 9, restored: true });
    round_trip(
        types::AGENT_IMPORT_PROGRESS,
        &AgentImportProgress { job: JOB.into(), done: 1, failed: 0, total: 2, thread: Some(THREAD.into()) },
    );
}

#[test]
fn a_turn_never_carries_a_restore_verdict() {
    // What a PC's host says about putting files back stays on the PC: a
    // turn has no `can_restore`, so one sent anyway is dropped on arrival.
    #[derive(Serialize)]
    struct HostTurn {
        turn: u32,
        prompt_seq: u64,
        started_ms: u64,
        can_fork: bool,
        can_restore: bool,
    }
    let host = HostTurn { turn: 1, prompt_seq: 1, started_ms: 1, can_fork: true, can_restore: true };
    let env = Envelope::new(types::AGENT_TURN, &host).unwrap();
    let turn: AgentTurn = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert!(turn.can_fork);
    assert!(!keys(&turn).iter().any(|k| k == "can_restore"), "{:?}", keys(&turn));
    let event = AgentTurnEvent { thread: THREAD.into(), turn: turn.clone() };
    let wire = keys(&event.turn);
    assert!(!wire.iter().any(|k| k == "can_restore"));
}

#[test]
fn a_found_session_never_carries_a_path() {
    let mut row = found();
    row.folder = "/home/me/src/g7linux".into();
    assert!(!row.is_valid());
    let row = row.sanitized().unwrap();
    assert_eq!(row.folder, "g7linux");
    assert!(row.is_valid());
    let wire = keys(&row);
    assert!(!wire.iter().any(|k| k == "cwd" || k == "path"), "{wire:?}");
    // An unknown source reads as `other`; a bad folder id or thread goes.
    let odd = AgentFound {
        source: "vscode".into(),
        folder_id: Some("../x".into()),
        thread: Some("NOT-AN-ID".into()),
        ..found()
    }
    .sanitized()
    .unwrap();
    assert_eq!(odd.source, agent::session_source::OTHER);
    assert_eq!((odd.folder_id, odd.thread), (None, None));
    assert!(AgentFound { id: "../etc".into(), ..found() }.sanitized().is_none());
}

#[test]
fn unknown_words_read_as_absent() {
    let later = AgentTurn {
        ended: Some("vanished".into()),
        checkpoint: Some("cloud".into()),
        why: Some("gremlins".into()),
        ..turn(1)
    };
    assert!(later.is_valid(), "a later word is still a word");
    let clean = later.sanitized().unwrap();
    assert_eq!((clean.ended, clean.checkpoint, clean.why), (None, None, None));
    assert!(AgentTurn { turn: 0, ..turn(1) }.sanitized().is_none());

    let file = AgentTurnFile { path: "a.rs".into(), status: Some("exploded".into()), ..Default::default() };
    assert_eq!(file.sanitized().unwrap().status, None);
    let unrecorded = AgentTurnFile {
        path: "big.bin".into(),
        status: Some(history::file_status::UNRECORDED.into()),
        ..Default::default()
    };
    assert_eq!(unrecorded.sanitized().unwrap().status.as_deref(), Some("unrecorded"));

    let plan = AgentRewindPlan { token: TOKEN.into(), blocked: Some("eclipse".into()), ..Default::default() };
    assert_eq!(plan.sanitized().unwrap().blocked, None);

    let mut thread = AgentThread { readonly: Some("someday".into()), ..Default::default() };
    clean_thread_history(&mut thread);
    assert_eq!(thread.readonly, None);
    thread.readonly = Some(history::readonly::OUTSIDE_FOLDERS.into());
    clean_thread_history(&mut thread);
    assert_eq!(thread.readonly.as_deref(), Some("outside_folders"));
}

#[test]
fn diff_paths_stay_in_the_folder() {
    for bad in ["/etc/passwd", "../up.rs", "a/../../b", "~/x", "C:/x", "a\nb", "a\u{202E}b", ""] {
        let file = AgentTurnFile { path: bad.into(), ..Default::default() };
        assert!(!file.is_valid(), "{bad:?}");
        assert!(file.sanitized().is_none(), "{bad:?}");
        let patch = AgentPatchRequest {
            thread: THREAD.into(),
            turn: Some(1),
            path: bad.into(),
            ..Default::default()
        };
        assert!(!patch.is_valid(), "{bad:?}");
    }
    let renamed = AgentTurnFile { path: "b.rs".into(), from: Some("/abs/a.rs".into()), ..Default::default() };
    assert_eq!(renamed.sanitized().unwrap().from, None, "an earlier path outside goes");
    let long = AgentPatchRequest {
        thread: THREAD.into(),
        turn: Some(1),
        path: "d/".repeat(256) + "x",
        ..Default::default()
    };
    assert!(!long.is_valid(), "over 512 bytes");
    let files = AgentTurnFiles {
        files: (0..501).map(|i| AgentTurnFile { path: format!("f{i}"), ..Default::default() }).collect(),
        ..Default::default()
    };
    assert!(!files.is_valid());
    let files = files.sanitized();
    assert_eq!(files.files.len(), history::MAX_TURN_FILES);
    assert!(files.more);
}

#[test]
fn nothing_prints_text_paths_or_tokens() {
    let shown = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        hit(),
        found(),
        AgentTurnFile { path: "secret/dir.rs".into(), ..Default::default() },
        AgentPatchRequest { path: "secret/dir.rs".into(), ..Default::default() },
        AgentPatch { patch: "+secret".into(), ..Default::default() },
        AgentSearchRequest { query: "secret".into(), cursor: Some("secret".into()), ..Default::default() },
        AgentRename { thread: THREAD.into(), title: "secret".into() },
        AgentRewindPlan { token: TOKEN.into(), ..Default::default() },
        AgentForkedFrom { thread: THREAD.into(), turn: None, title: "secret".into() },
    );
    assert!(!shown.contains("secret") && !shown.contains(TOKEN), "{shown}");
    assert!(!shown.contains("login") && !shown.contains("Fix the"), "{shown}");
    let found_query =
        format!("{:?}", AgentFoundRequest { query: Some("secret".into()), ..Default::default() });
    assert!(!found_query.contains("secret"));
    let apply = format!("{:?}", AgentRewindApply { token: TOKEN.into(), ..Default::default() });
    assert!(!apply.contains(TOKEN));
}

#[test]
fn a_thread_carries_its_marks_fork_and_undo() {
    let thread = AgentThread {
        id: THREAD.into(),
        agent: "claude".into(),
        folder: "g7linux".into(),
        title: "Fork of a fix".into(),
        state: agent::state::DONE.into(),
        mode: agent::mode::ASK.into(),
        updated: 1,
        pinned: true,
        archived: true,
        unread: true,
        snoozed_until_ms: Some(1_795_000_000_000),
        turns: 4,
        forked_from: Some(AgentForkedFrom { thread: THREAD.into(), turn: Some(2), title: "A fix".into() }),
        found: true,
        readonly: Some(history::readonly::FOLDER_MISSING.into()),
        undo: Some(AgentUndo { until_ms: 9, files: true }),
        ..Default::default()
    };
    assert!(thread.is_valid());
    round_trip(types::AGENT_THREAD, &thread);
    assert_eq!(thread.clone().sanitized(), Some(thread.clone()));
    // A phone without `agent.control` still gets them: §6 needs no capability.
    let legacy = thread.clone().for_legacy();
    assert!(legacy.pinned && legacy.undo.is_some() && legacy.forked_from.is_some());
    // An older thread reads without them.
    let plain = AgentThread { pinned: false, archived: false, unread: false, ..thread.clone() };
    let wire = keys(&AgentThread {
        snoozed_until_ms: None,
        turns: 0,
        forked_from: None,
        found: false,
        readonly: None,
        undo: None,
        ..plain
    });
    for key in [
        "pinned",
        "archived",
        "unread",
        "snoozed_until_ms",
        "turns",
        "forked_from",
        "found",
        "readonly",
        "undo",
    ] {
        assert!(!wire.iter().any(|k| k == key), "{key} written while unset");
    }
    let bad = AgentThread {
        forked_from: Some(AgentForkedFrom { thread: "../x".into(), ..Default::default() }),
        ..thread
    };
    assert!(!bad.is_valid());
    assert_eq!(bad.sanitized().unwrap().forked_from, None, "a bad fork origin goes, the thread stays");
}

#[test]
fn a_held_message_carries_its_key_and_a_folder_its_switch() {
    use crate::messages::{AgentCatalogFolder, AgentSend, AgentStart};
    let send = AgentSend {
        thread: THREAD.into(),
        text: "hi".into(),
        key: Some("0123456789abcdef".into()),
        ..Default::default()
    };
    assert!(send.is_valid());
    round_trip(types::AGENT_SEND, &send);
    assert!(!AgentSend { key: Some("not-a-key".into()), ..send.clone() }.is_valid());
    assert!(!AgentSend { key: Some("0123456789ABCDEF".into()), ..send.clone() }.is_valid());
    assert!(!keys(&AgentSend { key: None, ..send }).contains(&"key".to_owned()));
    let start = AgentStart {
        agent: "claude".into(),
        folder: "f1".into(),
        prompt: "hi".into(),
        mode: agent::mode::ASK.into(),
        key: Some("0123456789abcdef".into()),
        ..Default::default()
    };
    assert!(start.is_valid());
    assert!(!AgentStart { key: Some("x".into()), ..start }.is_valid());
    let folder = AgentCatalogFolder {
        id: "f1".into(),
        label: "g7linux".into(),
        checkpoints: true,
        follow_remote: false,
        ..Default::default()
    };
    round_trip(
        types::AGENT_CATALOG,
        &crate::messages::AgentCatalog { folders: vec![folder], ..Default::default() },
    );
    #[derive(Serialize)]
    struct OldFolder {
        id: String,
        label: String,
    }
    let old = OldFolder { id: "f1".into(), label: "x".into() };
    let old: AgentCatalogFolder = Envelope::new(types::AGENT_CATALOG, &old).unwrap().body().unwrap();
    assert!(!old.checkpoints, "a PC that doesn't say keeps none");
}
