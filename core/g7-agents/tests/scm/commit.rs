// SPDX-License-Identifier: MPL-2.0
//! Hooks, what a commit takes, what stops one, and its review.

use super::*;

// ---- Hooks ----

#[tokio::test]
async fn commit_hooks_run_in_order_and_their_lines_reach_the_job() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let marker = lab.root.join("marker");
    let m = marker.display();
    hook(
        &repo,
        "pre-commit",
        &format!("echo pre >> '{m}'\necho 'pre-commit says hi'\ncat > /dev/null\necho 'stdin ended' >&2"),
    );
    hook(&repo, "commit-msg", &format!("echo msg >> '{m}'\necho 'commit-msg checked' >&2"));
    write(&repo, "tracked.txt", "b\n");
    let (spot, status) = lab.status(&repo).await;
    let out = Lines::new();
    let made = tokio::time::timeout(
        Duration::from_secs(60),
        lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "With hooks", None, &out, &Stop::new()),
    )
    .await
    .expect("a hook reading stdin gets end-of-file")
    .unwrap();
    assert_eq!(made.subject, "With hooks");
    assert_eq!(fs::read_to_string(&marker).unwrap(), "pre\nmsg\n");
    let lines = out.lines();
    let at = |s: &str| lines.iter().position(|l| l.contains(s)).unwrap_or_else(|| panic!("{s} in {lines:?}"));
    assert!(at("pre-commit says hi") < at("commit-msg checked"));
    assert!(at("stdin ended") < at("commit-msg checked"));
}

#[tokio::test]
async fn a_hook_that_says_no_leaves_no_commit_and_the_picked_files_staged() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    hook(&repo, "pre-commit", "echo 'lint failed: x' >&2\nexit 1");
    write(&repo, "tracked.txt", "b\n");
    write(&repo, "sub/s.txt", "other\n");
    let head = lab.head(&repo);
    let (spot, status) = lab.status(&repo).await;
    let out = Lines::new();
    let failed =
        lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &Stop::new()).await;
    assert_eq!(reason(failed), Reason::Hook);
    assert!(out.lines().iter().any(|l| l == "lint failed: x"), "{:?}", out.lines());
    assert!(!out.lines().iter().any(|l| l.contains("nothing to commit")));
    assert_eq!(lab.head(&repo), head);
    assert_eq!(lab.staged(&repo), "tracked.txt");
    assert_eq!(fs::read_to_string(repo.join("sub/s.txt")).unwrap(), "other\n");
}

#[tokio::test]
async fn stop_kills_a_sleeping_hook_and_no_commit_is_made() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let child = lab.root.join("child.pid");
    hook(&repo, "pre-commit", &format!("sleep 300 &\necho $! > '{}'\nwait", child.display()));
    write(&repo, "tracked.txt", "b\n");
    let head = lab.head(&repo);
    let (spot, status) = lab.status(&repo).await;
    let out = Lines::new();
    let stop = Stop::new();
    let stopper = stop.clone();
    let pid_file = child.clone();
    tokio::spawn(async move {
        for _ in 0..200 {
            if pid_file.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        stopper.stop();
    });
    let started = std::time::Instant::now();
    let stopped = lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &stop).await;
    assert_eq!(reason(stopped), Reason::Stopped);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(lab.head(&repo), head);
    let pid: i32 = fs::read_to_string(&child).unwrap().trim().parse().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let alive = Path::new(&format!("/proc/{pid}")).exists()
        && !fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default().contains(") Z ");
    assert!(!alive, "the hook's child was killed with the group");
}

#[tokio::test]
async fn reads_never_run_a_hook_a_monitor_an_external_diff_or_a_text_converter() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let marker = lab.root.join("ran");
    let m = marker.display();
    for name in
        ["pre-commit", "post-checkout", "post-index-change", "reference-transaction", "fsmonitor-watchman"]
    {
        hook(&repo, name, &format!("echo {name} >> '{m}'\nexit 1"));
    }
    let tool = lab.root.join("bin/tool");
    script(&tool, &format!("echo tool >> '{m}'\nexit 1"));
    let tool = tool.to_str().unwrap();
    lab.git(&repo, &["config", "core.fsmonitor", tool]);
    lab.git(&repo, &["config", "diff.external", tool]);
    lab.git(&repo, &["config", "diff.conv.textconv", tool]);
    lab.git(&repo, &["config", "log.showSignature", "true"]);
    lab.git(&repo, &["config", "gpg.program", tool]);
    write(&repo, ".gitattributes", "*.txt diff=conv\n");
    write(&repo, "tracked.txt", "b\n");
    write(&repo, "new.txt", "n\n");
    write(&repo, "dir/inner.txt", "i\n");

    let (spot, status) = lab.status(&repo).await;
    assert_eq!(status.total, 4);
    for path in ["tracked.txt", "new.txt", "dir/"] {
        lab.scm.patch(&spot, &status, path, 0).await.unwrap();
    }
    lab.scm.branches(&spot, None).await.unwrap();
    lab.scm.review(&spot, &status, &paths(&["tracked.txt", "new.txt", "dir/"])).await.unwrap();
    assert!(!marker.exists(), "ran: {}", fs::read_to_string(&marker).unwrap_or_default());
}

// ---- What a commit takes ----

#[tokio::test]
async fn a_commit_takes_only_the_ticked_files_and_leaves_the_users_staging_alone() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    write(&repo, "sub/b.txt", "b\n");
    write(&repo, "gone.txt", "g\n");
    write(&repo, "removed.txt", "r\n");
    lab.commit(&repo, "two");
    lab.git(&repo, &["rm", "-q", "removed.txt"]);
    write(&repo, "tracked.txt", "ticked\n");
    write(&repo, "mine.txt", "staged by the user\n");
    lab.git(&repo, &["add", "mine.txt"]);
    fs::remove_file(repo.join("gone.txt")).unwrap();
    lab.git(&repo, &["mv", "sub/b.txt", "sub/b2.txt"]);
    write(&repo, "docs/a.md", "a\n");
    write(&repo, "docs/b/c.md", "c\n");
    write(&repo, "untouched.txt", "u\n");
    let (spot, status) = lab.status(&repo).await;
    let out = Lines::new();
    let picks = paths(&["tracked.txt", "gone.txt", "removed.txt", "sub/b2.txt", "docs/"]);
    let made =
        lab.scm.commit(&spot, &status, &picks, "Ticked\n\nBody", None, &out, &Stop::new()).await.unwrap();
    assert_eq!(made.files, 5);
    let committed = lab.git(&repo, &["show", "--name-status", "--format=", "HEAD"]);
    let mut committed: Vec<&str> = committed.lines().collect();
    committed.sort();
    assert_eq!(
        committed,
        [
            "A\tdocs/a.md",
            "A\tdocs/b/c.md",
            "D\tgone.txt",
            "D\tremoved.txt",
            "M\ttracked.txt",
            "R100\tsub/b.txt\tsub/b2.txt"
        ]
    );
    assert_eq!(lab.staged(&repo), "mine.txt");
    assert_eq!(lab.git(&repo, &["log", "-1", "--format=%B"]), "Ticked\n\nBody");
    let status = lab.scm.status(&spot).await.unwrap();
    let mut left = files(&status);
    left.sort();
    assert_eq!(
        left,
        [("mine.txt".to_owned(), Change::Added), ("untouched.txt".to_owned(), Change::Untracked)]
    );
}

#[tokio::test]
async fn all_commits_the_folder_and_nothing_to_commit_runs_nothing() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let (bin, log) = recording_git(&lab);
    let scm = lab.scm_with(bin);
    let spot = scm.spot(&repo).await.unwrap();
    let clean = scm.status(&spot).await.unwrap();
    let out = Lines::new();
    let before = calls(&log).len();
    assert_eq!(
        reason(scm.commit(&spot, &clean, &Picks::Paths(vec![]), "m", None, &out, &Stop::new()).await),
        Reason::Nothing
    );
    assert_eq!(
        reason(scm.commit(&spot, &clean, &Picks::All, "m", None, &out, &Stop::new()).await),
        Reason::Nothing
    );
    assert_eq!(
        reason(scm.commit(&spot, &clean, &paths(&["x"]), "m", None, &out, &Stop::new()).await),
        Reason::NotFound
    );
    assert_eq!(
        reason(scm.commit(&spot, &clean, &Picks::All, "   ", None, &out, &Stop::new()).await),
        Reason::BadMessage
    );
    let later = calls(&log);
    assert!(later[before..].iter().all(|c| !c.starts_with("add ") && !c.starts_with("commit ")), "{later:?}");

    write(&repo, "a.txt", "a\n");
    write(&repo, "sub/s.txt", "s2\n");
    let status = scm.status(&spot).await.unwrap();
    let made = scm.commit(&spot, &status, &Picks::All, "Everything", None, &out, &Stop::new()).await.unwrap();
    assert_eq!(made.files, 2);
    assert_eq!(scm.status(&spot).await.unwrap().total, 0);
}

// ---- index.lock, identity, signing ----

#[tokio::test]
async fn a_held_index_lock_lets_status_run_and_refuses_every_act_before_git_runs() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    lab.git(&repo, &["branch", "other"]);
    write(&repo, "tracked.txt", "b\n");
    let (bin, log) = recording_git(&lab);
    let scm = lab.scm_with(bin);
    let spot = scm.spot(&repo).await.unwrap();
    fs::write(repo.join(".git/index.lock"), "").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let status = scm.status(&spot).await.unwrap();
    assert!(status.locked);
    let before = calls(&log).len();
    let out = Lines::new();
    let picks = paths(&["tracked.txt"]);
    assert_eq!(
        reason(scm.commit(&spot, &status, &picks, "m", None, &out, &Stop::new()).await),
        Reason::GitBusy
    );
    assert_eq!(
        reason(scm.switch(&spot, &SwitchTo::Local("other".into()), true, &out).await),
        Reason::GitBusy
    );
    let root = lab.root.join("data/worktrees/f1");
    assert_eq!(reason(scm.worktree_add(&spot, &root, "g7/x", None, &out).await), Reason::GitBusy);
    assert_eq!(reason(scm.push(&spot, None, &out, &Stop::new()).await), Reason::GitBusy);
    assert_eq!(calls(&log).len(), before, "nothing ran: {:?}", &calls(&log)[before..]);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn a_lock_that_appears_after_the_checks_fails_the_commit_and_leaves_the_index() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    write(&repo, "tracked.txt", "b\n");
    let bin = lab.root.join("bin/git");
    let lock = repo.join(".git/index.lock");
    script(
        &bin,
        &format!("case \"$1\" in add) : > '{}';; esac\nexec '{}' \"$@\"", lock.display(), lab.real.display()),
    );
    let scm = lab.scm_with(bin);
    let spot = scm.spot(&repo).await.unwrap();
    let status = scm.status(&spot).await.unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let out = Lines::new();
    let failed = scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &Stop::new()).await;
    assert_eq!(reason(failed), Reason::Failed);
    assert!(out.lines().iter().any(|l| l.contains("index.lock")), "{:?}", out.lines());
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn no_identity_is_refused_before_git_runs_and_a_failing_signer_is_gits_own_line() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let anon = lab.bare_repo("anon");
    write(&anon, "a.txt", "a\n");
    let (spot, status) = lab.status(&anon).await;
    let out = Lines::new();
    assert_eq!(
        reason(lab.scm.commit(&spot, &status, &paths(&["a.txt"]), "m", None, &out, &Stop::new()).await),
        Reason::Identity
    );
    assert!(out.lines().is_empty());

    lab.git(&repo, &["config", "commit.gpgsign", "true"]);
    lab.git(&repo, &["config", "gpg.program", "/bin/false"]);
    write(&repo, "tracked.txt", "b\n");
    let head = lab.head(&repo);
    let (spot, status) = lab.status(&repo).await;
    let failed =
        lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &Stop::new()).await;
    assert_eq!(reason(failed), Reason::Failed);
    assert!(out.lines().iter().any(|l| l.contains("gpg failed to sign the data")), "{:?}", out.lines());
    assert_eq!(lab.head(&repo), head);
}

// ---- Review ----

#[tokio::test]
async fn a_review_pins_the_files_and_any_change_since_is_refused() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    write(&repo, "tracked.txt", "b\n");
    write(&repo, "docs/a.md", "a\n");
    let (spot, status) = lab.status(&repo).await;
    let picks = paths(&["tracked.txt", "docs/"]);
    let review = lab.scm.review(&spot, &status, &picks).await.unwrap();
    assert_eq!(review.id.len(), 16);
    assert_eq!(review.fingerprint, status.fingerprint);
    assert_eq!(review.files.len(), 2);
    let docs = review.files.iter().find(|f| f.path == "docs/").unwrap();
    assert!(docs.folder && docs.entries == 1 && docs.bytes == 2);
    assert_eq!(lab.scm.review(&spot, &status, &picks).await.unwrap(), review, "a review is stable");

    let out = Lines::new();
    let head = lab.head(&repo);
    for change in 0..3 {
        match change {
            0 => write(&repo, "tracked.txt", "edited\n"),
            1 => write(&repo, "docs/new.md", "n\n"),
            _ => {
                lab.git(&repo, &["commit", "-q", "--allow-empty", "-m", "moved"]);
            }
        }
        let head_now = lab.head(&repo);
        let refused = lab.scm.commit(&spot, &status, &picks, "m", Some(&review.id), &out, &Stop::new()).await;
        assert_eq!(reason(refused), Reason::Changed, "change {change}");
        assert_eq!(lab.head(&repo), head_now);
    }
    assert_ne!(lab.head(&repo), head);
    let status = lab.scm.status(&spot).await.unwrap();
    let fresh = lab.scm.review(&spot, &status, &picks).await.unwrap();
    lab.scm.commit(&spot, &status, &picks, "Reviewed", Some(&fresh.id), &out, &Stop::new()).await.unwrap();
}

// ---- Bounds ----

#[tokio::test]
async fn a_hook_printing_10000_long_lines_keeps_400_and_counts_the_rest() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    hook(
        &repo,
        "pre-commit",
        "i=0\nwhile [ $i -lt 10000 ]; do printf '%0600d\\n' $i; i=$((i+1)); done\nexit 1",
    );
    write(&repo, "tracked.txt", "b\n");
    let (spot, status) = lab.status(&repo).await;
    let out = Lines::new();
    let failed =
        lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &Stop::new()).await;
    assert_eq!(reason(failed), Reason::Hook);
    let lines = out.lines();
    assert!(lines.len() <= MAX_JOB_LINES);
    assert!(lines.iter().map(String::len).sum::<usize>() <= MAX_JOB_BYTES);
    assert!(lines.iter().all(|l| l.chars().count() <= 512));
    assert_eq!(out.dropped() as usize + lines.len(), out.next() as usize);
    assert!(out.next() >= 10_000);
}
