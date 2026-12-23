// SPDX-License-Identifier: MPL-2.0
//! Going back to a restore point.

use super::capture::{plant_hooks, shim};
use super::*;

// ---- Restore (§U5.5; reconcile §2-§4) ----

/// A repository at a restore point (turn 1's *pre*), then changed by "the
/// agent" and recorded (turn 1's *post*).
struct Turned {
    lab: Lab,
    repo: PathBuf,
    place: Place,
    pre: String,
    post: String,
}

async fn turned(folder: Option<&str>, before: impl Fn(&Path), agent: impl Fn(&Path)) -> Option<Turned> {
    let lab = Lab::new()?;
    let repo = lab.repo("u");
    before(&repo);
    lab.commit(&repo, "base");
    let place = lab.place(&folder.map_or(repo.clone(), |f| repo.join(f)));
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    ready(git::capture(&place, &pre, PRE_BUDGET).await);
    agent(&repo);
    ready(git::capture(&place, &post, PRE_BUDGET).await);
    Some(Turned { lab, repo, place, pre, post })
}

fn actions(plan: &RestorePlan) -> BTreeMap<String, (RewindAction, bool)> {
    plan.files.iter().map(|f| (f.path.clone(), (f.action, f.later))).collect()
}

fn read(repo: &Path, rel: &str) -> Option<String> {
    fs::read_to_string(repo.join(rel)).ok()
}

#[tokio::test]
async fn a_rewind_puts_back_exactly_what_it_listed_and_undo_puts_back_the_rest() {
    let Some(t) = turned(
        None,
        |repo| {
            write(repo, "gone.txt", "was here\n");
            write(repo, "deep/keep/k.txt", "k\n");
            write(repo, "link-target.txt", "target\n");
            std::os::unix::fs::symlink("link-target.txt", repo.join("was-link")).unwrap();
        },
        |repo| {
            write(repo, "tracked.txt", "agent\n");
            fs::remove_file(repo.join("gone.txt")).unwrap();
            write(repo, "made/by/agent.txt", "new\n");
            write(repo, "build/out.bin", "ignored, never touched\n");
            fs::remove_file(repo.join("was-link")).unwrap();
            write(repo, "was-link", "now a file\n");
        },
    )
    .await
    else {
        return;
    };
    let (lab, repo, place) = (&t.lab, &t.repo, &t.place);
    // After the agent's last turn: the user edits, and a link to outside the folder appears.
    write(repo, "sub/s.txt", "the user's own edit\n");
    let outside = lab.root.join("outside");
    write(&outside, "precious.txt", "p\n");
    std::os::unix::fs::symlink(&outside, repo.join("made/link-out")).unwrap();
    let fifo = repo.join("made/fifo");
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let state = user_state(lab, repo);
    let files = listing(&repo.join(".git"));

    let plan = plan_restore(place, THREAD, &t.pre, Some(&t.post), &[]).await.unwrap();
    let want: BTreeMap<String, (RewindAction, bool)> = [
        ("tracked.txt", (RewindAction::Restore, false)),
        ("gone.txt", (RewindAction::BringBack, false)),
        ("made/by/agent.txt", (RewindAction::Delete, false)),
        ("was-link", (RewindAction::Restore, false)),
        ("sub/s.txt", (RewindAction::Restore, true)),
        ("made/link-out", (RewindAction::Delete, true)),
    ]
    .into_iter()
    .map(|(p, a)| (p.to_owned(), a))
    .collect();
    assert_eq!(actions(&plan), want);
    assert!(!plan.head_moved);
    let wire = plan.wire();
    assert_eq!((wire.change.len(), wire.more, wire.later, wire.skipped), (6, 0, 2, 0));
    assert_eq!(wire.tree.len(), 40);
    // A preview changes nothing.
    assert_eq!(read(repo, "tracked.txt").as_deref(), Some("agent\n"));
    assert_eq!(user_state(lab, repo), state);

    let left = apply_restore(place, &plan, false).await.unwrap();
    let left: BTreeMap<&str, LeftWhy> = left.iter().map(|l| (l.path.as_str(), l.why)).collect();
    assert_eq!(left, BTreeMap::from([("made/link-out", LeftWhy::Later), ("sub/s.txt", LeftWhy::Later)]));
    assert_eq!(read(repo, "tracked.txt").as_deref(), Some("a\n"));
    assert_eq!(read(repo, "gone.txt").as_deref(), Some("was here\n"));
    assert!(!repo.join("made/by").exists(), "emptied folders go");
    assert!(repo.join("made").is_dir(), "a folder that isn't empty stays");
    assert_eq!(fs::read_link(repo.join("was-link")).unwrap(), Path::new("link-target.txt"));
    assert_eq!(read(repo, "sub/s.txt").as_deref(), Some("the user's own edit\n"));
    assert_eq!(read(repo, "build/out.bin").as_deref(), Some("ignored, never touched\n"));
    assert!(fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo_like());
    assert_eq!(read(&outside, "precious.txt").as_deref(), Some("p\n"));
    assert_eq!(read(repo, "deep/keep/k.txt").as_deref(), Some("k\n"));
    // The user's index, HEAD, branch and stash: untouched. Status shows the restored files.
    let after = user_state(lab, repo);
    assert_eq!((&after.0, &after.1, &after.2, &after.3), (&state.0, &state.1, &state.2, &state.3));
    assert_eq!(listing(&repo.join(".git")), files);

    // Undo: everything back, the `later` files included.
    let undo = plan_restore(place, THREAD, &undo_ref(THREAD).unwrap(), None, &[]).await.unwrap();
    assert!(apply_restore(place, &undo, true).await.unwrap().is_empty());
    assert_eq!(read(repo, "tracked.txt").as_deref(), Some("agent\n"));
    assert!(!repo.join("gone.txt").exists());
    assert_eq!(read(repo, "made/by/agent.txt").as_deref(), Some("new\n"));
    assert_eq!(read(repo, "was-link").as_deref(), Some("now a file\n"));
    assert!(fs::symlink_metadata(repo.join("was-link")).unwrap().is_file());
    assert_eq!(user_state(lab, repo), state);

    // A second rewind with the later ones included, then undo: every byte returns.
    let plan = plan_restore(place, THREAD, &t.pre, Some(&t.post), &[]).await.unwrap();
    assert!(apply_restore(place, &plan, true).await.unwrap().is_empty());
    assert_eq!(read(repo, "sub/s.txt").as_deref(), Some("s\n"));
    assert!(fs::symlink_metadata(repo.join("made/link-out")).is_err());
    assert_eq!(read(&outside, "precious.txt").as_deref(), Some("p\n"));
    let undo = plan_restore(place, THREAD, &undo_ref(THREAD).unwrap(), None, &[]).await.unwrap();
    assert!(apply_restore(place, &undo, true).await.unwrap().is_empty());
    assert_eq!(read(repo, "sub/s.txt").as_deref(), Some("the user's own edit\n"));
    assert_eq!(fs::read_link(repo.join("made/link-out")).unwrap(), outside);
    assert_eq!(user_state(lab, repo), state);
}

trait FifoLike {
    fn is_fifo_like(&self) -> bool;
}

impl FifoLike for fs::FileType {
    fn is_fifo_like(&self) -> bool {
        use std::os::unix::fs::FileTypeExt;
        self.is_fifo()
    }
}

#[tokio::test]
async fn a_sub_folder_rewind_never_touches_the_rest_of_the_repository() {
    let Some(t) = turned(
        Some("sub"),
        |_| {},
        |repo| {
            write(repo, "sub/s.txt", "agent\n");
            write(repo, "tracked.txt", "agent outside the folder\n");
            write(repo, "elsewhere.txt", "made outside the folder\n");
        },
    )
    .await
    else {
        return;
    };
    let plan = plan_restore(&t.place, THREAD, &t.pre, Some(&t.post), &[]).await.unwrap();
    assert_eq!(actions(&plan), BTreeMap::from([("s.txt".to_owned(), (RewindAction::Restore, false))]));
    assert!(apply_restore(&t.place, &plan, true).await.unwrap().is_empty());
    assert_eq!(read(&t.repo, "sub/s.txt").as_deref(), Some("s\n"));
    assert_eq!(read(&t.repo, "tracked.txt").as_deref(), Some("agent outside the folder\n"));
    assert_eq!(read(&t.repo, "elsewhere.txt").as_deref(), Some("made outside the folder\n"));
}

#[tokio::test]
async fn files_left_out_are_in_no_list_and_untouched_while_their_neighbours_go_back() {
    let Some(t) = turned(
        None,
        |repo| sparse(repo, "big.bin", 11 * MIB),
        |repo| {
            sparse(repo, "big.bin", 11 * MIB + 7);
            write(repo, "tracked.txt", "agent\n");
            sparse(repo, "new-big.bin", 12 * MIB);
            write(repo, "named.txt", "the caller says it was left out\n");
        },
    )
    .await
    else {
        return;
    };
    let plan =
        plan_restore(&t.place, THREAD, &t.pre, Some(&t.post), &["named.txt".to_owned()]).await.unwrap();
    assert_eq!(actions(&plan), BTreeMap::from([("tracked.txt".to_owned(), (RewindAction::Restore, false))]));
    assert_eq!(plan.wire().skipped, 3);
    assert!(apply_restore(&t.place, &plan, true).await.unwrap().is_empty());
    assert_eq!(read(&t.repo, "tracked.txt").as_deref(), Some("a\n"));
    assert_eq!(fs::metadata(t.repo.join("big.bin")).unwrap().len(), 11 * MIB + 7);
    assert_eq!(fs::metadata(t.repo.join("new-big.bin")).unwrap().len(), 12 * MIB);
    assert!(t.repo.join("named.txt").exists());
}

#[tokio::test]
async fn filters_round_trip_hooks_dont_run_and_a_moved_branch_is_said() {
    let Some(lab) = Lab::new() else { return };
    let marker = lab.root.join("hook-ran");
    fs::write(
        lab.root.join("gitconfig"),
        format!(
            "[init]\n\tdefaultBranch = main\n[filter \"up\"]\n\tclean = tr a-z A-Z\n\tsmudge = tr A-Z a-z\n[core]\n\thooksPath = {}\n",
            lab.root.join("global-hooks").display()
        ),
    )
    .unwrap();
    plant_hooks(&lab.root.join("global-hooks"), &marker);
    let repo = lab.repo("u");
    write(&repo, ".gitattributes", "*.up filter=up\n");
    write(&repo, "x.up", "hello\n");
    lab.commit(&repo, "filters");
    let place = lab.place(&repo);
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    let (oid, _, _, _) = ready(git::capture(&place, &pre, PRE_BUDGET).await);
    assert_eq!(lab.blob(&place, &lab.tree(&place, &oid)["x.up"]), b"HELLO\n");
    lab.git(&repo, &["checkout", "-q", "-b", "agent"]);
    write(&repo, "x.up", "changed\n");
    ready(git::capture(&place, &post, PRE_BUDGET).await);
    fs::remove_file(&marker).ok();

    let plan = plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap();
    assert!(plan.head_moved);
    assert_eq!(actions(&plan), BTreeMap::from([("x.up".to_owned(), (RewindAction::Restore, false))]));
    assert!(apply_restore(&place, &plan, false).await.unwrap().is_empty());
    assert_eq!(read(&repo, "x.up").as_deref(), Some("hello\n"));
    assert!(!marker.exists(), "a hook ran: {:?}", fs::read_to_string(&marker));
    assert_eq!(lab.git(&repo, &["symbolic-ref", "HEAD"]), "refs/heads/agent");
}

#[tokio::test]
async fn files_changed_since_the_preview_stop_the_apply_before_anything_changes() {
    let Some(t) = turned(
        None,
        |_| {},
        |repo| {
            write(repo, "tracked.txt", "agent\n");
            write(repo, "made.txt", "agent\n");
        },
    )
    .await
    else {
        return;
    };
    let plan = plan_restore(&t.place, THREAD, &t.pre, Some(&t.post), &[]).await.unwrap();
    write(&t.repo, "made.txt", "edited after the preview\n");
    assert!(matches!(apply_restore(&t.place, &plan, true).await, Err(GitError::Changed)));
    assert_eq!(read(&t.repo, "tracked.txt").as_deref(), Some("agent\n"));
    assert_eq!(read(&t.repo, "made.txt").as_deref(), Some("edited after the preview\n"));
    // The undo ref is moved only by an apply that goes ahead.
    let dir = format!("--git-dir={}", t.place.repo().display());
    assert!(
        !t.lab
            .try_git(&t.lab.root, &[&dir, "rev-parse", "-q", "--verify", &undo_ref(THREAD).unwrap()])
            .status
            .success()
    );
}

#[tokio::test]
async fn paths_that_change_type_in_the_last_moment_are_left_and_nothing_is_followed() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let outside = lab.root.join("outside");
    write(&outside, "precious.txt", "p\n");
    let place = lab.place(&repo);
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    ready(git::capture(&place, &pre, PRE_BUDGET).await);
    for name in ["del-dir.txt", "del-fifo.txt", "del-link.txt", "del-ok.txt", "parent/child.txt"] {
        write(&repo, name, "agent\n");
    }
    write(&repo, "tracked.txt", "agent\n");
    write(&repo, "sub/s.txt", "agent\n");
    ready(git::capture(&place, &post, PRE_BUDGET).await);
    let plan = plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap();
    assert_eq!(plan.files.len(), 7);

    // Between the apply's last look at the tree and its checks of each path.
    let mark = lab.root.join("raced");
    let script = format!(
        "case \" $* \" in *\" update-ref refs/g7/\"*\"/undo \"*) if [ ! -e '{mark}' ]; then touch '{mark}'; cd '{repo}' && \
         rm del-dir.txt && mkdir del-dir.txt && echo keep > del-dir.txt/inner && \
         rm del-fifo.txt && mkfifo del-fifo.txt && \
         rm del-link.txt && ln -s '{outside}' del-link.txt && \
         echo sneaky > tracked.txt && \
         rm -r parent && ln -s '{outside}' parent; fi;; esac",
        mark = mark.display(),
        repo = repo.display(),
        outside = outside.display()
    );
    let racy = lab.place_with(shim(&lab, "racy", &script), &repo);
    let left = apply_restore(&racy, &plan, true).await.unwrap();
    let left: BTreeMap<&str, LeftWhy> = left.iter().map(|l| (l.path.as_str(), l.why)).collect();
    assert_eq!(
        left,
        BTreeMap::from([
            ("del-dir.txt", LeftWhy::Folder),
            ("del-fifo.txt", LeftWhy::NotFile),
            ("del-link.txt", LeftWhy::Changed),
            ("parent/child.txt", LeftWhy::NotFile),
            ("tracked.txt", LeftWhy::Changed),
        ])
    );
    assert!(mark.exists());
    assert_eq!(read(&repo, "del-dir.txt/inner").as_deref(), Some("keep\n"));
    assert!(fs::symlink_metadata(repo.join("del-link.txt")).unwrap().is_symlink());
    assert_eq!(read(&repo, "tracked.txt").as_deref(), Some("sneaky\n"));
    assert_eq!(read(&outside, "precious.txt").as_deref(), Some("p\n"));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert!(!repo.join("del-ok.txt").exists());
    assert_eq!(read(&repo, "sub/s.txt").as_deref(), Some("s\n"));
}

#[tokio::test]
async fn a_busy_repository_blocks_the_preview_and_the_apply() {
    let Some(t) = turned(None, |_| {}, |repo| write(repo, "tracked.txt", "agent\n")).await else { return };
    let lock = t.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let started = Instant::now();
    assert_eq!(plan_restore(&t.place, THREAD, &t.pre, None, &[]).await.unwrap_err(), Blocked::Busy);
    assert!(started.elapsed() >= Duration::from_millis(1900));
    assert_eq!(Blocked::Busy.block(), RewindBlock::Busy);

    // A lock that goes while the preview waits.
    let gone = lock.clone();
    let remover = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        fs::remove_file(gone).unwrap();
    });
    let plan = plan_restore(&t.place, THREAD, &t.pre, None, &[]).await.unwrap();
    remover.await.unwrap();

    fs::write(&lock, "").unwrap();
    assert!(matches!(apply_restore(&t.place, &plan, true).await, Err(GitError::Busy)));
    assert_eq!(read(&t.repo, "tracked.txt").as_deref(), Some("agent\n"));
    assert!(lock.exists(), "G7 never removes the user's lock");
    fs::remove_file(&lock).unwrap();

    // A rebase stopped on a conflict.
    let (lab, repo) = (&t.lab, &t.repo);
    lab.git(repo, &["stash", "-q"]);
    lab.git(repo, &["checkout", "-q", "-b", "side"]);
    write(repo, "tracked.txt", "side\n");
    lab.commit(repo, "side");
    lab.git(repo, &["checkout", "-q", "main"]);
    write(repo, "tracked.txt", "main\n");
    lab.commit(repo, "main");
    assert!(!lab.try_git(repo, &["rebase", "side"]).status.success());
    assert_eq!(plan_restore(&t.place, THREAD, &t.pre, None, &[]).await.unwrap_err(), Blocked::Busy);
    assert!(matches!(apply_restore(&t.place, &plan, true).await, Err(GitError::Busy)));
}

#[tokio::test]
async fn objects_the_users_gc_pruned_make_the_restore_point_expired_never_a_partial_restore() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    lab.git(&repo, &["checkout", "-q", "-b", "feature"]);
    write(&repo, "feature.txt", "only on the feature branch\n");
    write(&repo, "tracked.txt", "feature version\n");
    lab.commit(&repo, "feature");
    let place = lab.place(&repo);
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    let (oid, _, _, _) = ready(git::capture(&place, &pre, PRE_BUDGET).await);
    let blob = lab.git(&repo, &["rev-parse", "HEAD:feature.txt"]);
    assert_eq!(lab.tree(&place, &oid)["feature.txt"], blob);
    write(&repo, "feature.txt", "the agent's\n");
    ready(git::capture(&place, &post, PRE_BUDGET).await);
    let plan = plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap();

    // The user drops the branch and prunes.
    fs::remove_file(repo.join("feature.txt")).unwrap();
    lab.git(&repo, &["checkout", "-q", "-f", "main"]);
    lab.git(&repo, &["branch", "-q", "-D", "feature"]);
    lab.git(&repo, &["reflog", "expire", "--expire=now", "--all"]);
    lab.git(&repo, &["gc", "-q", "--prune=now"]);
    assert!(!lab.try_git(&repo, &["cat-file", "-e", &blob]).status.success());
    write(&repo, "feature.txt", "the agent's\n");

    assert!(matches!(apply_restore(&place, &plan, true).await, Err(GitError::Gone)));
    assert_eq!(read(&repo, "feature.txt").as_deref(), Some("the agent's\n"));
    assert_eq!(read(&repo, "tracked.txt").as_deref(), Some("a\n"));
    assert_eq!(plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap_err(), Blocked::Expired);
    assert_eq!(Blocked::Expired.block(), RewindBlock::Expired);
    // Refs deleted by hand: expired too.
    delete_refs(&place, &turn_refs(THREAD, 1).unwrap()).await.unwrap();
    assert_eq!(plan_restore(&place, THREAD, &pre, None, &[]).await.unwrap_err(), Blocked::Expired);
}

#[tokio::test]
async fn names_that_leave_the_folder_in_a_crafted_restore_point_are_never_listed() {
    let Some(t) = turned(None, |_| {}, |repo| write(repo, "tracked.txt", "agent\n")).await else { return };
    let (lab, place) = (&t.lab, &t.place);
    let dir = format!("--git-dir={}", place.repo().display());
    let blob = lab.hash("evil\n");
    let run = |args: &[&str], input: &[u8]| {
        use std::io::Write;
        let mut child = Command::new(&lab.real)
            .args(args)
            .env_clear()
            .envs(lab.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&lab.root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    run(&[&dir, "hash-object", "-w", "--stdin"], b"evil\n");
    let raw = |hex: &str| {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<u8>>()
    };
    let mut tree = Vec::new();
    for name in ["../evil", "/abs"] {
        tree.extend_from_slice(format!("100644 {name}\0").as_bytes());
        tree.extend_from_slice(&raw(&blob));
    }
    let tree = run(&[&dir, "hash-object", "-t", "tree", "-w", "--stdin", "--literally"], &tree);
    let message = format!(
        "G7 Agents restore point\n\ng7-top {}\ng7-prefix \ng7-head x\n",
        t.repo.as_os_str().as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let commit =
        run(&[&dir, "-c", "user.name=x", "-c", "user.email=x@x", "commit-tree", &tree], message.as_bytes());
    let plan = plan_restore(place, THREAD, &commit, None, &[]).await.unwrap();
    assert!(
        plan.files.iter().all(|f| !f.path.contains("evil") && !f.path.contains("abs")),
        "{:?}",
        actions(&plan)
    );
    assert_eq!(plan.hidden, 2);
}

#[tokio::test]
async fn a_file_that_changes_type_while_it_is_hashed_is_left_and_the_rest_still_go_back() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let place = lab.place(&repo);
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    ready(git::capture(&place, &pre, PRE_BUDGET).await);
    for name in ["a.txt", "b.txt", "c.txt"] {
        write(&repo, name, "agent\n");
    }
    write(&repo, "tracked.txt", "agent\n");
    ready(git::capture(&place, &post, PRE_BUDGET).await);
    let plan = plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap();
    assert_eq!(plan.files.len(), 4);
    // `b.txt` becomes a folder after it was looked at, before git hashes it.
    let mark = lab.root.join("raced");
    let script = format!(
        "case \" $* \" in *\" hash-object -- \"*) if [ ! -e '{mark}' ]; then touch '{mark}'; cd '{repo}' && rm b.txt && mkdir b.txt; fi;; esac",
        mark = mark.display(),
        repo = repo.display()
    );
    let racy = lab.place_with(shim(&lab, "racy", &script), &repo);
    let left = apply_restore(&racy, &plan, true).await.unwrap();
    assert_eq!(
        left.iter().map(|l| (l.path.as_str(), l.why)).collect::<Vec<_>>(),
        vec![("b.txt", LeftWhy::Changed)]
    );
    assert!(repo.join("b.txt").is_dir());
    assert!(!repo.join("a.txt").exists() && !repo.join("c.txt").exists());
    assert_eq!(read(&repo, "tracked.txt").as_deref(), Some("a\n"));
}

// ---- A thread in a linked worktree (phase 4 §SC3.8, §SC12.1 row 7) ----

#[tokio::test]
async fn a_restore_point_is_captured_and_restored_inside_a_linked_worktree() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let tree = lab.root.join("wt");
    lab.git(&repo, &["worktree", "add", "-q", "-b", "g7/wt", tree.to_str().unwrap()]);
    assert!(tree.join(".git").is_file(), "a linked worktree's .git is a file");
    write(&tree, "tracked.txt", "before\n");
    let place = lab.place(&tree);
    let (pre, post) = (pre_ref(THREAD, 1).unwrap(), post_ref(THREAD, 1).unwrap());
    ready(git::capture(&place, &pre, PRE_BUDGET).await);
    write(&tree, "tracked.txt", "agent\n");
    write(&tree, "made.txt", "new\n");
    ready(git::capture(&place, &post, PRE_BUDGET).await);

    let main_state = user_state(&lab, &repo);
    let tree_index =
        PathBuf::from(lab.git(&tree, &["rev-parse", "--path-format=absolute", "--git-path", "index"]));
    assert!(tree_index.starts_with(repo.join(".git/worktrees")));
    let tree_index_bytes = fs::read(&tree_index).unwrap();
    let plan = plan_restore(&place, THREAD, &pre, Some(&post), &[]).await.unwrap();
    assert_eq!(
        actions(&plan),
        BTreeMap::from([
            ("made.txt".to_owned(), (RewindAction::Delete, false)),
            ("tracked.txt".to_owned(), (RewindAction::Restore, false)),
        ])
    );
    assert!(apply_restore(&place, &plan, false).await.unwrap().is_empty());
    assert_eq!(read(&tree, "tracked.txt").as_deref(), Some("before\n"));
    assert!(!tree.join("made.txt").exists());
    assert_eq!(fs::read(&tree_index).unwrap(), tree_index_bytes, "the worktree's index is untouched");
    assert_eq!(lab.git(&tree, &["symbolic-ref", "--short", "HEAD"]), "g7/wt");
    assert_eq!(user_state(&lab, &repo), main_state, "the main work tree is untouched");
    assert_eq!(read(&repo, "tracked.txt").as_deref(), Some("a\n"));
}
