// SPDX-License-Identifier: MPL-2.0
//! What a folder's status says, whatever its repository is.

use super::*;

// ---- Not a repository ----

#[tokio::test]
async fn a_plain_folder_is_none_a_removed_one_reads_none_and_an_unsafe_one_is_refused() {
    let Some(lab) = Lab::new() else { return };
    let plain = lab.root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    assert_eq!(lab.scm.spot(&plain).await.unwrap_err(), NoRepo::None);
    assert_eq!(lab.scm.spot(Path::new("relative")).await.unwrap_err(), NoRepo::None);
    assert_eq!(lab.scm.spot(&lab.root.join("missing")).await.unwrap_err(), NoRepo::None);
    assert_eq!(GitStatus::without(NoRepo::None.repo()).repo, RepoState::None);

    let repo = lab.repo("r");
    let spot = lab.spot(&repo).await;
    fs::remove_dir_all(&repo).unwrap();
    assert_eq!(lab.scm.status(&spot).await.unwrap().repo, RepoState::None);

    let Some(odd) = Lab::with_env(&[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")]) else { return };
    let repo = odd.root.join("theirs");
    fs::create_dir_all(&repo).unwrap();
    odd.git(&repo, &["-c", "safe.directory=*", "init", "-q"]);
    assert_eq!(odd.scm.spot(&repo).await.unwrap_err(), NoRepo::Refused);
}

#[tokio::test]
async fn a_folder_outside_the_agent_folders_repository_is_refused() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let nested = lab.repo("r/inner");
    let worktrees = lab.root.join("data/worktrees");
    assert!(lab.scm.spot_within(&repo.join("sub"), &repo, &worktrees).await.is_ok());
    assert_eq!(lab.scm.spot_within(&nested, &repo, &worktrees).await.unwrap_err(), NoRepo::Refused);
}

// ---- HEAD shapes ----

#[tokio::test]
async fn an_unborn_repository_takes_its_first_commit_and_refuses_a_push() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.bare_repo("r");
    lab.git(&repo, &["config", "user.name", "Lab"]);
    lab.git(&repo, &["config", "user.email", "lab@localhost"]);
    write(&repo, "a.txt", "a\n");
    let (spot, status) = lab.status(&repo).await;
    assert!(status.unborn && status.branch.as_deref() == Some("main") && status.last.is_none());
    assert_eq!(files(&status), [("a.txt".to_owned(), Change::Untracked)]);
    let patch = lab.scm.patch(&spot, &status, "a.txt", 0).await.unwrap();
    assert!(patch.text.contains("+a"), "{}", patch.text);

    let out = Lines::new();
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &Stop::new()).await), Reason::NoCommits);
    let made =
        lab.scm.commit(&spot, &status, &paths(&["a.txt"]), "First", None, &out, &Stop::new()).await.unwrap();
    assert_eq!((made.subject.as_str(), made.files), ("First", 1));
    assert_eq!(made.oid7, lab.head(&repo)[..7]);
}

#[tokio::test]
async fn a_detached_head_is_said_refuses_commit_and_push_and_a_new_branch_keeps_it() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let head = lab.head(&repo);
    lab.git(&repo, &["checkout", "-q", "--detach"]);
    write(&repo, "tracked.txt", "b\n");
    let (spot, status) = lab.status(&repo).await;
    assert_eq!(status.detached.as_deref(), Some(&head[..7]));
    assert!(status.branch.is_none());
    let out = Lines::new();
    let stop = Stop::new();
    assert_eq!(
        reason(lab.scm.commit(&spot, &status, &paths(&["tracked.txt"]), "m", None, &out, &stop).await),
        Reason::Detached
    );
    assert_eq!(reason(lab.scm.push(&spot, None, &out, &stop).await), Reason::Detached);
    let name = lab.scm.switch(&spot, &SwitchTo::New("keep/it".into()), true, &out).await.unwrap();
    assert_eq!(name, "keep/it");
    assert_eq!(lab.git(&repo, &["symbolic-ref", "--short", "HEAD"]), "keep/it");
    assert_eq!(lab.head(&repo), head);
    assert_eq!(fs::read_to_string(repo.join("tracked.txt")).unwrap(), "b\n");
}

#[tokio::test]
async fn without_an_upstream_there_are_no_counts_and_a_push_sets_one_once() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let bare = lab.remote("remote.git");
    lab.git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let (spot, status) = lab.status(&repo).await;
    assert_eq!((status.upstream.as_deref(), status.ahead, status.behind), (None, None, None));
    assert_eq!(status.remote.as_deref(), Some("origin"));
    assert_eq!(status.remotes.len(), 1);
    assert!(status.remotes[0].local);

    let out = Lines::new();
    let pushed = lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap();
    assert!(pushed.set_upstream && !pushed.up_to_date);
    assert_eq!((pushed.branch.as_str(), pushed.remote.as_str()), ("main", "origin"));
    let status = lab.scm.status(&spot).await.unwrap();
    assert_eq!(
        (status.upstream.as_deref(), status.ahead, status.behind),
        (Some("origin/main"), Some(0), Some(0))
    );
    let again = lab.scm.push(&spot, None, &out, &Stop::new()).await.unwrap();
    assert!(!again.set_upstream && again.up_to_date);
    assert!(out.lines().iter().all(|l| !l.contains(bare.to_str().unwrap())), "{:?}", out.lines());
}

// ---- Status ----

#[tokio::test]
async fn status_lists_every_kind_of_change_from_the_folder_only() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    write(&repo, "sub/b.txt", "b\n");
    write(&repo, "sub/t.txt", "t\n");
    write(&repo, "sub/d.txt", "d\n");
    lab.commit(&repo, "two");
    write(&repo, "sub/s.txt", "changed\n");
    write(&repo, "sub/new.txt", "n\n");
    lab.git(&repo, &["add", "sub/new.txt"]);
    write(&repo, "sub/docs/a.md", "a\n");
    write(&repo, "sub/docs/img/p", "p\n");
    fs::remove_file(repo.join("sub/d.txt")).unwrap();
    lab.git(&repo, &["mv", "sub/b.txt", "sub/b2.txt"]);
    fs::remove_file(repo.join("sub/t.txt")).unwrap();
    std::os::unix::fs::symlink("s.txt", repo.join("sub/t.txt")).unwrap();
    write(&repo, "tracked.txt", "outside\n");

    let (spot, status) = lab.status(&repo.join("sub")).await;
    let mut got = files(&status);
    got.sort();
    assert_eq!(
        got,
        [
            ("b2.txt".to_owned(), Change::Renamed),
            ("d.txt".to_owned(), Change::Deleted),
            ("docs/".to_owned(), Change::Untracked),
            ("new.txt".to_owned(), Change::Added),
            ("s.txt".to_owned(), Change::Modified),
            ("t.txt".to_owned(), Change::Type),
        ]
    );
    let renamed = status.files.iter().find(|f| f.path == "b2.txt").unwrap();
    assert_eq!((renamed.from.as_deref(), renamed.staged), (Some("b.txt"), Staged::All));
    let folder = status.files.iter().find(|f| f.path == "docs/").unwrap();
    assert!(folder.folder);
    let modified = status.files.iter().find(|f| f.path == "s.txt").unwrap();
    assert_eq!((modified.adds, modified.dels, modified.staged), (Some(1), Some(1), Staged::None));
    assert_eq!(status.total, 6);
    assert!(!status.more);

    let patch = lab.scm.patch(&spot, &status, "docs/", 0).await.unwrap();
    assert_eq!(patch.names, ["docs/a.md", "docs/img/p"]);
    let patch = lab.scm.patch(&spot, &status, "b2.txt", 0).await.unwrap();
    assert!(patch.text.contains("rename from sub/b.txt"), "{}", patch.text);
    assert_eq!(
        lab.scm.patch(&spot, &status, "../tracked.txt", 0).await.unwrap_err().reason,
        Reason::NotFound
    );
    assert_eq!(lab.scm.patch(&spot, &status, "nope", 0).await.unwrap_err().reason, Reason::NotFound);
}

#[tokio::test]
async fn a_conflict_is_counted_and_a_merge_in_progress_stops_commit_and_switch() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    lab.git(&repo, &["checkout", "-q", "-b", "other"]);
    write(&repo, "tracked.txt", "theirs\n");
    lab.commit(&repo, "theirs");
    lab.git(&repo, &["checkout", "-q", "main"]);
    write(&repo, "tracked.txt", "ours\n");
    lab.commit(&repo, "ours");
    assert!(!lab.try_git(&repo, &["merge", "-q", "other"]).status.success());

    let (spot, status) = lab.status(&repo).await;
    assert_eq!(status.doing, Some(Doing::Merge));
    assert_eq!(status.conflicts, 1);
    assert_eq!(files(&status), [("tracked.txt".to_owned(), Change::Conflict)]);
    let out = Lines::new();
    let picks = paths(&["tracked.txt"]);
    assert_eq!(
        reason(lab.scm.commit(&spot, &status, &picks, "m", None, &out, &Stop::new()).await),
        Reason::Doing
    );
    assert_eq!(
        reason(lab.scm.switch(&spot, &SwitchTo::Local("other".into()), true, &out).await),
        Reason::Doing
    );
    fs::remove_file(repo.join(".git/MERGE_HEAD")).unwrap();
    assert_eq!(
        reason(lab.scm.commit(&spot, &status, &picks, "m", None, &out, &Stop::new()).await),
        Reason::Conflicts
    );
}

#[tokio::test]
async fn past_2000_files_the_rest_are_counted_and_the_fingerprint_follows_edits() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    for i in 0..2001 {
        fs::write(repo.join(format!("f{i:04}.txt")), "x").unwrap();
    }
    let (spot, status) = lab.status(&repo).await;
    assert_eq!((status.files.len(), status.total, status.more), (2000, 2001, true));
    let again = lab.scm.status(&spot).await.unwrap();
    assert_eq!(again.fingerprint, status.fingerprint);
    assert_eq!(status.fingerprint.len(), 16);

    write(&repo, "tracked.txt", "b\n");
    let edited = lab.scm.status(&spot).await.unwrap();
    assert_ne!(edited.fingerprint, status.fingerprint);
    std::thread::sleep(Duration::from_millis(20));
    write(&repo, "tracked.txt", "c\n");
    let same_line = lab.scm.status(&spot).await.unwrap();
    assert_ne!(
        same_line.fingerprint, edited.fingerprint,
        "an edit that leaves git's line alike still counts"
    );
}

#[tokio::test]
async fn odd_paths_are_listed_and_committed_byte_for_byte() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let newline = "two\nlines.txt";
    let quote = "say \"hi\".txt";
    let raw: &[u8] = b"bytes-\xff\xfe.txt";
    write(&repo, newline, "n\n");
    write(&repo, quote, "q\n");
    fs::write(repo.join(std::ffi::OsStr::from_bytes(raw)), "r\n").unwrap();
    let (spot, status) = lab.status(&repo).await;
    let mut names: Vec<String> = status.files.iter().map(|f| f.path.clone()).collect();
    names.sort();
    assert_eq!(names, ["bytes-\u{fffd}\u{fffd}.txt", quote, newline]);
    let review = lab.scm.review(&spot, &status, &Picks::Paths(names.clone())).await.unwrap();
    let out = Lines::new();
    let made = lab
        .scm
        .commit(&spot, &status, &Picks::Paths(names), "Odd names", Some(&review.id), &out, &Stop::new())
        .await;
    assert_eq!(made.unwrap().files, 3);
    let listed = lab.try_git(&repo, &["ls-files", "-z"]).stdout;
    assert!(listed.split(|&b| b == 0).any(|p| p == raw), "the raw name is committed as it is");
    assert!(listed.split(|&b| b == 0).any(|p| p == newline.as_bytes()));
    assert_eq!(lab.scm.status(&spot).await.unwrap().total, 0);
}

#[tokio::test]
async fn a_20_mib_patch_is_cut_and_flagged() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("r");
    let line = "y".repeat(99) + "\n";
    fs::write(repo.join("big.txt"), line.repeat(200_000)).unwrap();
    lab.commit(&repo, "big");
    fs::write(repo.join("big.txt"), line.replace('y', "z").repeat(200_000)).unwrap();
    let (spot, status) = lab.status(&repo).await;
    let mut offset = 0;
    let mut whole = 0;
    loop {
        let page = lab.scm.patch(&spot, &status, "big.txt", offset).await.unwrap();
        assert!(page.truncated && !page.binary);
        whole += page.text.len();
        match page.next {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert!(whole <= g7_agents::api::MAX_PATCH_FILE && whole > 0);
}
