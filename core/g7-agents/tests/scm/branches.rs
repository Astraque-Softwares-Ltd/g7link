// SPDX-License-Identifier: MPL-2.0
//! Branches, switching, and worktrees.

use super::*;

// ---- Branches and switching ----

#[tokio::test]
async fn switching_carries_changes_only_when_asked_and_never_overwrites() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    lab.git(&repo, &["branch", "plain"]);
    lab.git(&repo, &["checkout", "-q", "-b", "clash"]);
    write(&repo, "tracked.txt", "on clash\n");
    lab.commit(&repo, "clash");
    lab.git(&repo, &["checkout", "-q", "main"]);
    let marker = lab.root.join("checked-out");
    hook(&repo, "post-checkout", &format!("echo 'post-checkout ran'\necho x >> '{}'", marker.display()));
    let spot = lab.spot(&repo).await;
    let out = Lines::new();

    assert_eq!(lab.scm.switch(&spot, &SwitchTo::Local("plain".into()), false, &out).await.unwrap(), "plain");
    assert!(out.lines().iter().any(|l| l == "post-checkout ran"));
    assert!(marker.exists());
    lab.scm.switch(&spot, &SwitchTo::Local("main".into()), false, &out).await.unwrap();

    write(&repo, "sub/s.txt", "carried\n");
    assert_eq!(
        reason(lab.scm.switch(&spot, &SwitchTo::Local("plain".into()), false, &out).await),
        Reason::Dirty
    );
    assert_eq!(lab.git(&repo, &["symbolic-ref", "--short", "HEAD"]), "main");
    lab.scm.switch(&spot, &SwitchTo::Local("plain".into()), true, &out).await.unwrap();
    assert_eq!(fs::read_to_string(repo.join("sub/s.txt")).unwrap(), "carried\n");
    lab.scm.switch(&spot, &SwitchTo::Local("main".into()), true, &out).await.unwrap();

    write(&repo, "tracked.txt", "mine\n");
    let out = Lines::new();
    assert_eq!(
        reason(lab.scm.switch(&spot, &SwitchTo::Local("clash".into()), true, &out).await),
        Reason::WouldOverwrite
    );
    assert!(out.lines().iter().any(|l| l.contains("tracked.txt")), "{:?}", out.lines());
    assert_eq!(lab.git(&repo, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(fs::read_to_string(repo.join("tracked.txt")).unwrap(), "mine\n");
}

#[tokio::test]
async fn names_are_looked_up_and_new_names_checked_before_git_runs() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    lab.git(&repo, &["branch", "taken"]);
    let (bin, log) = recording_git(&lab);
    let scm = lab.scm_with(bin);
    let spot = scm.spot(&repo).await.unwrap();
    scm.branches(&spot, None).await.unwrap();
    let before = calls(&log).len();
    let out = Lines::new();
    for name in ["missing", "--discard-changes", "-f", "origin/main"] {
        assert_eq!(
            reason(scm.switch(&spot, &SwitchTo::Local(name.into()), true, &out).await),
            Reason::NotFound,
            "{name}"
        );
        assert_eq!(
            reason(scm.switch(&spot, &SwitchTo::Track(name.into()), true, &out).await),
            Reason::NotFound,
            "{name}"
        );
    }
    let long = "a".repeat(101);
    for name in ["-x", "@", "a..b", "x.lock", "a b", "HEAD", long.as_str()] {
        assert_eq!(
            reason(scm.switch(&spot, &SwitchTo::New(name.into()), true, &out).await),
            Reason::BadName,
            "{name}"
        );
    }
    assert_eq!(reason(scm.switch(&spot, &SwitchTo::New("taken".into()), true, &out).await), Reason::Exists);
    let ran = calls(&log);
    assert!(ran[before..].iter().all(|c| !c.starts_with("switch")), "{:?}", &ran[before..]);
    assert_eq!(scm.switch(&spot, &SwitchTo::New("feat/new".into()), false, &out).await.unwrap(), "feat/new");
    let listed = scm.branches(&spot, Some("FEAT")).await.unwrap();
    assert_eq!(listed.branches.len(), 1);
    assert_eq!(listed.current.as_deref(), Some("feat/new"));
}

#[tokio::test]
async fn a_branch_open_in_another_worktree_is_listed_and_not_switched_to() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let other = lab.root.join("elsewhere");
    lab.git(&repo, &["worktree", "add", "-q", "-b", "busy", other.to_str().unwrap()]);
    let spot = lab.spot(&repo).await;
    let listed = lab.scm.branches(&spot, None).await.unwrap();
    let busy = listed.branches.iter().find(|b| b.name == "busy").unwrap();
    assert_eq!(busy.worktree.as_deref(), Some("elsewhere"));
    let out = Lines::new();
    assert_eq!(
        reason(lab.scm.switch(&spot, &SwitchTo::Local("busy".into()), false, &out).await),
        Reason::InWorktree
    );
}

#[tokio::test]
async fn a_remote_branch_is_tracked_into_a_local_one() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    lab.git(&repo, &["push", "-q", "origin", "main", "main:theirs"]);
    lab.git(&repo, &["fetch", "-q", "origin"]);
    let spot = lab.spot(&repo).await;
    let listed = lab.scm.branches(&spot, None).await.unwrap();
    assert!(
        listed.branches.iter().any(|b| b.name == "origin/theirs" && b.remote.as_deref() == Some("origin"))
    );
    let out = Lines::new();
    assert_eq!(
        lab.scm.switch(&spot, &SwitchTo::Track("origin/theirs".into()), false, &out).await.unwrap(),
        "theirs"
    );
    assert_eq!(lab.git(&repo, &["rev-parse", "--abbrev-ref", "theirs@{upstream}"]), "origin/theirs");
    assert_eq!(
        reason(lab.scm.switch(&spot, &SwitchTo::Track("origin/main".into()), false, &out).await),
        Reason::Exists
    );
}

// ---- Worktrees ----

#[tokio::test]
async fn worktrees_are_added_under_the_root_and_removed_only_when_clean() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    lab.git(&repo, &["branch", "base"]);
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    lab.git(&repo, &["push", "-q", "origin", "main"]);
    let spot = lab.spot(&repo).await;
    let root = lab.root.join("data/g7-agents/worktrees/f1");
    let out = Lines::new();
    let from_head = lab.scm.worktree_add(&spot, &root, "g7/x", None, &out).await.unwrap();
    let from_base = lab.scm.worktree_add(&spot, &root, "g7-x", Some("base"), &out).await.unwrap();
    assert_ne!(from_head, from_base);
    for path in [&from_head, &from_base] {
        assert!(path.starts_with(&root));
        assert!(path.file_name().unwrap().to_string_lossy().starts_with("g7-x-"));
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o700);
    }
    assert_eq!(fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(reason(lab.scm.worktree_add(&spot, &root, "g7/x", None, &out).await), Reason::Exists);
    assert_eq!(
        reason(lab.scm.worktree_add(&spot, &root, "g7/y", Some("nope"), &out).await),
        Reason::NotFound
    );
    assert_eq!(lab.git(&from_head, &["symbolic-ref", "--short", "HEAD"]), "g7/x");
    assert!(lab.try_git(&from_head, &["rev-parse", "--abbrev-ref", "g7/x@{upstream}"]).stdout.is_empty());

    let there = lab.spot(&from_head).await;
    assert!(there.linked());
    let status = lab.scm.status(&there).await.unwrap();
    assert_eq!(status.branch.as_deref(), Some("g7/x"));
    lab.git(
        &from_head,
        &["-c", "user.name=W", "-c", "user.email=w@localhost", "commit", "-q", "--allow-empty", "-m", "w1"],
    );
    lab.git(
        &from_head,
        &["-c", "user.name=W", "-c", "user.email=w@localhost", "commit", "-q", "--allow-empty", "-m", "w2"],
    );
    write(&from_head, "untracked.txt", "u\n");
    assert_eq!(reason(lab.scm.worktree_remove(&spot, &from_head).await), Reason::Dirty);
    assert!(from_head.join("untracked.txt").exists());
    fs::remove_file(from_head.join("untracked.txt")).unwrap();
    let listed = lab.scm.worktrees(&spot).await.unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed[0].main);
    let unpushed = lab.scm.worktree_remove(&spot, &from_head).await.unwrap();
    assert_eq!((unpushed.commits, unpushed.branch.as_deref()), (2, Some("g7/x")));
    assert!(!from_head.exists());
    assert_eq!(lab.git(&repo, &["rev-list", "--count", "main..g7/x"]), "2");
    assert_eq!(reason(lab.scm.worktree_remove(&spot, &from_head).await), Reason::NotFound);
    assert_eq!(reason(lab.scm.worktree_remove(&spot, &repo).await), Reason::NotFound);
}

// ---- A restore point inside a linked worktree is in tests/git.rs ----

#[tokio::test]
async fn restore_points_still_work_beside_source_control() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let place =
        Place::new(lab.git.clone(), &git::checkpoints_dir(&lab.root.join("data")), "f1", &repo).unwrap();
    let pre = git::pre_ref("0123456789abcdef0123456789abcdef", 1).unwrap();
    assert!(matches!(git::capture(&place, &pre, git::PRE_BUDGET).await, Capture::Ready { .. }));
}
