// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn calls_are_validated() {
    let call = CallState {
        id: "1".into(),
        state: calls::RINGING.into(),
        incoming: true,
        number: Some("+1 555 0100".into()),
        name: Some("Sam".into()),
        photo: Some(vec![0xff, 0xd8]),
        missed: false,
        since: None,
        controls: None,
    };
    assert!(call.is_valid());
    let shown = format!("{call:?}");
    assert!(!shown.contains("555") && !shown.contains("Sam"), "{shown}");
    assert!(!CallState { state: "on hold".into(), ..call.clone() }.is_valid());
    assert!(!CallState { id: String::new(), ..call.clone() }.is_valid());
    assert!(!CallState { photo: Some(vec![0; calls::MAX_PHOTO_BYTES + 1]), ..call.clone() }.is_valid());
    // Missing fields take their defaults: incoming, not missed.
    let env = Envelope::new("x", &CallState { number: None, name: None, photo: None, ..call }).unwrap();
    let back: CallState = env.body().unwrap();
    assert!(back.incoming && !back.missed && back.number.is_none());
}

#[test]
fn call_log_dial_and_contacts_round_trip_and_hide_private_fields() {
    let dial = CallDial { number: "+1 555 0100".into(), sim: None };
    assert!(dial.is_valid());
    assert!(!format!("{dial:?}").contains("555"));
    assert!(!CallDial { number: "   ".into(), sim: None }.is_valid());
    assert!(!CallDial { number: "1".repeat(calls::MAX_TEXT_BYTES + 1), sim: None }.is_valid());
    // A SIM to dial on: checked, and absent from older phones' messages.
    assert!(CallDial { number: "555".into(), sim: Some("1".into()) }.is_valid());
    assert!(!CallDial { number: "555".into(), sim: Some(String::new()) }.is_valid());
    assert!(!CallDial { number: "555".into(), sim: Some("a\nb".into()) }.is_valid());
    let old = Envelope::new(types::CALL_DIAL, &CallDial { number: "555".into(), sim: None }).unwrap();
    assert_eq!(old.body::<CallDial>().unwrap().sim, None);
    let sims = CallSims {
        sims: vec![
            CallSim { id: "1".into(), label: "SIM 1 · Airtel".into() },
            CallSim { id: "2".into(), label: "SIM 2 · Jio".into() },
        ],
        default: Some("2".into()),
    };
    assert!(sims.is_valid());
    let env = Envelope::new(types::CALL_SIMS, &sims).unwrap();
    assert_eq!(env.body::<CallSims>().unwrap(), sims);
    assert!(!CallSims { default: Some("3".into()), ..sims.clone() }.is_valid());
    assert!(!CallSims { sims: vec![sims.sims[0].clone(); calls::MAX_SIMS + 1], default: None }.is_valid());

    let entry = CallLogEntry {
        id: "10".into(),
        number: "+15550100".into(),
        name: Some("Ada Lovelace".into()),
        direction: calls::DIR_MISSED.into(),
        date: 1_760_000_000_000,
        duration: 0,
        photo: Some(vec![0xff, 0xd8]),
    };
    assert!(!format!("{entry:?}").contains("555") && !format!("{entry:?}").contains("Ada"));
    let env = Envelope::new(types::CALL_LOG, &CallLog { entries: vec![entry.clone()] }).unwrap();
    let back: CallLog = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.entries, vec![entry]);

    let contact = Contact {
        id: "42".into(),
        name: "Ada Lovelace".into(),
        numbers: vec![ContactNumber { number: "+15550100".into(), label: Some("mobile".into()) }],
        starred: true,
        photo: Some(vec![0xff, 0xd8]),
    };
    assert!(!format!("{contact:?}").contains("Ada") && !format!("{contact:?}").contains("555"));
    let get = ContactsListGet { query: Some("Ada".into()), offset: 0, limit: 50 };
    assert!(!format!("{get:?}").contains("Ada"));
    let env = Envelope::new(types::CONTACTS_LIST, &ContactsList { contacts: vec![contact.clone()] }).unwrap();
    let back: ContactsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.contacts, vec![contact]);
}
