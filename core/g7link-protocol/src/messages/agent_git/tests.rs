// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::{
    Envelope,
    lanes::{Lane, Paged, RPC_PART_TARGET, lane_of, rpc_of, svc},
    messages::{AgentCatalog, AgentCatalogFolder, AgentThread, types},
};

fn status() -> AgentGit {
    AgentGit {
        repo: git::repo::OK.into(),
        branch: Some("feat/sync-retry".into()),
        upstream: Some("origin/feat/sync-retry".into()),
        ahead: Some(2),
        behind: Some(0),
        remote: Some("origin".into()),
        remotes: vec![
            AgentGitRemote { name: "origin".into(), label: Some("github.com/acme/app".into()), local: false },
            AgentGitRemote {
                name: "mirror".into(),
                label: Some("https://me:secret@example.com/app.git".into()),
                local: false,
            },
            AgentGitRemote { name: "backup".into(), label: Some("/srv/git/app.git".into()), local: true },
            AgentGitRemote { name: "-x".into(), label: None, local: false },
        ],
        files: vec![
            AgentGitFile {
                path: "src/sync.rs".into(),
                status: Some("modified".into()),
                ..Default::default()
            },
            AgentGitFile {
                path: "docs/".into(),
                status: Some("untracked".into()),
                folder: true,
                ..Default::default()
            },
            AgentGitFile { path: "/home/me/.ssh/id_ed25519".into(), ..Default::default() },
            AgentGitFile { path: "../outside".into(), ..Default::default() },
            AgentGitFile { path: "new.rs".into(), status: Some("someday".into()), ..Default::default() },
        ],
        total: 5,
        worktree: Some(AgentGitWorktree {
            label: "/home/me/.local/share/g7-agents/worktrees/f1/x".into(),
            branch: "g7/x".into(),
        }),
        last: Some(AgentGitLast { oid7: "db48c89".into(), subject: "Fix\nthe retry".into(), ms: 1 }),
        github: Some(AgentGitHub { repo: "acme/app".into(), host: "github.com".into() }),
        fingerprint: "0123456789abcdef".into(),
        ..Default::default()
    }
}

#[test]
fn a_status_never_carries_a_url_an_absolute_path_or_a_worktree_path() {
    let clean = status().sanitized().unwrap();
    assert!(clean.is_valid(), "{clean:?}");
    let encoded = Envelope::new(types::OK, &clean).unwrap().to_cbor();
    for secret in ["://", "secret", "/home/me", "/srv/git", "worktrees", ".ssh", "../"] {
        assert!(!encoded.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret} was sent");
    }
    assert_eq!(
        clean.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["src/sync.rs", "docs/", "new.rs"]
    );
    assert_eq!(clean.files[2].status, None, "a word not known here reads as absent");
    assert_eq!(clean.remotes.len(), 3);
    assert_eq!(clean.remotes[0].label.as_deref(), Some("github.com/acme/app"));
    assert_eq!(clean.remotes[1].label, None, "a URL is never a label");
    assert_eq!((clean.remotes[2].label.as_deref(), clean.remotes[2].local), (None, true));
    assert_eq!(clean.worktree, None, "a worktree labelled with its path is left out");
    assert_eq!(clean.last.as_ref().map(|l| l.subject.as_str()), Some("Fixthe retry"));
    assert_eq!(clean.total, 5);
    assert!(AgentGit { repo: "maybe".into(), ..Default::default() }.sanitized().is_none());
}

#[test]
fn a_status_keeps_500_files_and_says_there_are_more() {
    let files = (0..700).map(|i| AgentGitFile { path: format!("f{i}.rs"), ..Default::default() }).collect();
    let big =
        AgentGit { repo: git::repo::OK.into(), files, total: 700, ..Default::default() }.sanitized().unwrap();
    assert_eq!(big.files.len(), git::MAX_FILES);
    assert!(big.more);
    assert_eq!(big.changed(), 700);
    let parts = big.clone().split(RPC_PART_TARGET);
    let mut joined = parts[0].clone();
    for part in parts.into_iter().skip(1) {
        assert_eq!(part.fingerprint, joined.fingerprint);
        joined.append(part);
    }
    assert_eq!(joined, big);
}

#[test]
fn a_patch_goes_in_pieces_and_a_folder_lists_its_names_once() {
    let patch = format!("@@ -1 +1 @@\n{}", "+line\n".repeat(60_000));
    let names: Vec<String> = (0..60).map(|i| format!("docs/{i}.md")).collect();
    let body = AgentGitPatch { patch: patch.clone(), names, ..Default::default() }.sanitized();
    assert_eq!(body.names.len(), git::MAX_FOLDER_NAMES);
    assert_eq!(body.more_names, 10);
    let parts = body.split(RPC_PART_TARGET);
    assert!(parts.len() > 1);
    assert!(parts.iter().skip(1).all(|p| p.names.is_empty()));
    let mut joined = parts[0].clone();
    for part in parts.into_iter().skip(1) {
        joined.append(part);
    }
    assert_eq!(joined.patch, patch);
    assert_eq!(joined.names.len(), git::MAX_FOLDER_NAMES);
    let cut = AgentGitPatch { patch: "x".repeat(git::MAX_PATCH_BYTES + 1), ..Default::default() }.sanitized();
    assert!(cut.truncated && cut.patch.len() == git::MAX_PATCH_BYTES);
}

#[test]
fn requests_hold_their_limits() {
    let thread = "abc".to_owned();
    let review = |paths: Vec<String>| AgentGitReviewRequest { thread: thread.clone(), paths };
    assert!(review(vec!["a.rs".into(), "docs/".into()]).is_valid());
    assert!(!review(vec![]).is_valid());
    assert!(!review((0..201).map(|i| format!("f{i}")).collect()).is_valid());
    assert!(!review(vec!["a.rs".into(), "a.rs".into()]).is_valid(), "none twice");
    assert!(!review(vec!["/etc/passwd".into()]).is_valid());
    assert!(!review(vec!["d/".repeat(257)]).is_valid(), "a path over 512 bytes");
    let commit = |message: &str| AgentGitCommitRequest {
        thread: thread.clone(),
        review: "0123456789abcdef".into(),
        message: message.into(),
    };
    assert!(commit("Fix the retry\n\nIt waited forever.").is_valid());
    assert!(!commit("").is_valid() && !commit(" \n ").is_valid());
    assert!(!commit(&"x".repeat(8193)).is_valid());
    assert!(commit(&"x".repeat(8192)).is_valid());
    assert!(!commit("a\0b").is_valid());
    assert!(!AgentGitCommitRequest { review: "nope".into(), ..commit("x") }.is_valid());
    let switch = |branch: &str| AgentGitSwitchRequest {
        thread: thread.clone(),
        branch: branch.into(),
        ..Default::default()
    };
    assert!(switch("feat/x").is_valid() && switch(&"b".repeat(255)).is_valid());
    for bad in ["", "-f", "--discard-changes", "a b", "/abs", "a:b", &"b".repeat(256)] {
        assert!(!switch(bad).is_valid(), "{bad:?}");
    }
    assert!(!AgentGitSwitchRequest { create: true, track: true, ..switch("x") }.is_valid());
    let create = |title: &str, body: usize| AgentPrCreateRequest {
        thread: thread.clone(),
        title: title.into(),
        body: "b".repeat(body),
        ..Default::default()
    };
    assert!(create("Fix it", pr::MAX_BODY_BYTES).is_valid());
    assert!(!create(&"t".repeat(257), 0).is_valid());
    assert!(!create("", 0).is_valid() && !create("two\nlines", 0).is_valid());
    assert!(!create("Fix it", pr::MAX_BODY_BYTES + 1).is_valid());
    assert!(!AgentGitPushRequest { thread: thread.clone(), remote: Some("-o".into()) }.is_valid());
    assert!(!AgentGitPushRequest { thread: thread.clone(), remote: Some("https://x".into()) }.is_valid());
    assert!(
        AgentPrListRequest { show: "folder".into(), folder: Some("f1".into()), refresh: false }.is_valid()
    );
    assert!(!AgentPrListRequest { show: "folder".into(), folder: None, refresh: false }.is_valid());
    assert!(!AgentPrListRequest { show: "all".into(), folder: None, refresh: false }.is_valid());
    let write = |purpose: &str, pr: Option<u32>| AgentWriteRequest {
        thread: thread.clone(),
        purpose: purpose.into(),
        pr,
    };
    assert!(write("pr", None).is_valid() && write("commit", None).is_valid());
    assert!(!write("merge", None).is_valid());
    assert!(write("review", Some(212)).is_valid());
    assert!(!write("review", None).is_valid(), "a review names its pull request");
    assert!(!write("review", Some(0)).is_valid());
    assert!(!write("commit", Some(212)).is_valid(), "a number only with a review");
}

#[test]
fn a_job_keeps_its_newest_lines_for_a_phone() {
    let lines: Vec<String> = (0..100).map(|i| format!("line {i}\u{1b}[31m red\u{202E}")).collect();
    let job = AgentJob {
        id: "0123456789abcdef".into(),
        thread: "abc".into(),
        kind: git::kind::COMMIT.into(),
        phase: git::phase::FAILED.into(),
        lines,
        from: 10,
        dropped: 10,
        error: Some(AgentJobError { reason: "Not A Word".into(), message: "x\ny".into(), names: vec![] }),
        ..Default::default()
    }
    .sanitized()
    .unwrap();
    assert!(job.is_valid(), "{job:?}");
    assert_eq!(job.lines.len(), git::MAX_JOB_LINES);
    assert_eq!(job.lines[0], "line 60[31m red");
    assert_eq!((job.from, job.dropped), (70, 70));
    assert_eq!(job.error.as_ref().map(|e| e.reason.as_str()), Some("failed"));
    let long = AgentJob { lines: vec!["é".repeat(600); 30], ..job.clone() }.sanitized().unwrap();
    assert!(long.lines.iter().all(|l| l.chars().count() == git::MAX_LINE_CHARS));
    assert!(long.lines.iter().map(String::len).sum::<usize>() <= git::MAX_JOB_TEXT_BYTES);
    assert!(AgentJob { kind: "merge_local".into(), ..job.clone() }.sanitized().is_none());
    assert!(AgentJob { id: "XYZ".into(), ..job }.sanitized().is_none());
}

#[test]
fn a_pull_request_opens_only_on_https_and_an_unknown_check_is_pending() {
    let info = AgentPrInfo {
        number: 212,
        title: "Fix\tthe retry".into(),
        state: "open".into(),
        url: "http://github.com/acme/app/pull/212".into(),
        review: Some("".into()),
        checks: vec![
            AgentCheck {
                name: "ci / build".into(),
                state: "pass".into(),
                url: Some("https://github.com/x".into()),
            },
            AgentCheck {
                name: "lint".into(),
                state: "neutralish".into(),
                url: Some("javascript:alert(1)".into()),
            },
        ],
        ..Default::default()
    }
    .sanitized()
    .unwrap();
    assert_eq!(info.url, "", "only https opens");
    assert_eq!(info.review, None, "no review reads as absent");
    assert_eq!(info.checks[1].state, "pending", "never pass");
    assert_eq!(info.checks[1].url, None);
    assert!(is_https_url("https://github.com/acme/app/pull/212"));
    assert!(!is_https_url("https://me@github.com/x") && !is_https_url("https:///x"));
    assert!(AgentPrInfo { state: "draft".into(), ..info }.sanitized().is_none());
}

#[test]
fn a_thread_and_the_catalog_carry_what_source_control_adds() {
    let mut thread = AgentThread {
        id: "abc".into(),
        agent: "claude".into(),
        state: "done".into(),
        mode: "supervised".into(),
        branch: Some("g7/fix".into()),
        worktree: Some(AgentGitWorktree { label: "fix-1a2b3c".into(), branch: "g7/fix".into() }),
        changed: Some(4),
        wrote: Some(AgentWrote { purpose: "commit".into(), turn: 3, text: "Fix it".into(), at_ms: 1 }),
        ..Default::default()
    };
    assert!(thread.is_valid());
    let env = Envelope::new(types::AGENT_THREAD, &thread).unwrap();
    assert_eq!(env.body::<AgentThread>().unwrap(), thread);
    thread.branch = Some("bad branch".into());
    thread.worktree = Some(AgentGitWorktree { label: "~/x".into(), branch: "g7/fix".into() });
    thread.wrote = Some(AgentWrote { purpose: "poem".into(), ..Default::default() });
    assert!(!thread.is_valid());
    let clean = thread.sanitized().unwrap();
    assert_eq!((clean.branch, clean.worktree, clean.wrote), (None, None, None));
    assert_eq!(clean.changed, Some(4));

    let catalog = AgentCatalog {
        folders: vec![AgentCatalogFolder {
            id: "f1".into(),
            label: "app".into(),
            checkpoints: true,
            follow_remote: true,
            ..Default::default()
        }],
        push: true,
        add_folders: false,
        ..Default::default()
    };
    let env = Envelope::new(types::AGENT_CATALOG, &catalog).unwrap();
    assert_eq!(env.body::<AgentCatalog>().unwrap(), catalog);
    let old: AgentCatalog =
        Envelope::new(types::AGENT_CATALOG, &AgentCatalog::default()).unwrap().body().unwrap();
    assert!(!old.push, "off unless the PC says so");
}

#[test]
fn every_message_has_its_lane_and_none_travels_on_bluetooth() {
    let rpcs = [
        (types::AGENT_GIT_STATUS, "git.status", true),
        (types::AGENT_GIT_PATCH, "git.patch", true),
        (types::AGENT_GIT_REVIEW, "git.review", true),
        (types::AGENT_GIT_COMMIT, "git.commit", false),
        (types::AGENT_GIT_PUSH, "git.push", false),
        (types::AGENT_GIT_FETCH, "git.fetch", false),
        (types::AGENT_GIT_BRANCHES, "git.branches", true),
        (types::AGENT_GIT_SWITCH, "git.switch", false),
        (types::AGENT_GIT_JOB, "git.job", false),
        (types::AGENT_PR_VIEW, "pr.view", false),
        (types::AGENT_PR_CREATE, "pr.create", false),
        (types::AGENT_PR_LIST, "pr.list", true),
        (types::AGENT_WRITE, "write", false),
        (types::AGENT_PR_DETAIL, "pr.detail", true),
        (types::AGENT_PR_DIFF, "pr.diff", true),
    ];
    for (t, op, paged) in rpcs {
        let rpc = rpc_of(t).unwrap_or_else(|| panic!("{t} is an RPC"));
        assert_eq!((rpc.svc, rpc.op, rpc.paged), (svc::AGENT, op, paged), "{t}");
        assert!(!crate::ble::carries(t), "{t}");
    }
    for t in [types::AGENT_GIT, types::AGENT_GIT_PROGRESS] {
        assert_eq!(lane_of(t), Some(Lane::Service(svc::AGENT)), "{t}");
        assert!(!crate::ble::carries(t), "{t}");
    }
    for never in [
        "agent.git.merge",
        "agent.pr.merge",
        "agent.pr.ready",
        "agent.worktree.remove",
        "agent.folders.set",
        "agent.pr.review",
        "agent.pr.comment",
        "agent.pr.start",
    ] {
        assert_eq!(lane_of(never), None, "{never} has no message");
    }
}

fn detail() -> AgentPrDetail {
    AgentPrDetail {
        pr: Some(AgentPrInfo { number: 212, state: "open".into(), ..Default::default() }),
        gh: AgentGhState { gh: pr::gh::OK.into(), hosts: vec!["github.com".into()], ..Default::default() },
        repo: "acme/app".into(),
        author: "octo\u{202E}cat\n".into(),
        body: "Fixes the retry.\r\n\u{1b}[31mred\n".into(),
        adds: 12,
        dels: 3,
        changed: 2,
        files: vec![
            AgentPrFile { path: "src/sync.rs".into(), change: "modified".into(), adds: 10, dels: 3 },
            AgentPrFile { path: "docs/new.md".into(), change: "added".into(), adds: 2, dels: 0 },
            AgentPrFile { path: "../../etc/passwd".into(), change: "modified".into(), ..Default::default() },
            AgentPrFile { path: "/abs".into(), change: "deleted".into(), ..Default::default() },
            AgentPrFile { path: "x.rs".into(), change: "type_changed".into(), ..Default::default() },
        ],
        comments: vec![
            AgentPrComment {
                author: "rev".into(),
                at_ms: 1,
                body: "Looks fine".into(),
                review: Some("approved".into()),
                url: Some("https://github.com/acme/app/pull/212#r1".into()),
                ..Default::default()
            },
            AgentPrComment {
                author: "bot".into(),
                at_ms: 2,
                body: "x".repeat(5000),
                review: Some("pending".into()),
                url: Some("http://example.com".into()),
                ..Default::default()
            },
        ],
        thread: Some("abc".into()),
        read_ms: 9,
        ..Default::default()
    }
}

#[test]
fn a_pull_requests_detail_fits_a_phone() {
    let clean = detail().sanitized().unwrap();
    assert!(clean.is_valid(), "{clean:?}");
    assert_eq!(clean.author, "octocat");
    assert_eq!(clean.body, "Fixes the retry.\n[31mred\n");
    let paths: Vec<&str> = clean.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/sync.rs", "docs/new.md", "x.rs"], "no path out of the repository");
    assert_eq!(clean.files[2].change, "changed", "a word not known here reads as changed");
    assert_eq!(clean.comments[0].review.as_deref(), Some("approved"));
    assert_eq!(clean.comments[1].review, None);
    assert_eq!(clean.comments[1].url, None, "only https opens");
    assert!(clean.comments[1].cut && clean.comments[1].body.len() == pr::MAX_COMMENT_BYTES);

    let many = AgentPrDetail {
        body: "b".repeat(pr::MAX_BODY_BYTES + 1),
        files: (0..400)
            .map(|i| AgentPrFile { path: format!("f{i}.rs"), change: "added".into(), ..Default::default() })
            .collect(),
        comments: (0..100)
            .map(|i| AgentPrComment { author: format!("a{i}"), at_ms: i, ..Default::default() })
            .collect(),
        comments_older: 7,
        ..detail()
    }
    .sanitized()
    .unwrap();
    assert!(many.body_cut && many.body.len() == pr::MAX_BODY_BYTES);
    assert_eq!((many.files.len(), many.files_more), (pr::MAX_FILES, true));
    assert_eq!(many.comments.len(), pr::MAX_COMMENTS);
    assert_eq!(many.comments[0].author, "a50", "the newest, oldest first");
    assert_eq!(many.comments_older, 57);
    assert!(
        AgentPrDetail { gh: AgentGhState { gh: "maybe".into(), ..Default::default() }, ..detail() }
            .sanitized()
            .is_none()
    );
    let why = AgentPrDetail { why: Some("too_large".into()), ..detail() }.sanitized().unwrap();
    assert_eq!(why.why.as_deref(), Some(pr::why::TOO_LARGE));
    let later = AgentPrDetail { why: Some("archived".into()), ..detail() }.sanitized().unwrap();
    assert_eq!(later.why, None);
}

#[test]
fn a_detail_goes_in_parts_and_joins() {
    let big = AgentPrDetail {
        body: "d".repeat(30_000),
        files: (0..300)
            .map(|i| AgentPrFile {
                path: format!("{}/f{i}.rs", "dir".repeat(100)),
                change: "modified".into(),
                adds: i,
                dels: 1,
            })
            .collect(),
        comments: (0..50u32)
            .map(|i| AgentPrComment {
                author: format!("a{i}"),
                at_ms: u64::from(i),
                body: "c".repeat(4096),
                ..Default::default()
            })
            .collect(),
        ..detail()
    }
    .sanitized()
    .unwrap();
    let parts = big.clone().split(RPC_PART_TARGET);
    assert!(parts.len() > 1, "{} parts", parts.len());
    for part in &parts {
        assert!(Envelope::new(types::PART, part).unwrap().to_cbor().len() <= RPC_PART_TARGET + 8 * 1024);
    }
    assert!(parts.iter().skip(1).all(|p| p.body.is_empty() && p.repo == big.repo));
    let mut joined = parts[0].clone();
    for part in parts.into_iter().skip(1) {
        joined.append(part);
    }
    assert_eq!(joined, big);
}

#[test]
fn pull_request_requests_hold_their_limits() {
    for ok in ["acme/app", "github.example.com/acme/app", "a-b/c.d_e", &format!("{}/x", "o".repeat(100))] {
        assert!(is_pr_repo(ok), "{ok}");
    }
    for bad in [
        "",
        "acme",
        "a/b/c/d",
        "-x/y",
        "x/.y",
        "../x",
        "acme/app/",
        "acme//app",
        "https://github.com/acme/app",
        "acme/app name",
        "me@host/acme/app",
        &format!("{}/x", "o".repeat(101)),
        &format!("{}/{}", "o".repeat(70), "n".repeat(70)),
    ] {
        assert!(!is_pr_repo(bad), "{bad:?}");
    }
    let req = |thread: Option<&str>, repo: Option<&str>, number: Option<u32>| AgentPrDetailRequest {
        thread: thread.map(Into::into),
        repo: repo.map(Into::into),
        number,
        refresh: false,
    };
    assert!(req(Some("abc"), None, None).is_valid());
    assert!(req(None, Some("acme/app"), Some(212)).is_valid());
    assert!(req(Some("abc"), Some("acme/app"), Some(212)).is_valid());
    assert!(!req(None, None, None).is_valid());
    assert!(!req(None, Some("acme/app"), None).is_valid());
    assert!(!req(None, None, Some(212)).is_valid());
    assert!(!req(None, Some("acme/app"), Some(0)).is_valid(), "number 0");
    assert!(!req(None, Some("-x/y"), Some(1)).is_valid());
    assert!(!req(Some("/home"), None, None).is_valid());
    let diff = |repo: &str, number: u32, path: &str| AgentPrDiffRequest {
        repo: repo.into(),
        number,
        path: path.into(),
    };
    assert!(diff("acme/app", 212, "src/sync.rs").is_valid());
    assert!(!diff("acme/app", 0, "src/sync.rs").is_valid());
    assert!(!diff("a/b/c/d", 1, "src/sync.rs").is_valid());
    assert!(!diff("acme/app", 1, "../x").is_valid());
    assert!(!diff("acme/app", 1, "/etc/passwd").is_valid());
    assert!(!diff("acme/app", 1, &"d/".repeat(257)).is_valid(), "a path over 512 bytes");
}

#[test]
fn nothing_prints_a_path_a_message_or_a_line() {
    let file = AgentGitFile { path: "secret/plan.md".into(), ..Default::default() };
    let commit = AgentGitCommitRequest { message: "secret plan".into(), ..Default::default() };
    let job = AgentJob { lines: vec!["secret line".into()], ..Default::default() };
    let wrote = AgentWrote { text: "secret text".into(), ..Default::default() };
    let row = AgentPrRow { title: "secret title".into(), ..Default::default() };
    let detail = AgentPrDetail {
        body: "secret body".into(),
        author: "secret".into(),
        files: vec![AgentPrFile { path: "secret.rs".into(), ..Default::default() }],
        comments: vec![AgentPrComment { body: "secret".into(), ..Default::default() }],
        ..Default::default()
    };
    let diff = AgentPrDiffRequest { path: "secret.rs".into(), ..Default::default() };
    for printed in [
        format!("{file:?}"),
        format!("{commit:?}"),
        format!("{job:?}"),
        format!("{wrote:?}"),
        format!("{row:?}"),
        format!("{detail:?}"),
        format!("{diff:?}"),
    ] {
        assert!(!printed.contains("secret"), "{printed}");
    }
}
