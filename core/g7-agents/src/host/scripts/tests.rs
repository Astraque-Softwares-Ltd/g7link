// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::host::source::DONE_ON_LINK;

/// Kind, phone, want, switch, started here: allowed.
type Row = (ClientKind, bool, Want, bool, bool, Result<(), Refused>);

#[test]
fn who_may_ask_is_the_table() {
    use ClientKind::*;
    use Want::*;
    let cases: &[Row] = &[
        (Link, false, Run, false, false, Ok(())),
        (Link, false, Stop, false, false, Ok(())),
        (Link, false, Read, false, false, Ok(())),
        (Launcher, false, Run, false, false, Ok(())),
        (Launcher, false, Stop, false, false, Ok(())),
        (Launcher, false, Read, false, false, Ok(())),
        (Link, true, Run, true, false, Ok(())),
        (Link, true, Run, false, false, Err(Refused::PhoneOff)),
        (Link, true, Stop, false, true, Ok(())),
        (Link, true, Stop, true, false, Ok(())),
        (Link, true, Stop, false, false, Err(Refused::PhoneOff)),
        (Link, true, Read, false, false, Ok(())),
        (Launcher, true, Run, true, false, Err(Refused::OnLink)),
        (Launcher, true, Read, true, false, Err(Refused::OnLink)),
        (Test, false, Read, false, false, Ok(())),
        (Test, false, Run, true, false, Err(Refused::OnLink)),
        (Test, false, Stop, true, true, Err(Refused::OnLink)),
        (Test, true, Read, true, true, Err(Refused::OnLink)),
    ];
    for (kind, phone, want, switch, here, allowed) in cases {
        assert_eq!(may(*kind, *phone, *want, *switch, *here), *allowed, "{kind:?} {phone} {want:?} {switch}");
    }
    for kind in [Bridge, Cli] {
        for want in [Run, Stop, Read] {
            for phone in [false, true] {
                assert_eq!(may(kind, phone, want, true, true), Err(Refused::OnLink), "{kind:?} {want:?}");
            }
        }
    }
}

fn wanted_one(name: &str, command: &str) -> ScriptWanted {
    ScriptWanted { id: None, name: name.into(), command: command.into() }
}

#[test]
fn a_folders_list_keeps_its_bounds() {
    let list =
        wanted(vec![wanted_one("  dev ", " npm run dev  "), wanted_one("Test", "make test")], &[]).unwrap();
    assert_eq!((list[0].name.as_str(), list[0].command.as_str()), ("dev", "npm run dev"));
    assert!(list.iter().all(|s| is_valid_script_id(&s.id)));
    assert_ne!(list[0].id, list[1].id);
    // A known id keeps it, in the new order; an unknown one gets a new one.
    let again = wanted(
        vec![
            ScriptWanted { id: Some(list[1].id.clone()), ..wanted_one("test", "make check") },
            ScriptWanted { id: Some("s00000000".into()), ..wanted_one("lint", "make lint") },
        ],
        &list,
    )
    .unwrap();
    assert_eq!(again[0].id, list[1].id);
    assert!(is_valid_script_id(&again[1].id) && again[1].id != "s00000000");
    // The same id twice: the second gets a new one.
    let twice = wanted(
        vec![
            ScriptWanted { id: Some(list[0].id.clone()), ..wanted_one("a", "x") },
            ScriptWanted { id: Some(list[0].id.clone()), ..wanted_one("b", "y") },
        ],
        &list,
    )
    .unwrap();
    assert_ne!(twice[0].id, twice[1].id);

    let bad = |w: Vec<ScriptWanted>| wanted(w, &[]).unwrap_err();
    assert_eq!(bad(vec![wanted_one("  ", "x")]), Bad::Name);
    assert_eq!(bad(vec![wanted_one(&"n".repeat(MAX_SCRIPT_NAME + 1), "x")]), Bad::Name);
    assert_eq!(bad(vec![wanted_one("a\u{7}b", "x")]), Bad::Name);
    assert_eq!(bad(vec![wanted_one("a\u{202e}b", "x")]), Bad::Name);
    assert_eq!(bad(vec![wanted_one("a", "")]), Bad::Command);
    assert_eq!(bad(vec![wanted_one("a", "make\nrm -rf x")]), Bad::Command);
    assert_eq!(bad(vec![wanted_one("a", "a\rb")]), Bad::Command);
    assert_eq!(bad(vec![wanted_one("a", "a\0b")]), Bad::Command);
    assert_eq!(bad(vec![wanted_one("a", &"c".repeat(MAX_SCRIPT_COMMAND + 1))]), Bad::Command);
    assert_eq!(bad(vec![wanted_one("Dev", "x"), wanted_one("dev", "y")]), Bad::Duplicate);
    assert_eq!(bad((0..=MAX_SCRIPTS).map(|n| wanted_one(&format!("s{n}"), "x")).collect()), Bad::Many);
    assert_eq!(
        wanted((0..MAX_SCRIPTS).map(|n| wanted_one(&format!("s{n}"), "x")).collect(), &[]).unwrap().len(),
        12
    );
    assert!(command_ok(&"c".repeat(MAX_SCRIPT_COMMAND)) && name_ok(&"n".repeat(MAX_SCRIPT_NAME)));
    assert!(command_ok("FOO='a b' \"$(pwd)\" && -x --y | z\ttab"), "the user's own line");
    assert!(wanted(Vec::new(), &list).unwrap().is_empty());
    for (bad, word) in
        [(Bad::Name, "name"), (Bad::Command, "command"), (Bad::Duplicate, "duplicate"), (Bad::Many, "many")]
    {
        let e = bad.refusal();
        assert_eq!((e.code, e.data), (ErrorCode::BadRequest, Some(json!({ "reason": word }))));
    }
}

#[test]
fn a_stored_list_drops_what_is_out_of_bounds() {
    let ok = |id: &str, name: &str| Script { id: id.into(), name: name.into(), command: "make".into() };
    let mut stored = vec![
        ok("s00000001", "dev"),
        ok("bad", "x"),
        ok("s00000002", " padded"),
        ok("s00000003", &"n".repeat(MAX_SCRIPT_NAME + 1)),
        Script { command: "a\nb".into(), ..ok("s00000004", "two lines") },
        Script { command: String::new(), ..ok("s00000005", "empty") },
        ok("s00000001", "same id"),
        ok("s00000006", "DEV"),
    ];
    stored.extend((10..30).map(|n| ok(&format!("s000000{n}"), &format!("n{n}"))));
    let kept = loaded(stored);
    assert_eq!(kept.len(), MAX_SCRIPTS);
    assert_eq!(kept[0].name, "dev");
    assert_eq!(kept[1].name, "n10", "everything between was out of bounds");
}

fn slot(thread: &str, ended: Option<Instant>, started_ms: u64) -> Slot {
    Slot {
        run: ScriptRun {
            id: random_hex(RUN_ID_LEN / 2),
            thread_id: thread.into(),
            folder_id: "f000000000001".into(),
            script_id: "s00000001".into(),
            name: "dev".into(),
            command: "x".into(),
            phase: if ended.is_some() { RunPhase::Done } else { RunPhase::Running },
            exit: None,
            started_ms,
            ended_ms: None,
            by: Origin::launcher(),
            lines: Vec::new(),
            from: 0,
            dropped: 0,
            error: None,
        },
        lines: Lines::with_caps(MAX_RUN_LINES, MAX_RUN_BYTES),
        stop: Stop::new(),
        cwd: PathBuf::from("/tmp"),
        ended,
    }
}

#[test]
fn ended_runs_go_after_thirty_minutes_and_past_sixteen() {
    let t0 = Instant::now();
    let mut runs = HashMap::new();
    let running = slot("a", None, 1);
    runs.insert(running.run.id.clone(), running);
    for n in 0..20u32 {
        let s =
            slot(if n < 10 { "b" } else { "c" }, Some(t0 + Duration::from_secs(u64::from(n))), u64::from(n));
        runs.insert(s.run.id.clone(), s);
    }
    let changed = Scripts::sweep(&mut runs, t0 + Duration::from_secs(30));
    assert_eq!(runs.len(), 1 + MAX_RUNS_KEPT, "the four oldest ended go");
    assert_eq!(changed, HashSet::from(["b".to_owned()]));
    let changed = Scripts::sweep(&mut runs, t0 + KEPT + Duration::from_secs(14));
    assert_eq!(runs.len(), 1 + 5, "ended at 15 to 19 s are still kept: {}", runs.len());
    assert!(changed.contains("b") && changed.contains("c"));
    Scripts::sweep(&mut runs, t0 + KEPT + Duration::from_secs(3600));
    assert_eq!(runs.len(), 1, "a running run is never swept");
}

#[test]
fn a_threads_runs_list_running_first_then_newest() {
    let scripts = Scripts::default();
    {
        let mut runs = scripts.lock();
        for (thread, ended, started) in
            [("a", Some(Instant::now()), 5), ("a", None, 1), ("a", None, 2), ("b", None, 9)]
        {
            let s = slot(thread, ended, started);
            runs.insert(s.run.id.clone(), s);
        }
        for n in 0..10 {
            let s = slot("a", Some(Instant::now()), 10 + n);
            runs.insert(s.run.id.clone(), s);
        }
    }
    let briefs = scripts.briefs("a");
    assert_eq!(briefs.len(), MAX_RUN_BRIEFS);
    assert_eq!(briefs[0].phase, RunPhase::Running);
    assert_eq!(briefs[1].phase, RunPhase::Running);
    assert!(briefs[2..].iter().all(|b| b.phase == RunPhase::Done));
    assert!(scripts.stop_thread("a") && !scripts.stop_thread("z"));
    assert!(
        scripts
            .lock()
            .values()
            .filter(|s| s.run.thread_id == "a" && s.running())
            .all(|s| s.stop.is_stopped())
    );
    assert!(scripts.lock().values().filter(|s| s.run.thread_id == "b").all(|s| !s.stop.is_stopped()));
    assert!(scripts.stop_folder("f000000000001"));
}

#[test]
fn a_loaded_thread_has_no_runs() {
    let brief = RunBrief {
        id: "0123456789abcdef".into(),
        script_id: "s00000001".into(),
        name: "dev".into(),
        phase: RunPhase::Running,
        exit: None,
    };
    let info = ThreadInfo { runs: vec![brief], ..crate::host::threads::test_info(AgentId::Claude) };
    let loaded = crate::host::db::LoadedThread {
        info: serde_json::from_value(serde_json::to_value(&info).unwrap()).unwrap(),
        cols: crate::host::db::ThreadCols { next_seq: 1, next_turn: 1, ..Default::default() },
        prior_native_id: None,
        max_turn: 0,
        users: 0,
        plan: None,
    };
    let entry = crate::host::threads::Registry::entry_from(loaded, &[]);
    assert!(entry.info.runs.is_empty(), "no run outlives its host");
}

#[tokio::test]
async fn a_phones_run_is_told_on_the_pc_once_and_the_switch_is_read_each_time() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut notes) = crate::host::test_host_noting(dir.path(), APPROVAL_LIFETIME_MS);
    host.test_folder(dir.path());
    let script = Script { id: "s00000001".into(), name: "build".into(), command: "exit 0".into() };
    {
        let mut reg = host.lock_reg();
        reg.folders[0].scripts = vec![script.clone()];
        reg.folders[0].phone_scripts = true;
    }
    let (thread, _generation, _cmds) = host.test_thread(AgentId::Claude);
    let phone = json!({"kind": "phone", "device_id": "dev1", "device_name": "Pixel 8 Pro"});
    let ask = |by: Value| json!({"thread_id": thread, "script_id": script.id, "by": by});
    let ran = host.script_call(ClientKind::Link, method::SCRIPT_RUN, ask(phone.clone())).await.unwrap();
    let run: ScriptRunResult = serde_json::from_value(ran).unwrap();
    assert_eq!(run.run.by.device_id.as_deref(), Some("dev1"));
    let mut told = Vec::new();
    let until = Instant::now() + Duration::from_secs(5);
    while host.scripts.running() > 0 && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    host.script_call(ClientKind::Link, method::SCRIPT_RUN, ask(Value::Null)).await.unwrap();
    while let Ok(note) = notes.try_recv() {
        if let Note::PhoneScript { device, script, thread: info } = note {
            told.push((device, script, info.id));
        }
    }
    assert_eq!(told, [("Pixel 8 Pro".to_owned(), "build".to_owned(), thread.clone())]);

    // Off: the phone is refused at once; the PC is not.
    host.lock_reg().folders[0].phone_scripts = false;
    let refused =
        host.script_call(ClientKind::Link, method::SCRIPT_RUN, ask(phone.clone())).await.unwrap_err();
    assert_eq!((refused.code, refused.data), (ErrorCode::Denied, Some(json!({"reason": PHONE_SCRIPTS_OFF}))));
    assert_eq!(refused.message, PHONE_OFF);
    for kind in [ClientKind::Launcher, ClientKind::Cli, ClientKind::Test, ClientKind::Bridge] {
        let e = host.script_call(kind, method::SCRIPT_RUN, ask(phone.clone())).await.unwrap_err();
        assert_eq!((e.code, e.message.as_str()), (ErrorCode::Denied, DONE_ON_LINK), "{kind:?}");
    }
    assert!(notes.try_recv().is_err(), "nothing more was told");
    host.stop_runs().await;
}

#[test]
fn an_event_carries_the_newest_lines_within_its_bounds() {
    let s = slot("a", None, 1);
    for n in 0..500 {
        s.lines.push(&format!("line {n}"));
    }
    let event = s.event(0);
    assert_eq!(event.lines.len(), MAX_RUN_EVENT_LINES);
    assert_eq!(event.from, 300);
    assert_eq!(event.lines[0], "line 300");
    let rest = s.event(450);
    assert_eq!((rest.from, rest.lines.len()), (450, 50));
    let wide = slot("a", None, 1);
    for _ in 0..200 {
        wide.lines.push(&"é".repeat(256));
    }
    let event = wide.event(0);
    assert!(event.lines.iter().map(String::len).sum::<usize>() <= MAX_RUN_EVENT_BYTES);
    assert_eq!(event.lines.len(), MAX_RUN_EVENT_BYTES / 512);
    assert_eq!(event.from, 200 - event.lines.len() as u64);
    let none = s.event(500);
    assert!(none.lines.is_empty() && none.from == 500);
    assert_eq!(s.bare().from, 500);
}
