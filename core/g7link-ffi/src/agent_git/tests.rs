// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn a_job_and_a_status_cross_with_their_words() {
    let job = core::AgentJob {
        id: "0123456789abcdef".into(),
        thread: "t1".into(),
        kind: "pr_create".into(),
        phase: "failed".into(),
        mine: true,
        error: Some(core::AgentJobError { reason: "not_pushed".into(), ..Default::default() }),
        ..Default::default()
    };
    let job = AgentJob::from_core(job).unwrap();
    assert_eq!((job.kind, job.phase, job.mine), (AgentJobKind::PrCreate, AgentJobPhase::Failed, true));
    assert_eq!(job.error.map(|e| e.reason), Some("not_pushed".into()));
    let status = core::AgentGit {
        repo: "none".into(),
        files: vec![core::AgentGitFile {
            path: "a.rs".into(),
            status: Some("type".into()),
            staged: Some("part".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let status = AgentGit::from_core(status).unwrap();
    assert_eq!(status.repo, AgentRepo::None);
    assert_eq!(status.files[0].status, Some(AgentGitFileStatus::Type));
    assert_eq!(status.files[0].staged, Some(AgentGitStaged::PartlyStaged));
    assert!(!format!("{status:?}").contains("a.rs"));
    assert_eq!(AgentCheckState::from_wire("neutral"), AgentCheckState::Pending, "never pass");
}

#[test]
fn a_pull_requests_detail_crosses_with_its_words() {
    let detail = core::AgentPrDetail {
        gh: core::AgentGhState { gh: "ok".into(), ..Default::default() },
        why: Some("too_large".into()),
        repo: "acme/app".into(),
        author: "secret".into(),
        files: vec![core::AgentPrFile {
            path: "secret.rs".into(),
            change: "type_changed".into(),
            adds: 1,
            dels: 2,
        }],
        comments: vec![core::AgentPrComment {
            body: "secret".into(),
            review: Some("approved".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let detail = AgentPrDetail::from_core(detail).unwrap();
    assert_eq!(detail.why, Some(AgentPrWhy::TooLarge));
    assert_eq!(detail.files[0].change, "changed");
    assert_eq!(detail.comments[0].review.as_deref(), Some("approved"));
    assert!(!format!("{detail:?}").contains("secret"));
    assert_eq!(AgentPrWhy::from_wire("no_pr"), Some(AgentPrWhy::NoPr));
    assert_eq!(AgentPrWhy::from_wire("archived"), None);
    let gone = core::AgentPrDetail {
        gh: core::AgentGhState { gh: "maybe".into(), ..Default::default() },
        ..Default::default()
    };
    assert!(AgentPrDetail::from_core(gone).is_none());
}
