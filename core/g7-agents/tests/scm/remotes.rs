// SPDX-License-Identifier: MPL-2.0
//! Pushing and fetching.

use super::*;

// ---- Push and fetch ----

#[tokio::test]
async fn pushes_new_fast_forward_up_to_date_and_rejected() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let spot = lab.spot(&repo).await;
    let out = Lines::new();
    assert!(lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap().set_upstream);
    lab.commit(&repo, "two");
    let pushed = lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap();
    assert!(!pushed.up_to_date && !pushed.set_upstream);
    assert!(lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap().up_to_date);

    let other = lab.root.join("other");
    lab.git(&lab.root, &["clone", "-q", bare.to_str().unwrap(), other.to_str().unwrap()]);
    lab.git(
        &other,
        &[
            "-c",
            "user.name=O",
            "-c",
            "user.email=o@localhost",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "theirs",
        ],
    );
    lab.git(&other, &["push", "-q", "origin", "main"]);
    lab.commit(&repo, "ours");
    let ours = lab.head(&repo);
    let theirs = lab.git(&bare, &["rev-parse", "main"]);
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &Stop::new()).await), Reason::Behind);
    assert_eq!((lab.head(&repo), lab.git(&bare, &["rev-parse", "main"])), (ours, theirs));
}

#[tokio::test]
async fn a_refusing_remote_a_pre_push_hook_and_a_missing_remote_are_told_apart() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let spot = lab.spot(&repo).await;
    script(&bare.join("hooks/pre-receive"), "echo 'policy: no pushes today' >&2\nexit 1");
    let out = Lines::new();
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &Stop::new()).await), Reason::RemoteRefused);
    assert!(out.lines().iter().any(|l| l.contains("policy: no pushes today")), "{:?}", out.lines());
    fs::remove_file(bare.join("hooks/pre-receive")).unwrap();

    hook(&repo, "pre-push", "echo 'tests failed' >&2\nexit 1");
    let out = Lines::new();
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &Stop::new()).await), Reason::Hook);
    fs::remove_file(repo.join(".git/hooks/pre-push")).unwrap();

    lab.git(&repo, &["remote", "set-url", "origin", lab.root.join("nowhere.git").to_str().unwrap()]);
    assert_eq!(reason(lab.scm.push(&spot, None, &Lines::new(), &Stop::new()).await), Reason::Failed);
}

#[tokio::test]
async fn remotes_are_chosen_or_asked_for_and_a_secret_in_a_url_never_shows() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let spot = lab.spot(&repo).await;
    let out = Lines::new();
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &Stop::new()).await), Reason::NoRemote);
    let a = lab.remote("a.git");
    let b = lab.remote("b.git");
    lab.git(&repo, &["remote", "add", "alpha", a.to_str().unwrap()]);
    lab.git(&repo, &["remote", "add", "beta", b.to_str().unwrap()]);
    let asked = lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap_err();
    assert_eq!(
        (asked.reason, asked.lines),
        (Reason::PickRemote, vec!["alpha".to_owned(), "beta".to_owned()])
    );
    assert_eq!(lab.scm.push(&spot, Some("beta"), &out, &Stop::new()).await.unwrap().remote, "beta");
    assert_eq!(reason(lab.scm.push(&spot, Some("--mirror"), &out, &Stop::new()).await), Reason::NotFound);

    let secret = lab.repo("secret");
    lab.git(&secret, &["remote", "add", "origin", "http://kim:s3cret-word@127.0.0.1:9/x.git"]);
    let (spot, status) = lab.status(&secret).await;
    assert_eq!(status.remotes[0].label, "127.0.0.1/x");
    let out = Lines::new();
    let failed = lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap_err();
    assert!(matches!(failed.reason, Reason::Failed | Reason::Network | Reason::SignIn), "{failed:?}");
    let shown = format!("{:?} {:?} {:?}", out.lines(), failed, status);
    assert!(!shown.contains("s3cret-word") && !shown.contains("kim:"), "{shown}");
}

#[tokio::test]
async fn a_fetch_moves_behind_and_fetch_head_and_no_local_ref() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let spot = lab.spot(&repo).await;
    lab.scm.push(&spot, None, &Lines::new(), &Stop::new()).await.unwrap();
    lab.scm.fetch(&spot, &Lines::new()).await.unwrap();
    let first = lab.scm.status(&spot).await.unwrap().fetched_ms.unwrap();

    let other = lab.root.join("other");
    lab.git(&lab.root, &["clone", "-q", bare.to_str().unwrap(), other.to_str().unwrap()]);
    lab.git(
        &other,
        &[
            "-c",
            "user.name=O",
            "-c",
            "user.email=o@localhost",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "theirs",
        ],
    );
    lab.git(&other, &["push", "-q", "origin", "main"]);
    let locals = lab.git(&repo, &["for-each-ref", "refs/heads", "refs/tags"]);
    std::thread::sleep(Duration::from_millis(20));
    let out = Lines::new();
    lab.scm.fetch(&spot, &out).await.unwrap();
    let status = lab.scm.status(&spot).await.unwrap();
    assert_eq!((status.ahead, status.behind), (Some(0), Some(1)));
    assert!(status.fetched_ms.unwrap() > first);
    assert_eq!(status.default_branch.as_deref(), Some("main"));
    assert!(status.on_default);
    assert_eq!(lab.git(&repo, &["for-each-ref", "refs/heads", "refs/tags"]), locals);
    assert!(out.lines().iter().all(|l| !l.contains(bare.to_str().unwrap())), "{:?}", out.lines());
}
