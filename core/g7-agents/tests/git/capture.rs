// SPDX-License-Identifier: MPL-2.0
//! Capturing a restore point: what it records, and what it leaves alone.

use super::*;

// ---- Capture leaves the user's state alone (§U11.1 G, reconcile §1) ----

#[tokio::test]
async fn capture_leaves_the_users_repository_alone_and_records_the_work_tree() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    write(&repo, "stashed.txt", "x\n");
    lab.git(&repo, &["add", "stashed.txt"]);
    lab.git(&repo, &["stash", "push", "-q", "-m", "kept"]);
    write(&repo, "tracked.txt", "a\nstaged\n");
    lab.git(&repo, &["add", "tracked.txt"]);
    write(&repo, "tracked.txt", "a\nstaged\nunstaged\n");
    write(&repo, "sub/new.txt", "untracked\n");
    write(&repo, "build/out.bin", "ignored\n");
    let state = user_state(&lab, &repo);
    let files = listing(&repo.join(".git"));

    let place = lab.place(&repo);
    let (oid, tree, head, skipped) =
        ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert!(skipped.is_empty());
    assert!(head.starts_with("refs/heads/main ") && head.len() == "refs/heads/main ".len() + 40, "{head}");
    assert_eq!(user_state(&lab, &repo), state);
    assert_eq!(listing(&repo.join(".git")), files);

    let paths = lab.tree(&place, &oid);
    assert!(paths.contains_key("sub/new.txt"));
    assert!(!paths.contains_key("build/out.bin"));
    assert_eq!(lab.blob(&place, &paths["tracked.txt"]), b"a\nstaged\nunstaged\n");
    let whole = lab.git(
        &lab.root,
        &[&format!("--git-dir={}", place.repo().display()), "rev-parse", &format!("{oid}^{{tree}}")],
    );
    assert_eq!(tree, whole);
    assert_eq!(
        lab.git(
            &lab.root,
            &[&format!("--git-dir={}", place.repo().display()), "rev-parse", &pre_ref(THREAD, 1).unwrap()]
        ),
        oid
    );

    // Nothing changed: the same files make the same tree.
    let (_, again, _, _) = ready(git::capture(&place, &post_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_eq!(again, tree);
    assert_eq!(listing(&repo.join(".git")), files);
}

#[tokio::test]
async fn a_sub_folder_capture_records_that_folder_from_the_top_level() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let sub = repo.join("sub");
    let place = lab.place(&sub);
    let (a, tree_a, _, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    write(&repo, "tracked.txt", "changed outside\n");
    write(&repo, "sub/s.txt", "changed inside\n");
    let (b, tree_b, _, _) = ready(git::capture(&place, &post_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_ne!(tree_a, tree_b);
    let paths = lab.tree(&place, &b);
    assert_eq!(lab.blob(&place, &paths["sub/s.txt"]), b"changed inside\n");
    // Outside the folder the tree holds the index's version, not the work tree's.
    assert_eq!(lab.blob(&place, &paths["tracked.txt"]), b"a\n");
    let stats = turn_stats(&place, &a, &b).await.unwrap();
    let rows: Vec<(&str, FileStatus)> = stats.rows.iter().map(|r| (r.path.as_str(), r.status)).collect();
    assert_eq!(rows, vec![("s.txt", FileStatus::Modified)]);
    assert_eq!((stats.files, stats.adds, stats.dels), (1, 1, 1));
}

#[tokio::test]
async fn objects_the_user_has_are_borrowed_not_copied_and_nothing_can_be_pushed() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let remote = lab.root.join("remote.git");
    lab.git(&lab.root, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    lab.git(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    let place = lab.place(&repo);
    let (oid, _, _, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    let blob = lab.git(&repo, &["rev-parse", "HEAD:tracked.txt"]);
    assert_eq!(lab.tree(&place, &oid)["tracked.txt"], blob);
    assert!(!place.repo().join("objects").join(&blob[..2]).join(&blob[2..]).exists());
    let alternates = fs::read_to_string(place.repo().join("objects/info/alternates")).unwrap();
    assert_eq!(alternates.trim(), repo.join(".git/objects").to_str().unwrap());
    assert_eq!(fs::metadata(place.repo()).unwrap().permissions().mode() & 0o777, 0o700);

    lab.git(&repo, &["push", "-q", "--mirror", "origin"]);
    let sent = lab.git(&remote, &["for-each-ref", "--format=%(refname)"]);
    assert!(sent.contains("refs/heads/main"));
    assert!(!sent.contains("g7"), "{sent}");
    assert!(lab.git(&repo, &["for-each-ref"]).lines().all(|l| !l.contains("g7")));
}

// ---- Hooks, signing, identity (§U11.1 G; reconcile §4) ----

const HOOKS: [&str; 7] = [
    "pre-commit",
    "commit-msg",
    "post-commit",
    "post-checkout",
    "reference-transaction",
    "pre-auto-gc",
    "post-index-change",
];

pub(super) fn plant_hooks(dir: &Path, marker: &Path) {
    fs::create_dir_all(dir).unwrap();
    for hook in HOOKS {
        let path = dir.join(hook);
        fs::write(&path, format!("#!/bin/sh\necho {hook} >> '{}'\n", marker.display())).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[tokio::test]
async fn no_hook_of_the_users_runs_and_signing_or_identity_settings_dont_matter() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let marker = lab.root.join("hook-ran");
    plant_hooks(&repo.join(".git/hooks"), &marker);
    plant_hooks(&lab.root.join("global-hooks"), &marker);
    fs::write(
        lab.root.join("gitconfig"),
        format!(
            "[init]\n\tdefaultBranch = main\n[core]\n\thooksPath = {}\n[commit]\n\tgpgsign = true\n[gpg]\n\tprogram = /bin/false\n[user]\n\tuseConfigOnly = true\n",
            lab.root.join("global-hooks").display()
        ),
    )
    .unwrap();
    // The repository's own identity goes: there is none anywhere now.
    lab.git(&repo, &["config", "--unset", "user.name"]);
    lab.git(&repo, &["config", "--unset", "user.email"]);
    write(&repo, "tracked.txt", "changed\n");
    let place = lab.place(&repo);
    let (a, _, _, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    ready(git::capture(&place, &post_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert!(delete_refs(&place, &turn_refs(THREAD, 1).unwrap()).await.unwrap() == 2);
    assert!(!marker.exists(), "a hook ran: {:?}", fs::read_to_string(&marker));
    assert!(!a.is_empty());
    // The hooks are live: the user's own ref update runs one.
    lab.git(&repo, &["update-ref", "refs/heads/probe", "HEAD"]);
    assert!(fs::read_to_string(&marker).unwrap().contains("reference-transaction"));
}

// ---- Locks and work in progress (reconcile §4) ----

#[tokio::test]
async fn a_held_index_lock_doesnt_stop_a_capture_but_a_rebase_or_merge_does() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let place = lab.place(&repo);
    fs::write(repo.join(".git/index.lock"), "someone else's").unwrap();
    ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_eq!(fs::read(repo.join(".git/index.lock")).unwrap(), b"someone else's");
    fs::remove_file(repo.join(".git/index.lock")).unwrap();

    // A rebase stopped on a conflict.
    lab.git(&repo, &["checkout", "-q", "-b", "side"]);
    write(&repo, "tracked.txt", "side\n");
    lab.commit(&repo, "side");
    lab.git(&repo, &["checkout", "-q", "main"]);
    write(&repo, "tracked.txt", "main\n");
    lab.commit(&repo, "main");
    let rebase = lab.try_git(&repo, &["rebase", "side"]);
    assert!(!rebase.status.success());
    assert!(repo.join(".git/rebase-merge").exists() || repo.join(".git/rebase-apply").exists());
    assert_eq!(
        git::capture(&place, &pre_ref(THREAD, 2).unwrap(), PRE_BUDGET).await,
        Capture::Missing(CheckpointWhy::Busy)
    );
    lab.git(&repo, &["rebase", "--abort"]);

    // A merge stopped on a conflict.
    assert!(!lab.try_git(&repo, &["merge", "-q", "side"]).status.success());
    assert!(repo.join(".git/MERGE_HEAD").exists());
    assert_eq!(
        git::capture(&place, &pre_ref(THREAD, 3).unwrap(), PRE_BUDGET).await,
        Capture::Missing(CheckpointWhy::Busy)
    );
    lab.git(&repo, &["merge", "--abort"]);
    ready(git::capture(&place, &pre_ref(THREAD, 4).unwrap(), PRE_BUDGET).await);
}

// ---- HEAD shapes ----

#[tokio::test]
async fn detached_unborn_and_moved_heads_are_recorded_as_they_are() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let place = lab.place(&repo);
    let commit = lab.git(&repo, &["rev-parse", "HEAD"]);
    lab.git(&repo, &["checkout", "-q", "--detach"]);
    let (_, _, head, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_eq!(head, format!("detached {commit}"));
    lab.git(&repo, &["checkout", "-q", "main"]);

    // A branch switched and a commit made during the turn.
    let (pre, _, head_a, _) = ready(git::capture(&place, &pre_ref(THREAD, 2).unwrap(), PRE_BUDGET).await);
    lab.git(&repo, &["checkout", "-q", "-b", "agent"]);
    write(&repo, "committed.txt", "c\n");
    lab.commit(&repo, "agent");
    let (post, _, head_b, _) = ready(git::capture(&place, &post_ref(THREAD, 2).unwrap(), PRE_BUDGET).await);
    assert_ne!(head_a, head_b);
    assert!(head_b.starts_with("refs/heads/agent "));
    let stats = turn_stats(&place, &pre, &post).await.unwrap();
    assert_eq!(
        stats.rows.iter().map(|r| (r.path.as_str(), r.status)).collect::<Vec<_>>(),
        vec![("committed.txt", FileStatus::Added)]
    );

    // No commit at all, one file.
    let empty = lab.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    lab.git(&empty, &["init", "-q"]);
    write(&empty, "only.txt", "1\n");
    let place = lab.place(&empty);
    let (oid, _, head, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_eq!(head, "refs/heads/main unborn");
    assert_eq!(lab.tree(&place, &oid).keys().collect::<Vec<_>>(), vec!["only.txt"]);
}

// ---- Not git ----

#[tokio::test]
async fn a_folder_outside_git_or_refused_for_its_owner_or_gone_is_not_git() {
    let Some(lab) = Lab::new() else { return };
    let plain = lab.root.join("plain");
    write(&plain, "a.txt", "a\n");
    assert_eq!(
        git::capture(&lab.place(&plain), &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await,
        Capture::NotGit
    );
    // Cached: asked again at once, git isn't run (the answer is the same).
    assert_eq!(
        git::capture(&lab.place(&plain), &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await,
        Capture::NotGit
    );

    let repo = lab.repo("u");
    let mut env = lab.env.clone();
    env.push(("GIT_TEST_ASSUME_DIFFERENT_OWNER".into(), "1".into()));
    let other_owner = lab.place_with(Git::with_bin(lab.real.clone(), &env), &repo);
    assert_eq!(git::capture(&other_owner, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await, Capture::NotGit);
    assert!(!other_owner.repo().exists());

    let gone = lab.root.join("gone");
    assert_eq!(
        git::capture(&lab.place(&gone), &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await,
        Capture::NotGit
    );
}

/// A `git` earlier on `PATH` that runs `script` before the real one.
pub(super) fn shim(lab: &Lab, name: &str, script: &str) -> Arc<Git> {
    let dir = lab.root.join(name);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("git");
    fs::write(&path, format!("#!/bin/sh\n{script}\nexec '{}' \"$@\"\n", lab.real.display())).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    // A process another test forked while the script was open for writing
    // holds it until it execs, and running the script then fails as busy
    // (which the probe reads as "not git"). Once one run gets through, no
    // such process is left.
    for _ in 0..200 {
        match Command::new(&path).arg("--version").output() {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(e) => panic!("the shim doesn't run: {e}"),
        }
    }
    let mut env = lab.env.clone();
    let path_var =
        std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&env[0].1))).unwrap();
    env[0].1 = path_var;
    let git = Git::new(&env).unwrap();
    assert_eq!(git.bin(), lab.root.join(name).join("git"));
    git
}

#[tokio::test]
async fn a_folder_removed_mid_capture_is_not_git_and_leaves_no_lock() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    write(&repo, "sub/new.txt", "n\n");
    let sub = repo.join("sub");
    let git =
        shim(&lab, "shim", &format!("case \" $* \" in *\" ls-files \"*) rm -rf '{}';; esac", sub.display()));
    let place = lab.place_with(git, &sub);
    assert_eq!(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await, Capture::NotGit);
    assert!(no_locks(place.repo()));
}

fn no_locks(repo: &Path) -> bool {
    fn walk(dir: &Path) -> bool {
        fs::read_dir(dir).into_iter().flatten().flatten().all(|e| {
            let p = e.path();
            !p.to_string_lossy().ends_with(".lock") && (!p.is_dir() || walk(&p))
        })
    }
    walk(repo)
}

// ---- Size rules (reconcile §2) ----

#[tokio::test]
async fn large_new_and_changed_files_are_left_out_and_listed() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    sparse(&repo, "tracked-big.bin", 11 * MIB);
    lab.commit(&repo, "big");
    let place = lab.place(&repo);
    ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);

    sparse(&repo, "new-big.bin", 11 * MIB);
    sparse(&repo, "tracked-big.bin", 11 * MIB + 1);
    write(&repo, "small.txt", "s\n");
    let (oid, _, _, mut skipped) =
        ready(git::capture(&place, &post_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    skipped.sort();
    assert_eq!(skipped, vec!["new-big.bin", "tracked-big.bin"]);
    let paths = lab.tree(&place, &oid);
    assert!(paths.contains_key("small.txt"));
    assert!(!paths.contains_key("new-big.bin"));
    let stats = turn_stats(&place, &pre_ref(THREAD, 1).unwrap(), &oid).await.unwrap();
    let rows: Vec<(&str, FileStatus)> = stats.rows.iter().map(|r| (r.path.as_str(), r.status)).collect();
    assert_eq!(
        rows,
        vec![
            ("small.txt", FileStatus::Added),
            ("new-big.bin", FileStatus::Unrecorded),
            ("tracked-big.bin", FileStatus::Unrecorded)
        ]
    );
    assert_eq!((stats.files, stats.skipped), (1, 2));
}

#[tokio::test]
async fn past_48_mib_the_largest_are_left_out_and_too_many_left_out_is_large() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    for name in ["a", "b", "c", "d", "e"] {
        sparse(&repo, &format!("nine/{name}.bin"), 9 * MIB);
    }
    sparse(&repo, "nine/five.bin", 5 * MIB);
    let place = lab.place(&repo);
    let (_, _, _, skipped) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    assert_eq!(skipped, vec!["nine/e.bin"]);

    let many = lab.repo("many");
    for i in 0..=200 {
        sparse(&many, &format!("big/{i:03}.bin"), 11 * MIB);
    }
    let place = lab.place(&many);
    assert_eq!(
        git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await,
        Capture::Missing(CheckpointWhy::Large)
    );
    assert!(no_locks(place.repo()));
}

#[tokio::test]
async fn more_than_50000_new_files_is_large() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    for d in 0..=50 {
        let dir = repo.join(format!("gen/{d:02}"));
        fs::create_dir_all(&dir).unwrap();
        for f in 0..1000 {
            if d * 1000 + f > 50_000 {
                break;
            }
            fs::File::create(dir.join(format!("{f:03}"))).unwrap();
        }
    }
    let place = lab.place(&repo);
    assert_eq!(
        git::capture(&place, &pre_ref(THREAD, 1).unwrap(), Duration::from_secs(20)).await,
        Capture::Missing(CheckpointWhy::Large)
    );
}

// ---- The time budget ----

#[tokio::test]
async fn a_git_past_the_budget_is_slow_its_process_group_killed_and_no_lock_left() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    write(&repo, "new.txt", "n\n");
    let pid_file = lab.root.join("sleeper.pid");
    let git = shim(
        &lab,
        "slow",
        &format!("case \" $* \" in *\" add \"*) sleep 30 & echo $! > '{}'; wait;; esac", pid_file.display()),
    );
    let place = lab.place_with(git, &repo);
    let started = Instant::now();
    let got = git::capture(&place, &pre_ref(THREAD, 1).unwrap(), Duration::from_secs(2)).await;
    assert_eq!(got, Capture::Missing(CheckpointWhy::Slow));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let pid = fs::read_to_string(&pid_file).unwrap();
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));
    let deadline = Instant::now() + Duration::from_secs(3);
    while proc.exists() && Instant::now() < deadline {
        let state = fs::read_to_string(proc.join("stat")).unwrap_or_default();
        if state.split(' ').nth(2) == Some("Z") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let state = fs::read_to_string(proc.join("stat")).unwrap_or_default();
    assert!(state.is_empty() || state.split(' ').nth(2) == Some("Z"), "the sleeper lives: {state}");
    assert!(no_locks(place.repo()));
    // The repository is still usable afterwards.
    ready(git::capture(&lab.place(&repo), &pre_ref(THREAD, 2).unwrap(), PRE_BUDGET).await);
}
