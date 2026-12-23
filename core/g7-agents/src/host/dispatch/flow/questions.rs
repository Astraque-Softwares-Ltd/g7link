// SPDX-License-Identifier: MPL-2.0
//! Questions an agent asks, from the first answer to the last client.

use super::*;

fn question(asks: Vec<Ask>) -> QuestionSpec {
    QuestionSpec { key: Some("q-item".into()), asks }
}

fn choice(id: &str, text: &str, options: &[&str], multi: bool) -> Ask {
    Ask {
        id: id.into(),
        header: "Pick".into(),
        text: text.into(),
        multi,
        other: false,
        secret: false,
        options: options.iter().map(|o| AskOption { label: (*o).into(), note: None }).collect(),
    }
}

fn answer(id: &str, labels: &[&str], other: Option<&str>) -> Answer {
    Answer {
        id: id.into(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        other: other.map(str::to_owned),
    }
}

#[tokio::test]
async fn the_first_answer_to_a_question_wins() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let watcher = host.hub.test_subscriber(Caps { items2: true, items3: true });
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let rx = host.test_question(
        &id,
        generation,
        question(vec![
            choice("file", "Which file?", &["a.txt", "b.txt"], false),
            choice("checks", "What to run?", &["tests", "lint"], true),
        ]),
    );
    let state = host.test_state(&id);
    assert_eq!((state.state, state.asking, state.pending), (State::Waiting, 1, 0));
    let asked = host.questions_of(&id).pop().unwrap();
    assert_eq!((asked.asks.len(), asked.item_id.as_str(), asked.secret), (2, "q-item", false));
    let by = || Origin::phone("p", "Pixel");
    let params =
        |answers: Vec<Answer>| QuestionAnswerParams { token: asked.token.clone(), answers, by: by() };
    for bad in [
        vec![answer("file", &["a.txt"], None)],
        vec![answer("file", &["c.txt"], None), answer("checks", &["tests"], None)],
        vec![answer("file", &["a.txt", "b.txt"], None), answer("checks", &["tests"], None)],
        vec![answer("file", &[], Some("my own")), answer("checks", &["tests"], None)],
        vec![answer("file", &["a.txt"], None), answer("file", &["b.txt"], None)],
    ] {
        assert_eq!(host.question_answer(params(bad)).unwrap_err().code, ErrorCode::BadRequest);
    }
    host.question_answer(params(vec![
        answer("checks", &["tests", "lint"], None),
        answer("file", &["a.txt"], None),
    ]))
    .unwrap();
    let QuestionReply::Answered(answers) = rx.await.unwrap() else { panic!("not answered") };
    assert_eq!(answers.get("file").unwrap().labels, ["a.txt"]);
    assert_eq!(answers.get("checks").unwrap().labels, ["tests", "lint"]);
    let again = host.question_answer(params(vec![answer("file", &["b.txt"], None)])).unwrap_err();
    assert_eq!(again.code, ErrorCode::AlreadyAnswered);
    let state = host.test_state(&id);
    assert_eq!((state.state, state.asking), (State::Working, 0));
    let item = host.test_items(&id).await.into_iter().find(|i| i.kind == ItemKind::Question).unwrap();
    assert_eq!(item.text.as_deref(), Some("- Which file?: a.txt\n- What to run?: tests, lint"));
    assert_eq!(
        item.question,
        Some(QuestionInfo { count: 2, secret: false, outcome: Some(QuestionOutcome::Answered) })
    );
    assert_eq!(item.origin, Some(by()));
    let lines = host.hub.test_lines(watcher).join("\n");
    assert!(lines.contains("\"question.requested\"") && lines.contains("\"question.resolved\""));
}

#[tokio::test]
async fn questions_expire_are_bounded_and_end_with_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, 50).await;
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let one = || question(vec![choice("0", "Which?", &["a"], false)]);
    let expiring = host.test_question(&id, generation, one());
    assert_eq!(expiring.await.unwrap(), QuestionReply::Expired);
    let item = host.test_items(&id).await.into_iter().find(|i| i.kind == ItemKind::Question).unwrap();
    assert_eq!(item.question.unwrap().outcome, Some(QuestionOutcome::Expired));

    let host = super::super::flow::host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let first = host.test_question(&id, generation, one());
    let second = host.test_question(&id, generation, one());
    let third = host.test_question(&id, generation, one());
    assert_eq!(third.await.unwrap(), QuestionReply::Dismissed, "two wait at most");
    let token = host.questions_of(&id)[0].token.clone();
    host.question_dismiss(&token, Origin::launcher()).unwrap();
    assert_eq!(first.await.unwrap(), QuestionReply::Dismissed);
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(None)));
    assert_eq!(second.await.unwrap(), QuestionReply::Cancelled);
    assert!(host.questions_of(&id).is_empty());
    let empty = host.test_question(&id, generation, question(vec![]));
    assert_eq!(empty.await.unwrap(), QuestionReply::Cancelled, "nothing to ask, or the turn is over");
}

#[tokio::test]
async fn a_secret_answer_is_never_kept_logged_or_sent() {
    const SECRET: &str = "hunter2-secret-7f3a";
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let watcher = host.hub.test_subscriber(Caps { items2: true, items3: true });
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    let secret =
        Ask { secret: true, other: true, options: vec![], ..choice("token", "Your API token?", &[], false) };
    let rx = host.test_question(&id, generation, question(vec![secret]));
    let token = host.questions_of(&id)[0].token.clone();
    assert!(host.questions_of(&id)[0].redacted().asks.is_empty(), "a phone never gets its asks");
    let params = |by: Origin| QuestionAnswerParams {
        token: token.clone(),
        answers: vec![answer("token", &[], Some(SECRET))],
        by,
    };
    assert!(!format!("{:?}", params(Origin::launcher())).contains(SECRET), "Debug prints nothing of it");
    assert_eq!(
        host.question_answer(params(Origin::phone("p", "Pixel"))).unwrap_err().code,
        ErrorCode::Denied
    );
    host.question_answer(params(Origin::launcher())).unwrap();
    let QuestionReply::Answered(answers) = rx.await.unwrap() else { panic!("not answered") };
    assert_eq!(answers.get("token").unwrap().other.as_deref(), Some(SECRET), "only the agent gets it");
    assert!(!format!("{answers:?}").contains(SECRET));
    drop(answers);
    host.test_step(&id, Step::TurnEnded(TurnEnd::done(Some("Thanks.".into()))));
    let export = host
        .thread_export(ThreadExportParams {
            thread_id: Some(id.clone()),
            session_id: None,
            format: ExportFormat::Markdown,
        })
        .await
        .unwrap();
    assert!(export.text.contains("Asked a question") && !export.text.contains(SECRET));
    host.store.flush().await;
    let mut stack = vec![host.config.data_dir.clone()];
    let mut files = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files += 1;
                let bytes = std::fs::read(&path).unwrap();
                assert!(!String::from_utf8_lossy(&bytes).contains(SECRET), "in {}", path.display());
            }
        }
    }
    assert!(files > 0, "the thread was stored");
    let lines = host.hub.test_lines(watcher).join("\n");
    assert!(lines.contains("question.resolved") && !lines.contains(SECRET), "no event carries it");
    let item = host.test_items(&id).await.into_iter().find(|i| i.kind == ItemKind::Question).unwrap();
    assert_eq!((item.text, item.question.unwrap().secret), (None, true));
}

#[tokio::test]
async fn older_clients_get_plans_and_questions_as_steps_with_dense_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &ALL, APPROVAL_LIFETIME_MS).await;
    let old = host.hub.test_subscriber(Caps { items2: true, items3: false });
    let (id, generation, _cmds) = host.test_thread(AgentId::Codex);
    host.test_entry(&id, |e| e.info.mode = Mode::Plan);
    host.test_step(
        &id,
        Step::AssistantDone { key: "m1".into(), text: "Looking.".into(), final_answer: false },
    );
    host.test_step(&id, Step::PlanDone { key: "p1".into(), text: "1. Do it".into() });
    let rx = host.test_question(&id, generation, question(vec![choice("0", "Which?", &["a"], false)]));
    let token = host.questions_of(&id)[0].token.clone();
    host.question_answer(QuestionAnswerParams {
        token,
        answers: vec![answer("0", &["a"], None)],
        by: Origin::launcher(),
    })
    .unwrap();
    assert!(matches!(rx.await.unwrap(), QuestionReply::Answered(_)));
    let read = ThreadReadParams { thread_id: id.clone(), ..Default::default() };
    let legacy = host.thread_read(read, Caps { items2: true, items3: false }).await.unwrap();
    assert_eq!(legacy.thread.mode, Mode::Ask);
    let kinds: Vec<(u64, ItemKind)> = legacy.items.iter().map(|i| (i.seq, i.kind)).collect();
    assert_eq!(kinds, [(1, ItemKind::Assistant), (2, ItemKind::Assistant), (3, ItemKind::Tool)]);
    assert_eq!(legacy.items[1].text.as_deref(), Some("1. Do it"));
    let step = legacy.items[2].tool.as_ref().unwrap();
    assert_eq!(
        (step.name.as_str(), step.title.as_str(), step.status),
        ("question", "Question", ToolStatus::Ok)
    );
    assert_eq!(legacy.items[2].text, None);
    // The events say the same.
    let lines = host.hub.test_lines(old);
    let events: Vec<Event> = lines
        .iter()
        .filter_map(|l| match ServerLine::parse(l).ok()? {
            ServerLine::Event(e) => Event::from_line(&e),
            ServerLine::Response(_) => None,
        })
        .collect();
    assert!(events.iter().all(|e| match e {
        Event::ThreadItem(e) => !matches!(e.item.kind, ItemKind::Plan | ItemKind::Question),
        Event::ThreadState(e) => e.thread.mode != Mode::Plan,
        _ => true,
    }));
    assert!(
        events.iter().any(
            |e| matches!(e, Event::ThreadItem(e) if e.item.kind == ItemKind::Assistant && e.item.seq == 2)
        )
    );
}
