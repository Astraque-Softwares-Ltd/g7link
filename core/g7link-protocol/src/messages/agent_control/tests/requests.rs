// SPDX-License-Identifier: MPL-2.0
//! Questions and their answers, files, slash commands, drafts and images.

use super::*;

#[test]
fn a_question_keeps_its_limits_and_its_secret() {
    let mut long = question(false);
    long.asks[0].text = format!("{}\u{202E}", "w".repeat(600));
    long.asks[0].header = "h".repeat(60);
    long.asks[0].options.push(AgentQuestionOption { label: "l".repeat(81), note: None });
    long.asks[0].options.push(AgentQuestionOption { label: "Fine".into(), note: Some("n".repeat(300)) });
    assert!(!long.is_valid());
    let clean = long.sanitized().unwrap();
    let ask = &clean.asks[0];
    assert_eq!((ask.text.len(), ask.header.len()), (agent::MAX_ASK_TEXT_BYTES, agent::MAX_ASK_HEADER_BYTES));
    assert_eq!(ask.options.len(), 3, "a label too long to answer with is left out");
    assert_eq!(ask.options[2].note.as_ref().unwrap().len(), agent::MAX_OPTION_NOTE_BYTES);

    let mut hidden = question(false);
    hidden.asks[0].secret = true;
    assert!(!hidden.is_valid(), "a secret ask makes the question secret");
    let hidden = hidden.sanitized().unwrap();
    assert!(hidden.secret);
    let sent = hidden.for_phone();
    assert!(sent.asks.is_empty() && sent.is_valid(), "a phone gets no asks of a secret question");
    assert_eq!(question(false).for_phone().asks.len(), 1);

    let mut none = question(false);
    none.asks[0].id = "a\u{0}b".into();
    assert!(none.sanitized().is_none(), "nothing left to ask");
    let five = AgentQuestion { asks: vec![question(false).asks[0].clone(); 5], ..question(false) };
    assert!(!five.is_valid());
    assert_eq!(five.sanitized().unwrap().asks.len(), agent::MAX_QUESTION_ASKS);
    let shown = format!("{:?}", question(false));
    assert!(!shown.contains("sign-in") && !shown.contains("OAuth") && !shown.contains("ffff0000"), "{shown}");
}

#[test]
fn a_reply_answers_or_dismisses() {
    let answer = |id: &str, labels: &[&str], other: Option<&str>| AgentQuestionAnswer {
        id: id.into(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        other: other.map(Into::into),
    };
    let reply = |answers: Vec<AgentQuestionAnswer>, dismiss: bool| AgentQuestionReply {
        token: "ffff0000ffff0000ffff0000ffff0000".into(),
        answers,
        dismiss,
    };
    assert!(reply(vec![answer("0", &["OAuth"], None)], false).is_valid());
    assert!(reply(vec![answer("0", &[], Some("Neither"))], false).is_valid());
    assert!(!reply(vec![answer("0", &[], None)], false).is_valid(), "an answer says something");
    assert!(!reply(vec![answer("0", &["OAuth"], None)], true).is_valid(), "one or the other");
    assert!(!reply(Vec::new(), false).is_valid());
    assert!(!reply(vec![answer("0", &["a"], None), answer("0", &["b"], None)], false).is_valid());
    assert!(!reply((0..5).map(|i| answer(&i.to_string(), &["a"], None)).collect(), false).is_valid());
    assert!(!reply(vec![answer("0", &["a\u{1b}"], None)], false).is_valid());
    assert!(!reply(vec![answer("0", &[], Some("  "))], false).is_valid());
    assert!(!reply(vec![answer("0", &[], Some(&"o".repeat(501)))], false).is_valid());
    assert!(reply(vec![answer("0", &[], Some("two\nlines"))], false).is_valid());
    let labels: Vec<&str> = vec!["a"; 7];
    assert!(!reply(vec![answer("0", &labels, None)], false).is_valid());
    let shown = format!("{:?}", reply(vec![answer("0", &["OAuth"], Some("my secret"))], false));
    assert!(!shown.contains("OAuth") && !shown.contains("secret") && !shown.contains("ffff"), "{shown}");
}

#[test]
fn file_hits_never_leave_the_folder() {
    for good in ["src/main.rs", "README.md", ".github/workflows/ci.yml", "src/", "a b/c d.txt"] {
        assert!(is_relative_path(good), "{good}");
    }
    for bad in [
        "",
        "/etc/passwd",
        "\\server\\share",
        "~/x",
        "C:/x",
        "../x",
        "a/../../x",
        "a//b",
        "./a",
        "a\\b",
        "a\nb",
        "a\u{202E}b",
        "/",
    ] {
        assert!(!is_relative_path(bad), "{bad:?}");
    }
    assert!(!is_relative_path(&"p".repeat(agent::MAX_FILE_PATH_BYTES + 1)));
    let mut files: Vec<AgentFileHit> =
        (0..60).map(|i| AgentFileHit { path: format!("f{i}.rs"), dir: false }).collect();
    files.insert(0, AgentFileHit { path: "/home/me/.ssh/id_ed25519".into(), dir: false });
    files.insert(1, AgentFileHit { path: "../outside.txt".into(), dir: false });
    let hits = AgentFiles { files, more: false };
    assert!(!hits.is_valid());
    let hits = hits.sanitized();
    assert_eq!(hits.files.len(), agent::MAX_FILE_HITS);
    assert!(hits.more && hits.files[0].path == "f0.rs");
    let request = |thread: Option<&str>, folder: Option<&str>, query: &str| AgentFilesRequest {
        thread: thread.map(Into::into),
        folder: folder.map(Into::into),
        query: query.into(),
        limit: None,
    };
    assert!(request(None, Some("f1"), "").is_valid());
    assert!(!request(Some("a"), Some("f1"), "").is_valid(), "one place");
    assert!(!request(None, None, "x").is_valid());
    assert!(!request(None, Some("f1"), &"q".repeat(129)).is_valid());
    assert!(!request(None, Some("f1"), "a\u{0}").is_valid());
    assert!(request(None, Some("f1"), "../../etc").is_valid(), "a query is only a query");
    assert_eq!(AgentFilesRequest { limit: Some(500), ..request(None, Some("f1"), "") }.limit(), 50);
    assert!(!AgentFilesRequest { limit: Some(0), ..request(None, Some("f1"), "") }.is_valid());
}

#[test]
fn a_command_is_one_word() {
    let command = |name: &str, kind: &str| AgentCommand {
        name: name.into(),
        note: Some(format!("{}\u{1b}", "n".repeat(250))),
        hint: Some("h".repeat(100)),
        kind: kind.into(),
    };
    let clean = command("/review", "macro").sanitized().unwrap();
    assert_eq!((clean.name.as_str(), clean.kind.as_str()), ("review", "command"));
    assert_eq!(clean.note.unwrap().len(), agent::MAX_COMMAND_NOTE_BYTES);
    assert_eq!(clean.hint.unwrap().len(), agent::MAX_COMMAND_HINT_BYTES);
    assert_eq!(command("pdf", "skill").sanitized().unwrap().kind, "skill");
    for bad in ["two words", "", "/", "a\u{1b}", &"c".repeat(65)] {
        assert!(command(bad, "command").sanitized().is_none(), "{bad:?}");
    }
    let many = AgentCommands { commands: vec![command("x", "command"); 301] };
    assert!(!many.is_valid());
    assert_eq!(many.sanitized().commands.len(), agent::MAX_COMMANDS);
}

#[test]
fn drafts_queues_and_images_keep_their_limits() {
    for good in [THREAD.to_owned(), "new:f0123456789ab".to_owned()] {
        assert!(is_draft_key(&good), "{good}");
    }
    for bad in ["", "new:", "NEW:f1", "new:../x", "old:f1", &format!("new:{}", "a".repeat(61))] {
        assert!(!is_draft_key(bad), "{bad}");
    }
    let set = |text: String, images: Vec<String>| AgentDraftSet { key: THREAD.into(), text, images, rev: 0 };
    assert!(set(String::new(), Vec::new()).is_valid(), "an empty draft clears it");
    assert!(!set("d".repeat(agent::MAX_DRAFT_TEXT_BYTES + 1), Vec::new()).is_valid());
    assert!(!set(String::new(), vec![IMAGE.into(); 2]).is_valid(), "an image once");
    assert!(!set(String::new(), (0..5).map(|i| format!("{i:032x}")).collect()).is_valid());
    assert!(!set(String::new(), vec!["AAAABBBBCCCCDDDDEEEEFFFF00001111".into()]).is_valid());

    let change = |op: &str, text: Option<&str>| AgentQueueChange {
        thread: THREAD.into(),
        id: QUEUED.into(),
        op: op.into(),
        text: text.map(Into::into),
    };
    assert!(change("remove", None).is_valid() && change("send_now", None).is_valid());
    assert!(!change("edit", None).is_valid(), "an edit has the new text");
    assert!(!change("remove", Some("x")).is_valid());
    assert!(!change("edit", Some("")).is_valid());
    assert!(!change("reorder", None).is_valid());
    assert!(!AgentQueueChange { id: "123".into(), ..change("remove", None) }.is_valid());

    assert!(!AgentImageMeta { name: "a.png".into(), bytes: 0 }.is_valid());
    assert!(!AgentImageMeta { name: "a.png".into(), bytes: agent::MAX_IMAGE_BYTES as u64 + 1 }.is_valid());
    assert!(!AgentImageThumb { id: IMAGE.into(), max: Some(4096) }.is_valid());
    assert!(!AgentImageThumbMeta { length: agent::MAX_THUMB_BYTES as u64 + 1 }.is_valid());
    assert_eq!(clean_image_name("C:\\Users\\me\\IMG\u{202E}gnp.jpg"), "IMGgnp.jpg");
    let long = format!("{}.jpeg", "n".repeat(200));
    let cut = clean_image_name(&long);
    assert!(cut.len() <= agent::MAX_IMAGE_NAME_BYTES && cut.ends_with(".jpeg"));
    assert!(is_jpeg(&[0xFF, 0xD8, 0xFF, 0xDB]) && !is_jpeg(b"\x89PNG"));

    let send = AgentSend { thread: THREAD.into(), text: String::new(), ..Default::default() };
    assert!(!send.is_valid(), "no words and no image");
    assert!(!AgentSend { dispatch: Some("now".into()), text: "x".into(), ..send.clone() }.is_valid());
    let shown = format!(
        "{:?} {:?} {:?} {:?}",
        queued("my secret plan"),
        set("my secret plan".into(), Vec::new()),
        image("secret.png"),
        change("edit", Some("my secret plan")),
    );
    assert!(!shown.contains("secret") && !shown.contains("Pixel"), "{shown}");
}
