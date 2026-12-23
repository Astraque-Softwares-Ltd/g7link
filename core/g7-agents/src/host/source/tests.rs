// SPDX-License-Identifier: MPL-2.0

use super::rounds::unreachable_job;
use super::*;
use crate::host::git;

fn phone() -> Origin {
    Origin::phone("dev1", "Pixel 8 Pro")
}

/// §SC5.1's table, row by row: every kind, a phone `by` and not.
#[test]
fn who_may_ask_is_the_table() {
    use ClientKind::*;
    let pc = Origin::launcher();
    let rows: [(Ask, [bool; 5], bool); 11] = [
        //                       Launcher Link  Bridge Cli    Test   phone via Link
        (Ask::Read, [true, true, false, true, true], true),
        (Ask::Fetch, [true, true, false, false, false], true),
        (Ask::Commit, [true, true, false, false, false], true),
        (Ask::Push, [true, true, false, false, false], true),
        (Ask::Branch, [true, true, false, false, false], true),
        (Ask::Carry, [false, true, false, false, false], false),
        (Ask::NewWorktree, [true, true, false, false, false], false),
        (Ask::ListWorktrees, [true, true, false, false, false], false),
        (Ask::RemoveWorktree, [false, true, false, false, false], false),
        (Ask::Merge, [false, true, false, false, false], false),
        (Ask::FollowRemote, [true, true, false, false, false], false),
    ];
    assert_eq!(rows.len(), Ask::ALL.len());
    for (ask, kinds, phone_ok) in rows {
        for (kind, want) in [Launcher, Link, Bridge, Cli, Test].into_iter().zip(kinds) {
            assert_eq!(may(kind, None, ask), want, "{ask:?} {kind:?}");
            assert_eq!(may(kind, Some(&pc), ask), want, "{ask:?} {kind:?} by this PC");
            let by_phone = may(kind, Some(&phone()), ask);
            assert_eq!(by_phone, phone_ok && kind == Link, "{ask:?} {kind:?} by a phone");
        }
    }
    let refused = check_may(Launcher, None, Ask::Merge).unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), (ErrorCode::Denied, DONE_ON_LINK));
    let long = Origin::phone("d".repeat(MAX_DEVICE_ID + 1), "P");
    assert_eq!(check_may(Link, Some(&long), Ask::Read).unwrap_err().code, ErrorCode::BadRequest);
}

#[test]
fn the_agents_answer_loses_its_fence_and_subject() {
    assert_eq!(wrote_text("Fix the retry\n\nIt waited forever."), "Fix the retry\n\nIt waited forever.");
    assert_eq!(wrote_text("```\nFix the retry\n\nBody line\n```"), "Fix the retry\n\nBody line");
    assert_eq!(wrote_text("Here it is:\n\n```text\nSubject: Fix it\n```\nDone."), "Fix it");
    assert_eq!(wrote_text("SUBJECT:  Add a test\n\nwhy"), "Add a test\n\nwhy");
    assert_eq!(wrote_text("~~~~\nTilde fenced\n~~~~"), "Tilde fenced");
    assert_eq!(wrote_text("```\nno closing fence"), "```\nno closing fence");
    assert_eq!(wrote_text("  \n "), "");
    assert_eq!(wrote_text(&"é".repeat(MAX_WROTE)).len(), MAX_WROTE);
    assert_eq!(wrote_text("a\u{202e}b"), "ab", "cleaned");
}

#[test]
fn a_base_named_without_its_remote_is_the_push_remotes() {
    let remotes = ["origin", "upstream"];
    assert_eq!(base_ref("main", "origin", &remotes), "origin/main", "the launcher's form");
    assert_eq!(base_ref("release/2", "origin", &remotes), "origin/release/2");
    assert_eq!(base_ref("origin/main", "origin", &remotes), "origin/main", "G7 Link's form");
    assert_eq!(base_ref("upstream/main", "origin", &remotes), "upstream/main", "another remote's, named");
    assert_eq!(base_ref("origin/", "origin", &remotes), "origin/origin/");
    assert_eq!(base_ref("main", "", &[]), "main", "no remote: as it came, refused by lookup");
}

#[test]
fn the_ask_is_one_of_three_fixed_texts() {
    assert_eq!(ask_text(Purpose::Commit, "x", None).as_deref(), Some(ASK_COMMIT_TEXT));
    assert_eq!(
        ask_text(Purpose::Pr, "feat/sync", None).as_deref(),
        Some(
            "Write a title and description for a pull request from feat/sync into the default branch. \
             Reply with only that: the title on the first line, a blank line, then the description in \
             Markdown. Don't open the pull request."
        )
    );
    assert!(ask_text(Purpose::Pr, "a", Some("main")).unwrap().contains("from a into main."));
    assert_eq!(ask_text(Purpose::Review, "a", None), None, "a review names its pull request");
    let review = review_text(212, "https://github.com/o/n/pull/212");
    assert!(review.starts_with("Review pull request #212 (https://github.com/o/n/pull/212). Read it with `gh pr view 212` and `gh pr diff 212`"));
    assert!(!review.contains('%'));
}

#[test]
fn a_listed_pull_request_may_be_read_for_ten_minutes_and_256_are_kept() {
    let source = Source::default();
    let t0 = Instant::now();
    source.list([("Fictional/Repo".to_owned(), 212), ("o/n".to_owned(), 1)], t0);
    assert!(source.listed("fictional/repo", 212, t0), "names aren't case-sensitive");
    assert!(source.listed("github.com/fictional/repo", 212, t0));
    assert!(!source.listed("fictional/repo", 213, t0) && !source.listed("fictional/other", 212, t0));
    assert!(source.listed("o/n", 1, t0 + Duration::from_secs(9 * 60)));
    assert!(!source.listed("o/n", 1, t0 + Duration::from_secs(11 * 60)), "listed 11 minutes ago");
    // Listed again: its time starts over.
    source.list([("o/n".to_owned(), 1)], t0 + Duration::from_secs(10 * 60));
    assert!(source.listed("o/n", 1, t0 + Duration::from_secs(11 * 60)));
    source.list((0..MAX_LISTED as u32).map(|n| ("a/b".to_owned(), n + 1000)), t0);
    assert!(!source.listed("fictional/repo", 212, t0), "the oldest went");
    assert!(source.listed("a/b", 1000, t0));
}

#[test]
fn the_review_link_is_built_from_the_repositorys_parts() {
    assert_eq!(pr_link("fictional/repo", 212).as_deref(), Some("https://github.com/fictional/repo/pull/212"));
    assert_eq!(pr_link("GHE.example.test/o/r", 7).as_deref(), Some("https://ghe.example.test/o/r/pull/7"));
    for bad in ["-x/y", "a/b/c/d", "../x", "a", "a/b c", "a/b?x=1", "a/b#c"] {
        assert_eq!(pr_link(bad, 1), None, "{bad}");
    }
    assert_eq!(pr_link("o/r", 0), None);
    assert_eq!(repo_key("github.com/O/R"), "o/r");
    assert_eq!(repo_key("Ghe.Example.test/O/R"), "ghe.example.test/o/r");
    let gh = GitHub { repo: "o/r".into(), host: "github.com".into() };
    assert_eq!(repo_of(&gh), "o/r");
    let ghe = GitHub { repo: "o/r".into(), host: "GHE.example.test".into() };
    assert_eq!(repo_of(&ghe), "ghe.example.test/o/r");
}

fn done(kind: JobKind, by: Origin, result: JobResult) -> Job {
    Job { phase: JobPhase::Done, result: Some(result), by, kind, ..unreachable_job("0123456789abcdef") }
}

#[test]
fn a_job_that_went_through_leaves_its_notice() {
    let commit =
        JobResult { files: Some(4), subject: Some("Fix the reconnect retry".into()), ..Default::default() };
    assert_eq!(
        notice_text(&done(JobKind::Commit, Origin::launcher(), commit.clone())),
        Some(("Committed 4 files: Fix the reconnect retry".into(), NoticeKind::Committed))
    );
    assert_eq!(
        notice_text(&done(JobKind::Commit, phone(), commit)).unwrap().0,
        "Committed 4 files: Fix the reconnect retry · from Pixel 8 Pro"
    );
    let one = JobResult { files: Some(1), subject: Some("x".into()), ..Default::default() };
    assert_eq!(
        notice_text(&done(JobKind::Commit, Origin::launcher(), one)).unwrap().0,
        "Committed 1 file: x"
    );
    let pushed = JobResult {
        branch: Some("feat/sync-retry".into()),
        remote: Some("origin".into()),
        ..Default::default()
    };
    assert_eq!(
        notice_text(&done(JobKind::Push, Origin::launcher(), pushed.clone())),
        Some(("Pushed feat/sync-retry to origin".into(), NoticeKind::Pushed))
    );
    let same = JobResult { up_to_date: true, ..pushed };
    assert_eq!(notice_text(&done(JobKind::Push, Origin::launcher(), same)), None, "nothing was pushed");
    let made = JobResult { branch: Some("feat/x".into()), created: true, ..Default::default() };
    assert_eq!(notice_text(&done(JobKind::Switch, Origin::launcher(), made)).unwrap().0, "Created feat/x");
    let to = JobResult { branch: Some("main".into()), ..Default::default() };
    assert_eq!(notice_text(&done(JobKind::Switch, Origin::launcher(), to)).unwrap().0, "Switched to main");
    let merged = JobResult { number: Some(212), ..Default::default() };
    assert_eq!(
        notice_text(&done(JobKind::PrMerge, Origin::launcher(), merged.clone())),
        Some(("Merged pull request #212".into(), NoticeKind::PrMerged))
    );
    assert_eq!(
        notice_text(&done(JobKind::PrCreate, Origin::launcher(), merged)).unwrap().0,
        "Opened pull request #212"
    );
    assert_eq!(notice_text(&done(JobKind::Fetch, Origin::launcher(), JobResult::default())), None);
    let failed =
        Job { phase: JobPhase::Failed, ..done(JobKind::Commit, Origin::launcher(), JobResult::default()) };
    assert_eq!(notice_text(&failed), None, "a failed job leaves no notice");
}

#[test]
fn refusals_carry_their_word() {
    let busy = refusal(ErrorCode::Busy, THREAD_BUSY);
    assert_eq!(reason_of(&busy), Some(THREAD_BUSY));
    assert_eq!(busy.message, words(THREAD_BUSY));
    let pick = scm_refusal(ScmError::with_lines(Reason::PickRemote, vec!["a".into(), "b".into()]));
    assert_eq!(pick.data, Some(json!({"reason": "pick_remote", "names": ["a", "b"]})));
    assert_eq!(repo_refusal(NoRepo::NoGit).code, ErrorCode::Unavailable);
    assert_eq!(reason_of(&repo_refusal(NoRepo::None)), Some("not_repo"));
}

fn record(id: &str, root: &Path) -> Record {
    let path = root.join("worktrees/f0123456789ab/g7-x-abcdef");
    Record {
        id: id.into(),
        folder_id: "f0123456789ab".into(),
        path: path.to_string_lossy().into_owned(),
        dir: path.join("sub").to_string_lossy().into_owned(),
        branch: "g7/x".into(),
        created_ms: 1,
        thread_id: Some("a".repeat(32)),
    }
}

#[test]
fn worktree_records_keep_and_load_only_what_makes_sense() {
    let dir = tempfile::tempdir().unwrap();
    let good = record("0123456789ab", dir.path());
    let outside = Record {
        path: "/elsewhere/x".into(),
        dir: "/elsewhere/x".into(),
        ..record("0123456789ac", dir.path())
    };
    let bad_id = record("../x", dir.path());
    save_records(dir.path(), &[good.clone(), outside, bad_id, good.clone()]).unwrap();
    assert_eq!(load_records(dir.path()), vec![good.clone()]);
    let tag = good.tag();
    assert_eq!((tag.label.as_str(), tag.missing), ("g7-x-abcdef", true));
    std::fs::write(dir.path().join(RECORDS_FILE), b"{not json").unwrap();
    assert!(load_records(dir.path()).is_empty());
    assert!(dir.path().join("worktrees.json.unreadable").exists(), "an unreadable list is kept aside");
}

fn by_link() -> Origin {
    Origin::launcher()
}

#[tokio::test]
async fn jobs_are_one_per_work_tree_four_in_the_host_and_kept_ten_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let thread = "a".repeat(32);
    let (first, ..) = host.open_job(&thread, JobKind::Commit, by_link(), Path::new("/r/one")).unwrap();
    let same = host.open_job(&thread, JobKind::Push, by_link(), Path::new("/r/one")).unwrap_err();
    assert_eq!((same.code, reason_of(&same)), (ErrorCode::Busy, Some("git_busy")));
    assert_eq!(same.message, "A commit is running in this folder.");
    for tree in ["/r/two", "/r/three", "/r/four"] {
        host.open_job(&thread, JobKind::Fetch, by_link(), Path::new(tree)).unwrap();
    }
    let fifth = host.open_job(&thread, JobKind::Fetch, by_link(), Path::new("/r/five")).unwrap_err();
    assert_eq!(reason_of(&fifth), Some(JOBS));

    // It ends; it is read for ten minutes, then forgotten.
    host.end_job(&first, Ok(JobResult::default()), 0);
    assert_eq!(host.job_of(&first).unwrap().phase, JobPhase::Done);
    host.open_job(&thread, JobKind::Commit, by_link(), Path::new("/r/one")).unwrap();
    if let Some(slot) = host.source.lock_jobs().get_mut(&first) {
        slot.ended = Instant::now().checked_sub(JOB_KEPT);
    }
    assert_eq!(host.job_of(&first).unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(host.job_of("not-an-id").unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_jobs_lines_are_capped_and_new_ones_numbered() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let (id, lines, _) = host.open_job(&"b".repeat(32), JobKind::Commit, by_link(), Path::new("/r")).unwrap();
    for n in 0..(MAX_JOB_LINES + 50) {
        lines.push(&format!("line {n} {}", "x".repeat(600)));
    }
    let job = host.job_of(&id).unwrap();
    assert_eq!(job.lines.len(), MAX_JOB_BYTES / MAX_JOB_LINE, "the bytes bound: lines of 512");
    assert!(job.lines.iter().all(|l| l.chars().count() <= MAX_JOB_LINE));
    assert_eq!(u64::from(job.dropped) + job.lines.len() as u64, (MAX_JOB_LINES + 50) as u64);
    assert_eq!(job.from, u64::from(job.dropped), "the first kept line's number");
    let next = host.job_progress(&id, job.from + job.lines.len() as u64 - 2);
    assert_eq!(next, (MAX_JOB_LINES + 50) as u64);
}

#[tokio::test]
async fn the_sweep_removes_only_orphaned_restore_point_repositories() {
    let dir = tempfile::tempdir().unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let host = crate::host::test_host_env(dir.path(), vec![("PATH".into(), path)]);
    if host.git.is_none() {
        assert!(std::env::var_os("CI").is_none(), "CI has git");
        eprintln!("skipped: no git on PATH");
        return;
    }
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    host.test_folder(&work);
    let checkpoints = git::checkpoints_dir(&host.config.data_dir);
    for name in ["f000000000001.git", "f00000000000f.git"] {
        std::fs::create_dir_all(checkpoints.join(name)).unwrap();
        std::fs::write(checkpoints.join(name).join("x"), b"x").unwrap();
    }
    std::fs::write(checkpoints.join("notes"), b"not a repository").unwrap();
    host.sweep_checkpoints().await;
    assert!(checkpoints.join("f000000000001.git/x").exists(), "a listed folder's stays");
    assert!(!checkpoints.join("f00000000000f.git").exists(), "an orphan goes");
    assert!(checkpoints.join("notes").exists(), "nothing else is touched");
}

#[tokio::test]
async fn only_the_jobs_device_or_g7_link_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let thread = "c".repeat(32);
    let (id, _, stop) = host.open_job(&thread, JobKind::Push, phone(), Path::new("/r")).unwrap();
    let ask = |by: Option<Origin>| GitJobParams { job: id.clone(), by };
    let other = Origin::phone("dev2", "Other phone");
    assert_eq!(host.job_stop(ClientKind::Link, ask(Some(other))).unwrap_err().code, ErrorCode::Denied);
    assert_eq!(host.job_stop(ClientKind::Launcher, ask(None)).unwrap_err().code, ErrorCode::Denied);
    assert_eq!(host.job_stop(ClientKind::Test, ask(None)).unwrap_err().code, ErrorCode::Denied);
    assert!(!stop.is_stopped());
    host.job_stop(ClientKind::Link, ask(Some(phone()))).unwrap();
    assert!(stop.is_stopped(), "the phone that started it");
    let (pc_job, _, pc_stop) = host.open_job(&thread, JobKind::Commit, by_link(), Path::new("/s")).unwrap();
    let by_launcher = GitJobParams { job: pc_job.clone(), by: Some(Origin::launcher()) };
    host.job_stop(ClientKind::Launcher, by_launcher).unwrap();
    assert!(pc_stop.is_stopped(), "this PC's own job, from the launcher");
    let (link_job, _, link_stop) = host.open_job(&thread, JobKind::Commit, phone(), Path::new("/t")).unwrap();
    host.job_stop(ClientKind::Link, GitJobParams { job: link_job, by: None }).unwrap();
    assert!(link_stop.is_stopped(), "G7 Link on this PC stops any");
}
