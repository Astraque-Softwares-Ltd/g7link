// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::ErrorCode;

use super::{
    serve::{refusal_of, refused_job},
    *,
};

#[test]
fn every_request_and_event_is_named() {
    for t in [
        types::AGENT_GIT_STATUS,
        types::AGENT_GIT_PATCH,
        types::AGENT_GIT_REVIEW,
        types::AGENT_GIT_COMMIT,
        types::AGENT_GIT_PUSH,
        types::AGENT_GIT_FETCH,
        types::AGENT_GIT_BRANCHES,
        types::AGENT_GIT_SWITCH,
        types::AGENT_GIT_JOB,
        types::AGENT_PR_VIEW,
        types::AGENT_PR_CREATE,
        types::AGENT_PR_LIST,
        types::AGENT_WRITE,
        types::AGENT_PR_DETAIL,
        types::AGENT_PR_DIFF,
    ] {
        assert!(is_request(t) && !is_event(t), "{t}");
        assert!(g7link_protocol::lanes::rpc_of(t).is_some(), "{t}");
    }
    for t in [types::AGENT_GIT, types::AGENT_GIT_PROGRESS] {
        assert!(is_event(t) && !is_request(t), "{t}");
    }
    assert!(!is_request(types::AGENT_ASK), "an ask for permission is not \"ask to write it\"");
}

#[test]
fn a_refused_job_fails_at_once_with_its_reason() {
    let error = AgentJobError { reason: "thread_busy".into(), message: "busy".into(), names: Vec::new() };
    let job = refused_job("t1", git::kind::COMMIT, error.clone());
    assert!(job.is_valid(), "{job:?}");
    assert_eq!((job.phase.as_str(), job.mine), ("failed", true));
    assert_eq!(job.error.map(|e| e.reason), Some("thread_busy".into()));
    let env = refusal_of(&error);
    let body = env.body::<g7link_protocol::messages::ErrorBody>().unwrap();
    assert_eq!((body.code, body.msg.as_deref()), (ErrorCode::Busy, Some("thread_busy")));
}
