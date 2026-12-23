// SPDX-License-Identifier: MPL-2.0
//! Opening, merging and listing pull requests.

use super::*;

// ---- Open a pull request ----

#[tokio::test]
async fn a_new_pull_request_gets_its_body_on_stdin_byte_for_byte() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    let status = fake.status().await;
    fake.answer_nth("pr-head", 1, &fixture("pr-none.json"), 0);
    fake.answer("pr-head", &fixture("pr-created.json"), 0);
    fake.answer("pr-create", &fixture("create-out.txt"), 0);
    let body = "-leading dash\nquotes \" ' and `backticks` and $(echo nope) and \\ back\n\ttab\n";
    let new =
        NewPr { title: "--web".into(), body: body.into(), base: Some("origin/main".into()), draft: true };
    let out = Lines::new();
    let pr = fake.scm.pr_create(&fake.spot, &status, &new, &out).await.unwrap();
    assert_eq!(pr.number, 215, "the number in gh's URL line");
    let create = (1..=fake.count()).find(|&n| is(&fake.argv(n), "pr", "create")).unwrap();
    assert_eq!(fake.stdin_of(create), body.as_bytes());
    assert_eq!(
        fake.argv(create),
        words(&[
            "pr",
            "create",
            "--head",
            "main",
            "--base",
            "main",
            "--title=--web",
            "--body-file",
            "-",
            "--draft"
        ])
    );
    assert!(
        out.lines().iter().any(|l| l == "https://github.com/fictional/repo/pull/215"),
        "{:?}",
        out.lines()
    );

    let Some(other) = Fake::new(true, &[]).await else { return };
    other.signed_in();
    let status = other.status().await;
    other.answer_nth("pr-head", 1, &fixture("pr-none.json"), 0);
    other.answer("pr-head", &fixture("pr-created.json"), 0);
    other.answer("pr-create", "https://phish.example.test/fictional/repo/pull/215\n", 0);
    let new = NewPr { title: "T".into(), body: String::new(), base: None, draft: false };
    let pr = other.scm.pr_create(&other.spot, &status, &new, &Lines::new()).await.unwrap();
    assert_eq!(pr.number, 214, "a URL off the signed-in hosts isn't trusted: the list decides");
    let create = (1..=other.count()).find(|&n| is(&other.argv(n), "pr", "create")).unwrap();
    assert_eq!(
        other.argv(create),
        words(&["pr", "create", "--head", "main", "--title=T", "--body-file", "-"])
    );
}

#[tokio::test]
async fn an_open_pull_request_or_a_bad_title_stops_a_create_before_it_runs() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    let status = fake.status().await;
    fake.answer("pr-head", &fixture("pr-open.json"), 0);
    let new = NewPr { title: "T".into(), body: String::new(), base: None, draft: false };
    assert_eq!(
        fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
        Reason::PrExists
    );
    for title in ["", "  ", "two\nlines", &"x".repeat(257)] {
        let new = NewPr { title: title.into(), body: String::new(), base: None, draft: false };
        assert_eq!(
            fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
            Reason::BadRequest
        );
    }
    let new = NewPr { title: "T".into(), body: "b".repeat(32_769), base: None, draft: false };
    assert_eq!(
        fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
        Reason::BadRequest
    );
    let new = NewPr { title: "T".into(), body: String::new(), base: Some("--web".into()), draft: false };
    assert_eq!(
        fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
        Reason::NotFound
    );
    assert!(fake.all_argv().iter().all(|a| !is(a, "pr", "create")));
}

// ---- Merge and ready ----

#[tokio::test]
async fn a_merge_checks_the_method_and_the_commit_before_anything_runs() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.answer("repo", &fixture("repo-view.json"), 0);
    let methods = fake.scm.pr_methods(&fake.spot).await.unwrap();
    assert!(methods.squash && methods.rebase && !methods.merge);
    let head = "0123456789abcdef0123456789abcdef01234567";
    let out = Lines::new();
    let refused = fake.scm.pr_merge(&fake.spot, 212, Method::Merge, head, &out).await.unwrap_err();
    assert_eq!(refused.reason, Reason::NotAllowed);
    let upper = "A".repeat(40);
    for (number, head) in [(0, head), (212, "abc"), (212, "--admin"), (212, upper.as_str())] {
        let bad = fake.scm.pr_merge(&fake.spot, number, Method::Squash, head, &out).await.unwrap_err();
        assert_eq!(bad.reason, Reason::BadRequest);
    }
    let mut repo_view = words(&["repo", "view", "--json"]);
    repo_view.push(REPO_FIELDS.to_owned());
    for argv in fake.all_argv() {
        assert!(!is(&argv, "pr", "merge"), "nothing merged: {argv:?}");
        if argv[0] == "repo" {
            assert_eq!(argv, repo_view);
        }
    }
}

#[tokio::test]
async fn a_merge_is_pinned_to_the_head_shown_and_never_automatic() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.answer("repo", &fixture("repo-view.json"), 0);
    fake.answer("pr-head", &fixture("pr-open.json"), 0);
    let status = fake.status().await;
    fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap();
    let head = "0123456789abcdef0123456789abcdef01234567";
    fake.answer("pr-merge", "Merged pull request fictional/repo#212\n", 0);
    let out = Lines::new();
    fake.scm.pr_merge(&fake.spot, 212, Method::Squash, head, &out).await.unwrap();
    assert_eq!(
        fake.argv(fake.count()),
        words(&["pr", "merge", "212", "--squash", "--match-head-commit", head])
    );
    assert!(out.lines().iter().any(|l| l == "Merged pull request fictional/repo#212"), "{:?}", out.lines());
    let n = fake.count();
    fake.scm.pr_for_branch(&fake.spot, &status, false).await.unwrap();
    assert_eq!(fake.count(), n + 1, "a merge drops the kept pull request");

    fake.scm.pr_merge(&fake.spot, 212, Method::Rebase, head, &Lines::new()).await.unwrap();
    let merge = fake.argv(fake.count());
    assert_eq!(merge, words(&["pr", "merge", "212", "--rebase", "--match-head-commit", head]));

    fake.answer("pr-merge", "", 1);
    fake.answer_err(
        "pr-merge",
        "\u{1b}[31mGraphQL: Head branch was modified.\u{7} Review and try the merge again.\n",
    );
    let out = Lines::new();
    let failed = fake.scm.pr_merge(&fake.spot, 212, Method::Squash, head, &out).await.unwrap_err();
    assert_eq!(failed.reason, Reason::Failed);
    assert_eq!(out.lines(), ["GraphQL: Head branch was modified. Review and try the merge again."]);

    for argv in fake.all_argv().iter().filter(|a| is(a, "pr", "merge")) {
        assert!(argv.iter().any(|a| a == "--match-head-commit"), "{argv:?}");
        for never in ["--auto", "--admin", "--delete-branch", "-d", "--body", "--subject"] {
            assert!(!argv.iter().any(|a| a == never), "{argv:?}");
        }
    }
}

#[tokio::test]
async fn ready_names_the_number_only() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.answer("pr-ready", "", 0);
    fake.scm.pr_ready(&fake.spot, 9).await.unwrap();
    assert_eq!(fake.argv(fake.count()), words(&["pr", "ready", "9"]));
    fake.answer("pr-ready", "", 1);
    assert_eq!(fake.scm.pr_ready(&fake.spot, 9).await.unwrap_err().reason, Reason::Network);
    assert_eq!(fake.scm.pr_ready(&fake.spot, 0).await.unwrap_err().reason, Reason::BadRequest);
}

// ---- Lists ----

#[tokio::test]
async fn the_three_lists_use_their_own_argv_cap_50_rows_and_clean_titles() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.answer("search-mine", &fixture("search-mine.json"), 0);
    let mine = fake.scm.pr_list(Show::Mine, None, false).await.unwrap();
    assert_eq!(mine.len(), 2);
    assert_eq!((mine[0].number, mine[0].repo.as_str(), mine[0].state), (3, "fictional/repo", PrState::Open));
    assert!(mine[1].draft);
    let mut want = words(&["search", "prs", "--author=@me", "--state=open", "--limit", "50", "--json"]);
    want.push(SEARCH_FIELDS.to_owned());
    assert_eq!(fake.argv(fake.count()), want);
    let n = fake.count();
    fake.scm.pr_list(Show::Mine, None, false).await.unwrap();
    assert_eq!(fake.count(), n, "kept 30 seconds");

    let many: Vec<serde_json::Value> = (1..=80)
        .map(|i| serde_json::json!({"number": i, "title": format!("Row\u{1b}[1m {i}\u{7}"), "repository": {"name": "r", "nameWithOwner": "fictional/r"}, "state": "open", "isDraft": false, "updatedAt": "2026-11-19T08:00:00Z", "url": format!("https://github.com/fictional/r/pull/{i}")}))
        .collect();
    fake.answer("search-review", &serde_json::Value::Array(many).to_string(), 0);
    let review = fake.scm.pr_list(Show::Review, None, false).await.unwrap();
    assert_eq!(review.len(), 50);
    assert_eq!(review[0].title, "Row 1");
    let mut want =
        words(&["search", "prs", "--review-requested=@me", "--state=open", "--limit", "50", "--json"]);
    want.push(SEARCH_FIELDS.to_owned());
    assert_eq!(fake.argv(fake.count()), want);

    fake.answer("pr-open", &fixture("pr-merged-and-open.json"), 0);
    let here = fake.scm.pr_list(Show::Folder, Some(&fake.spot), false).await.unwrap();
    assert_eq!(here.len(), 2);
    assert_eq!(here[1].repo, "fictional/repo");
    assert_eq!(here[1].branch.as_deref(), Some("main"));
    let counts = here[1].checks.unwrap();
    assert_eq!((counts.pass, counts.fail, counts.pending), (0, 1, 3));
    let mut want = words(&["pr", "list", "--state", "open", "--limit", "50", "--json"]);
    want.push(LIST_FIELDS.to_owned());
    assert_eq!(fake.argv(fake.count()), want);
    assert_eq!(fake.scm.pr_list(Show::Folder, None, false).await.unwrap_err().reason, Reason::BadRequest);
}

#[tokio::test]
async fn every_call_is_a_row_of_the_closed_list() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.answer("pr-head", &fixture("pr-open.json"), 0);
    fake.answer("search-mine", &fixture("search-mine.json"), 0);
    fake.answer("repo", &fixture("repo-view.json"), 0);
    let status = fake.status().await;
    fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap();
    fake.scm.pr_list(Show::Mine, None, true).await.unwrap();
    fake.scm.pr_methods(&fake.spot).await.unwrap();
    let firsts: Vec<(String, String)> =
        fake.all_argv().iter().map(|a| (a[0].clone(), a.get(1).cloned().unwrap_or_default())).collect();
    let allowed =
        [("--version", ""), ("auth", "status"), ("pr", "list"), ("search", "prs"), ("repo", "view")];
    for (a, b) in &firsts {
        assert!(allowed.iter().any(|(x, y)| x == a && y == b), "{a} {b}");
    }
    assert_eq!(fake.argv(1), words(&["--version"]));
    assert_eq!(fake.argv(2), words(&["auth", "status", "--json", "hosts"]));
    for argv in fake.all_argv() {
        for never in [
            "api",
            "--admin",
            "--auto",
            "--delete-branch",
            "--fill",
            "--web",
            "--editor",
            "--show-token",
            "token",
        ] {
            assert!(!argv.iter().any(|a| a == never), "{argv:?}");
        }
    }
}
