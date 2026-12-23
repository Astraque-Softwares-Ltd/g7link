// SPDX-License-Identifier: MPL-2.0
//! What `gh` prints, as G7 reads it.

use super::*;

#[test]
fn dates_read_as_milliseconds() {
    assert_eq!(iso_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(iso_ms("2026-11-21T10:30:15Z"), Some(1_795_257_015_000));
    assert_eq!(iso_ms("2000-02-29T00:00:00.123Z"), Some(951_782_400_000));
    assert_eq!(iso_ms("2026-13-01T00:00:00Z"), None);
    assert_eq!(iso_ms("yesterday"), None);
}

#[test]
fn checks_map_by_the_table_and_nothing_unknown_passes() {
    let run = |status: &str, conclusion: Value| {
        json!({"__typename": "CheckRun", "name": "build", "status": status, "conclusion": conclusion,
               "workflowName": "CI", "detailsUrl": "https://github.com/o/r/actions/runs/1"})
    };
    let cases = [
        (run("COMPLETED", json!("SUCCESS")), CheckState::Pass),
        (run("COMPLETED", json!("NEUTRAL")), CheckState::Pass),
        (run("COMPLETED", json!("FAILURE")), CheckState::Fail),
        (run("COMPLETED", json!("TIMED_OUT")), CheckState::Fail),
        (run("COMPLETED", json!("ACTION_REQUIRED")), CheckState::Fail),
        (run("COMPLETED", json!("STARTUP_FAILURE")), CheckState::Fail),
        (run("COMPLETED", json!("SKIPPED")), CheckState::Skipped),
        (run("COMPLETED", json!("CANCELLED")), CheckState::Cancelled),
        (run("COMPLETED", json!("STALE")), CheckState::Pending),
        (run("COMPLETED", Value::Null), CheckState::Pending),
        (run("IN_PROGRESS", json!("SUCCESS")), CheckState::Pending),
        (run("QUEUED", Value::Null), CheckState::Pending),
        (json!({"__typename": "StatusContext", "context": "ci/x", "state": "SUCCESS"}), CheckState::Pass),
        (json!({"__typename": "StatusContext", "context": "ci/x", "state": "ERROR"}), CheckState::Fail),
        (json!({"__typename": "StatusContext", "context": "ci/x", "state": "EXPECTED"}), CheckState::Pending),
        (json!({"__typename": "Other", "name": "n"}), CheckState::Pending),
        (json!({}), CheckState::Pending),
    ];
    for (entry, want) in &cases {
        assert_eq!(check(entry, &hosts()).state, *want, "{entry}");
    }
    let first = check(&cases[0].0, &hosts());
    assert_eq!(first.name, "CI / build");
    assert_eq!(first.url.as_deref(), Some("https://github.com/o/r/actions/runs/1"));
    assert_eq!(check(&json!({}), &hosts()).name, "check");
    let off_host = json!({"__typename": "CheckRun", "name": "b", "status": "COMPLETED", "conclusion": "SUCCESS",
                          "detailsUrl": "https://elsewhere.test/x"});
    assert_eq!(check(&off_host, &hosts()).url, None);
}

#[test]
fn urls_must_be_https_on_a_signed_in_host() {
    assert!(https_on("https://github.com/o/r/pull/3", &hosts()));
    assert!(https_on("https://GitHub.com/o/r/pull/3", &hosts()));
    assert!(!https_on("http://github.com/o/r/pull/3", &hosts()));
    assert!(!https_on("https://github.com.evil.test/x", &hosts()));
    assert!(!https_on("https://user@github.com/x", &hosts()));
    assert!(!https_on("https://github.com:8443/x", &hosts()));
    assert_eq!(github_repo("git@github.com:o/r.git", &hosts()).map(|g| g.repo).as_deref(), Some("o/r"));
    assert_eq!(github_repo("https://elsewhere.test/o/r.git", &hosts()), None);
    assert_eq!(github_repo("https://github.com/o", &hosts()), None);
}

#[test]
fn the_newest_open_pull_request_wins() {
    let pr = |number: u32, state: &str, at: &str| GhPr {
        number,
        state: state.to_owned(),
        updated_at: at.to_owned(),
        head_ref_oid: "a".repeat(40),
        ..GhPr::default()
    };
    let prs = vec![
        pr(1, "MERGED", "2026-11-21T10:00:00Z"),
        pr(2, "OPEN", "2026-11-01T10:00:00Z"),
        pr(3, "CLOSED", "2026-11-20T10:00:00Z"),
    ];
    let chosen = choose(prs.into_iter().filter_map(|p| pr_info(p, &hosts())).collect()).unwrap();
    assert_eq!(chosen.number, 2);
    let only_merged = vec![pr(1, "MERGED", "2026-11-21T10:00:00Z"), pr(4, "MERGED", "2026-11-22T10:00:00Z")];
    assert_eq!(
        choose(only_merged.into_iter().filter_map(|p| pr_info(p, &hosts())).collect()).unwrap().number,
        4
    );
    assert!(choose(Vec::new()).is_none());
}

#[test]
fn versions_and_hosts() {
    assert_eq!(
        version(b"gh version 2.102.0 (2026-09-30)\nhttps://github.com/cli/cli/releases/tag/v2.102.0\n")
            .as_deref(),
        Some("2.102.0")
    );
    assert_eq!(version(b"something else"), None);
    let auth = br#"{"hosts":{"github.com":[{"state":"success","active":true,"login":"someone"}],"ghe.test":[{"state":"error"}],"bad host":[{"state":"success"}]}}"#;
    assert_eq!(signed_in_hosts(auth), ["github.com"]);
}

#[test]
fn quoted_names_unquote_and_bad_ones_are_refused() {
    assert_eq!(
        unquote(br#""a\tb\"c\\d\303\251" rest"#),
        Some((b"a\tb\"c\\d\xc3\xa9".to_vec(), &b" rest"[..]))
    );
    assert_eq!(unquote(br#""no end"#), None);
    assert_eq!(unquote(br#""bad \q""#), None);
    assert_eq!(unquote(br#""bad \39x""#), None);
    assert_eq!(unquote(b"plain"), None);
    assert_eq!(side(b"b/x y\t", b"b/"), Some(b"x y".to_vec()));
    assert_eq!(side(b"/dev/null", b"b/"), None);
    assert_eq!(side(b"b/", b"b/"), None);
    assert_eq!(same_halves(b"a/x b/y b/x b/y"), Some(b"x b/y".to_vec()));
    assert_eq!(same_halves(b"a/x b/z"), None);
    assert_eq!(same_halves(br#""a/\001" "b/\001""#), Some(vec![1]));
    assert!(!offered("\u{1}".as_bytes()) && !offered(b"a/../b") && !offered(b"/abs") && !offered(b""));
    assert!(!offered("x".repeat(513).as_bytes()) && offered("x".repeat(512).as_bytes()));
    assert!(offered("dir/caf\u{e9} b/x.rs".as_bytes()));
}

#[test]
fn what_a_comment_or_a_review_keeps() {
    let author = || Some(GhAuthor { login: Some("someone".into()) });
    let review = |state: &str, body: &str, at: &str| GhReview {
        author: author(),
        body: Some(body.into()),
        state: Some(state.into()),
        submitted_at: Some(at.into()),
    };
    assert!(super::super::answers::review(review("COMMENTED", "  ", "2026-11-21T10:00:00Z")).is_none());
    assert!(super::super::answers::review(review("PENDING", "", "2026-11-21T10:00:00Z")).is_none());
    let approved = super::super::answers::review(review("APPROVED", "", "2026-11-21T10:00:00Z")).unwrap();
    assert_eq!((approved.review.as_deref(), approved.body.as_str()), (Some("approved"), ""));
    let other =
        super::super::answers::review(review("SOMETHING_NEW", "text", "2026-11-21T10:00:00Z")).unwrap();
    assert_eq!(other.review, None);
    let nobody = GhReview { author: None, ..review("APPROVED", "ok", "2026-11-21T10:00:00Z") };
    assert!(super::super::answers::review(nobody).is_none());
    let no_body = GhReview { body: None, ..review("APPROVED", "", "2026-11-21T10:00:00Z") };
    assert!(super::super::answers::review(no_body).is_none());
    let c = GhComment {
        author: author(),
        body: Some("hi".into()),
        created_at: Some("bad date".into()),
        url: Some("https://elsewhere.test/x".into()),
        is_minimized: Some(false),
    };
    let c = comment(c, &hosts()).unwrap();
    assert_eq!((c.at_ms, c.url, c.review), (0, None, None));
    let hidden = GhComment {
        author: author(),
        body: Some("off topic".into()),
        is_minimized: Some(true),
        ..GhComment::default()
    };
    assert!(comment(hidden, &hosts()).is_none(), "GitHub hides it, so G7 does too");
    let read: GhComment = serde_json::from_str(
        r#"{"author":{"login":"someone"},"body":"spam","isMinimized":true,"minimizedReason":"spam"}"#,
    )
    .unwrap();
    assert!(comment(read, &hosts()).is_none(), "the flag is read from gh's own field name");
}
