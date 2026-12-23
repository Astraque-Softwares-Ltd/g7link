// SPDX-License-Identifier: MPL-2.0
//! Whether `gh` can be used, and the branch's pull request.

use super::*;

// ---- State ----

#[tokio::test]
async fn without_gh_everything_github_is_missing_and_git_still_works() {
    let Some(fake) = Fake::new(false, &[]).await else { return };
    let state = fake.scm.gh_state(false).await;
    assert_eq!((state.gh, state.hosts.len()), (GhUse::Missing, 0));
    assert_eq!(fake.scm.pr_list(Show::Mine, None, false).await.unwrap_err().reason, Reason::NoGh);
    let status = fake.status().await;
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, false).await.unwrap_err().reason, Reason::NoGh);
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert!(status.github.is_none());
}

#[tokio::test]
async fn signed_out_is_read_from_the_exit_code_and_exit_4_flips_the_state() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.answer("version", "gh version 2.102.0 (2026-09-30)\n", 0);
    fake.answer("auth", "", 1);
    assert_eq!(fake.scm.gh_state(false).await.gh, GhUse::SignedOut);

    fake.signed_in();
    let state = fake.scm.gh_state(true).await;
    assert_eq!(
        (state.gh, state.hosts.clone(), state.version.as_deref()),
        (GhUse::Ok, words(&["github.com"]), Some("2.102.0"))
    );
    let status = fake.status().await;
    assert_eq!(status.github.as_ref().map(|g| g.repo.as_str()), Some("fictional/repo"));

    fake.answer("pr-head", "", 4);
    let err = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err();
    assert_eq!(err.reason, Reason::SignedOut);
    let auths_before = fake.all_argv().iter().filter(|a| a[0] == "auth").count();
    fake.answer("auth", "", 1);
    assert_eq!(fake.scm.gh_state(false).await.gh, GhUse::SignedOut);
    let auths_after = fake.all_argv().iter().filter(|a| a[0] == "auth").count();
    assert_eq!(auths_after, auths_before + 1, "after exit 4 the state is read again");
}

#[tokio::test]
async fn an_account_name_or_a_credential_in_gh_output_is_never_kept_or_logged() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    let log = Captured::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    fake.signed_in();
    fake.answer_err("auth", "Logged in to github.com account fictional-login-zq (keyring)\n");
    let state = fake.scm.gh_state(true).await;
    assert_eq!(state.hosts, words(&["github.com"]), "only hosts whose state is success");
    fake.answer("pr-head", &fixture("pr-open.json"), 0);
    let status = fake.status().await;
    let pr = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap();
    let shown = format!("{state:?} {pr:?} {status:?} {}", serde_json::to_string(&state).unwrap());
    let logged = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    for secret in ["fictional-login-zq", "gho_FICTIONAL", "keyring", "scopes"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
        assert!(!logged.contains(secret), "{secret} in the log: {logged}");
    }
}

#[tokio::test]
async fn gh_runs_with_its_quiet_settings_and_never_gains_or_loses_a_token_variable() {
    let extra = [
        ("GH_DEBUG", "api"),
        ("GH_FORCE_TTY", "1"),
        ("GH_REPO", "someone/else"),
        ("GH_HOST", "elsewhere.test"),
    ];
    let Some(fake) = Fake::new(true, &extra).await else { return };
    fake.signed_in();
    fake.scm.gh_state(true).await;
    for n in 1..=fake.count() {
        let env = fake.env_of(n);
        for set in [
            "GH_PROMPT_DISABLED=1",
            "GH_NO_UPDATE_NOTIFIER=1",
            "GH_NO_EXTENSION_UPDATE_NOTIFIER=1",
            "GH_SPINNER_DISABLED=1",
            "GH_PAGER=cat",
            "NO_COLOR=1",
        ] {
            assert!(env.iter().any(|l| l == set), "{set} missing");
        }
        for gone in ["GH_DEBUG=", "GH_FORCE_TTY=", "GH_REPO=", "GH_HOST="] {
            assert!(!env.iter().any(|l| l.starts_with(gone)), "{gone} kept");
        }
        for token in ["GH_TOKEN=", "GITHUB_TOKEN=", "GH_ENTERPRISE_TOKEN=", "GITHUB_ENTERPRISE_TOKEN="] {
            assert!(!env.iter().any(|l| l.starts_with(token)), "{token} was added");
        }
    }

    let Some(theirs) = Fake::new(true, &[("GH_TOKEN", "the-users-own-value")]).await else { return };
    theirs.signed_in();
    theirs.scm.gh_state(true).await;
    assert!(
        theirs.env_of(1).iter().any(|l| l == "GH_TOKEN=the-users-own-value"),
        "the user's own is passed as it is"
    );
}

#[tokio::test]
async fn an_unknown_flag_is_an_old_gh() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.answer("version", "gh version 1.0.0 (2020-01-01)\n", 0);
    fake.answer("auth", "", 1);
    fake.answer_err("auth", "unknown flag: --json\n\nUsage:  gh auth status [flags]\n");
    let state = fake.scm.gh_state(true).await;
    assert_eq!((state.gh, state.version.as_deref()), (GhUse::Old, Some("1.0.0")));
    assert_eq!(fake.scm.pr_list(Show::Mine, None, false).await.unwrap_err().reason, Reason::OldGh);
}

// ---- The branch's pull request ----

#[tokio::test]
async fn the_branchs_pull_request_none_one_and_the_open_one_first() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    let status = fake.status().await;
    fake.answer("pr-head", &fixture("pr-none.json"), 0);
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap(), None);

    fake.answer("pr-head", &fixture("pr-open.json"), 0);
    let pr = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap().unwrap();
    assert_eq!((pr.number, pr.state, pr.draft), (212, PrState::Open, false));
    assert_eq!((pr.review, pr.mergeable, pr.blocked), (None, Some(Mergeable::Yes), false));
    assert_eq!(pr.head_oid, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(pr.url, "https://github.com/fictional/repo/pull/212");
    let states: Vec<CheckState> = pr.checks.iter().map(|c| c.state).collect();
    assert_eq!(
        states,
        [CheckState::Fail, CheckState::Pending, CheckState::Pass, CheckState::Skipped, CheckState::Cancelled]
    );
    assert_eq!((pr.pass, pr.fail, pr.pending), (1, 1, 1));
    assert_eq!(pr.checks[0].name, "CI / test");
    assert_eq!(pr.checks[1].url, None, "a link off the signed-in hosts is dropped");
    let n = fake.count();
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, false).await.unwrap().unwrap().number, 212);
    assert_eq!(fake.count(), n, "kept for a minute");

    fake.answer("pr-head", &fixture("pr-merged-and-open.json"), 0);
    let pr = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap().unwrap();
    assert_eq!((pr.number, pr.state, pr.draft, pr.blocked), (9, PrState::Open, true, true));
    assert_eq!((pr.review, pr.mergeable), (Some(ReviewState::ChangesRequested), Some(Mergeable::Conflicts)));
    assert_eq!(pr.title, "Draft with colour");
    let checks: Vec<(String, CheckState, bool)> =
        pr.checks.iter().map(|c| (c.name.clone(), c.state, c.url.is_some())).collect();
    assert_eq!(
        checks,
        [
            ("ci/old".to_owned(), CheckState::Fail, false),
            ("ci/legacy".to_owned(), CheckState::Pending, true),
            ("queued".to_owned(), CheckState::Pending, false),
            ("future".to_owned(), CheckState::Pending, false),
        ]
    );
    let argv = fake.argv(fake.count());
    let mut want = words(&["pr", "list", "--head", "main", "--state", "all", "--limit", "5", "--json"]);
    want.push(PR_FIELDS.to_owned());
    assert_eq!(argv, want);
}

#[tokio::test]
async fn a_hundred_checks_are_kept_failing_first_and_bad_answers_are_errors() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    let status = fake.status().await;
    let checks: Vec<serde_json::Value> = (0..150)
        .map(|i| {
            let conclusion = if i % 10 == 9 { "FAILURE" } else { "SUCCESS" };
            serde_json::json!({"__typename": "CheckRun", "name": format!("c{i}"), "status": "COMPLETED", "conclusion": conclusion, "workflowName": "", "detailsUrl": ""})
        })
        .collect();
    let mut prs: serde_json::Value = serde_json::from_str(&fixture("pr-open.json")).unwrap();
    prs[0]["statusCheckRollup"] = serde_json::Value::Array(checks);
    fake.answer("pr-head", &prs.to_string(), 0);
    let pr = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap().unwrap();
    assert_eq!(pr.checks.len(), 100);
    assert!(pr.checks[..15].iter().all(|c| c.state == CheckState::Fail));
    assert!(pr.checks[15..].iter().all(|c| c.state == CheckState::Pass));
    assert_eq!((pr.pass, pr.fail, pr.pending), (135, 15, 0));

    fake.answer("pr-head", "{ not json", 0);
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err().reason, Reason::Failed);
    fake.answer("pr-head", &format!("[{}]", " ".repeat(2 << 20)), 0);
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err().reason, Reason::Failed);
    fake.answer("pr-head", "", 1);
    assert_eq!(fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err().reason, Reason::Network);

    fake.answer("pr-head", "[]", 0);
    fake.answer_sleep("pr-head", 60);
    let started = std::time::Instant::now();
    let err = fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err();
    assert_eq!(err.reason, Reason::Network);
    assert!(started.elapsed() < Duration::from_secs(40));
}

#[tokio::test]
async fn a_folder_off_github_or_not_pushed_or_detached_never_asks_gh() {
    let Some(fake) = Fake::new(true, &[]).await else { return };
    fake.signed_in();
    fake.scm.gh_state(true).await;
    let n = fake.count();
    let new = NewPr { title: "T".into(), body: String::new(), base: None, draft: false };

    let mut status = fake.status().await;
    status.ahead = Some(1);
    assert_eq!(
        fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
        Reason::NotPushed
    );
    status.upstream = None;
    assert_eq!(
        fake.scm.pr_create(&fake.spot, &status, &new, &Lines::new()).await.unwrap_err().reason,
        Reason::NotPushed
    );
    let mut detached = fake.status().await;
    detached.branch = None;
    assert_eq!(
        fake.scm.pr_for_branch(&fake.spot, &detached, true).await.unwrap_err().reason,
        Reason::Detached
    );
    assert_eq!(fake.count(), n);

    fake.git(&["remote", "set-url", "origin", "https://elsewhere.example.test/fictional/repo.git"]);
    let status = fake.status().await;
    assert!(status.github.is_none());
    assert_eq!(
        fake.scm.pr_for_branch(&fake.spot, &status, true).await.unwrap_err().reason,
        Reason::NotGithub
    );
    assert_eq!(fake.count(), n, "only gh's state was read");
    let _ = &fake.root;
}
