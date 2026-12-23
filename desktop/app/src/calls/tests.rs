// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use g7link_core::{CallCommand, CallLogEntry, CallSims, Contact, Error};
use serde_json::Value;

use super::{
    commands::{PendingCommand, pending_commands, take_pending},
    dial::{dial_problem, load_chosen, save_chosen, sim_from},
    page::{PageState, view_of},
    pc_audio::{HfpRead, Outcome, connect_outcome, keep_hfp},
    *,
};

fn call(name: Option<&str>, number: Option<&str>) -> CallState {
    CallState {
        id: "1".into(),
        state: "ringing".into(),
        incoming: true,
        number: number.map(Into::into),
        name: name.map(Into::into),
        photo: None,
        missed: false,
        since: None,
        controls: None,
    }
}

fn pending_answer(device: DeviceId, serial: u64) {
    let action = Pending::Answer;
    let pending = PendingCommand { call: "1".into(), state: "ringing".into(), action, serial };
    pending_commands(|p| p.insert(device, pending));
}

#[test]
fn the_phones_update_settles_a_pending_answer() {
    let device = DeviceId([41; 32]);
    pending_answer(device, 1);
    assert_eq!(pending(device, "1"), Some(Pending::Answer));
    assert_eq!(pending(device, "2"), None);

    // Still ringing (a name or photo came in): still on its way.
    assert!(!settle(device, &call(Some("Sam"), None)));
    assert_eq!(pending(device, "1"), Some(Pending::Answer));
    // Another phone's call doesn't count.
    let mut answered = call(None, None);
    answered.state = "active".into();
    assert!(!settle(DeviceId([42; 32]), &answered));
    assert_eq!(pending(device, "1"), Some(Pending::Answer));

    assert!(settle(device, &answered));
    assert_eq!(pending(device, "1"), None);
}

#[test]
fn a_new_call_settles_a_pending_command_for_the_old_one() {
    let device = DeviceId([43; 32]);
    pending_answer(device, 1);
    let mut next = call(None, None);
    next.id = "2".into();
    assert!(settle(device, &next));
    assert_eq!(pending(device, "1"), None);
}

#[test]
fn a_late_failure_or_timeout_keeps_a_newer_request() {
    let device = DeviceId([44; 32]);
    pending_answer(device, 7);
    assert!(!take_pending(device, 6));
    assert_eq!(pending(device, "1"), Some(Pending::Answer));
    assert!(take_pending(device, 7));
    assert_eq!(pending(device, "1"), None);
}

#[test]
fn pending_names_match_qml() {
    assert_eq!(Pending::Answer.name(), "answer");
    assert_eq!(Pending::End.name(), "end");
    assert_eq!(Pending::End.command(), CallCommand::Decline);
}

#[test]
fn callers_are_named_as_well_as_known() {
    assert_eq!(caller(&call(Some("Sam"), Some("+1555"))), "Sam");
    assert_eq!(caller(&call(Some(" "), Some("+1555"))), "+1555");
    assert_eq!(caller(&call(None, None)), "Unknown caller");
}

#[test]
fn call_log_and_contacts_view_matches_numbers_and_formats_json() {
    use g7link_core::ContactNumber;

    page_state(|s| {
        *s = PageState {
            log_status: Status::Ready,
            contacts_status: Status::Ready,
            log: vec![
                CallLogEntry {
                    id: "10".into(),
                    number: "+1 (555) 010-1001".into(),
                    name: None,
                    photo: None,
                    direction: "missed".into(),
                    date: 1700000000000,
                    duration: 0,
                },
                CallLogEntry {
                    id: "9".into(),
                    number: "+15550109999".into(),
                    name: Some("Explicit Name".into()),
                    photo: None,
                    direction: "outgoing".into(),
                    date: 1699990000000,
                    duration: 95,
                },
            ],
            contacts: vec![Contact {
                id: "c1".into(),
                name: "Alice Rivera".into(),
                numbers: vec![ContactNumber { number: "555-010-1001".into(), label: Some("Mobile".into()) }],
                starred: true,
                photo: None,
            }],
            ..PageState::default()
        };
    });

    let v = view();
    assert_eq!(v.log_status, Status::Ready);
    assert_eq!(v.contacts_status, Status::Ready);
    let log: Value = serde_json::from_str(&v.call_log).unwrap();
    let log = log.as_array().unwrap();
    assert_eq!(log.len(), 2);
    // Matched to Alice Rivera by trailing digits!
    assert_eq!(log[0]["name"], "Alice Rivera");
    assert_eq!(log[0]["direction"], "missed");
    assert_eq!(log[1]["name"], "Explicit Name");
    assert_eq!(log[1]["duration"], 95);

    let contacts: Value = serde_json::from_str(&v.contacts).unwrap();
    let contacts = contacts.as_array().unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0]["name"], "Alice Rivera");
    assert_eq!(contacts[0]["starred"], true);
    assert_eq!(contacts[0]["numbers"][0]["label"], "Mobile");

    assert_eq!(dial_problem(&Error::Denied), "Calls are turned off for this phone.");
    assert_eq!(dial_problem(&Error::Offline), "The phone isn't connected.");
}

#[test]
fn the_pages_json_is_made_again_only_when_its_data_changes() {
    use g7link_core::ContactNumber;

    let mut s = PageState {
        log: vec![CallLogEntry {
            id: "1".into(),
            number: "+15550102000".into(),
            name: None,
            photo: None,
            direction: "incoming".into(),
            date: 1_700_000_000_000,
            duration: 30,
        }],
        ..PageState::default()
    };
    let first = view_of(&mut s);

    // A call ringing, then answered, changes nothing the page lists.
    let phone = DeviceId([45; 32]);
    ringing(|r| r.insert(phone, call(Some("Sam"), Some("+15550102000"))));
    let ringing_view = view_of(&mut s);
    ringing(|r| r.remove(&phone));
    assert_eq!(ringing_view.log_generation, first.log_generation);
    assert_eq!(ringing_view.contacts_generation, first.contacts_generation);
    assert!(Arc::ptr_eq(&ringing_view.call_log, &first.call_log), "not serialised again");

    // A new contact: the contacts change, and so does the log, which now
    // names the caller.
    s.contacts.push(Contact {
        id: "c1".into(),
        name: "Sam Otieno".into(),
        numbers: vec![ContactNumber { number: "555-010-2000".into(), label: None }],
        starred: false,
        photo: None,
    });
    s.contacts_changed();
    let added = view_of(&mut s);
    assert_ne!(added.contacts_generation, first.contacts_generation);
    assert_ne!(added.log_generation, first.log_generation);
    assert!(added.call_log.contains("Sam Otieno"));

    // Loaded again, the same: nothing to show again.
    s.contacts_changed();
    s.log_changed();
    let reloaded = view_of(&mut s);
    assert_eq!(reloaded.contacts_generation, added.contacts_generation);
    assert_eq!(reloaded.log_generation, added.log_generation);

    // Another phone's (empty) page is new too.
    let mut other = PageState::default();
    let empty = view_of(&mut other);
    assert_ne!(empty.contacts_generation, added.contacts_generation);
    assert_eq!(&*empty.contacts, "[]");
}

#[test]
fn the_sim_is_the_picked_one_then_the_phones_default_then_the_first() {
    use g7link_core::CallSim;
    let sim = |id: &str| CallSim { id: id.into(), label: format!("SIM {id}") };
    let two = CallSims { sims: vec![sim("1"), sim("2")], default: None };
    assert_eq!(sim_from(&two, None).as_deref(), Some("1"));
    assert_eq!(sim_from(&two, Some("2")).as_deref(), Some("2"));
    // A SIM taken out since: the next best.
    assert_eq!(sim_from(&two, Some("9")).as_deref(), Some("1"));
    let with_default = CallSims { default: Some("2".into()), ..two.clone() };
    assert_eq!(sim_from(&with_default, None).as_deref(), Some("2"));
    assert_eq!(sim_from(&with_default, Some("1")).as_deref(), Some("1"));
    // One SIM, or none listed: nothing to pick, the phone decides.
    assert_eq!(sim_from(&CallSims { sims: vec![sim("1")], default: None }, Some("1")), None);
    assert_eq!(sim_from(&CallSims::default(), None), None);
}

#[test]
fn sim_choices_round_trip_through_their_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("call-sims.json");
    let phone = DeviceId([3; 32]);
    save_chosen(&path, &HashMap::from([(phone, "2".to_owned())])).unwrap();
    assert_eq!(load_chosen(&path).get(&phone).map(String::as_str), Some("2"));
    assert!(load_chosen(&dir.path().join("missing.json")).is_empty());
}

#[test]
fn only_an_ended_call_takes_call_audio_off_this_pc() {
    assert!(releases_call_audio(CallGone::Ended, false));
    assert!(!releases_call_audio(CallGone::Ended, true));
    assert!(!releases_call_audio(CallGone::LinkLost, false));
    assert!(!releases_call_audio(CallGone::Removed, false));
}

#[test]
fn a_connect_outliving_its_call_is_undone_quietly() {
    assert_eq!(connect_outcome(true, false), Outcome::CallGone);
    assert_eq!(connect_outcome(true, true), Outcome::AsIs);
    assert_eq!(connect_outcome(false, false), Outcome::AsIs);
    assert_eq!(connect_outcome(false, true), Outcome::AsIs);
}

#[test]
fn an_older_call_audio_read_never_replaces_a_newer_one() {
    let status = |detail: &str| bt_hfp::HfpStatus { detail: detail.into(), ..Default::default() };
    let mut slot = None;
    assert!(keep_hfp(&mut slot, HfpRead { read: 2, device: None, status: status("connected") }));
    assert!(!keep_hfp(&mut slot, HfpRead { read: 1, device: None, status: status("media only") }));
    assert_eq!(slot.as_ref().map(|r| r.status.detail.as_str()), Some("connected"));
    assert!(keep_hfp(&mut slot, HfpRead { read: 3, device: None, status: status("off") }));
    assert_eq!(slot.as_ref().map(|r| r.status.detail.as_str()), Some("off"));
}
