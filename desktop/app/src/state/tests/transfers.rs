// SPDX-License-Identifier: GPL-3.0-or-later

use g7link_core::{NodeEvent, TransferState};

use super::super::*;

fn transfer(id: &str, done: u64, state: TransferState) -> Transfer {
    Transfer {
        id: id.into(),
        device: DeviceId([1; 32]),
        direction: g7link_core::Direction::Outgoing,
        names: vec!["a.bin".into()],
        files: 1,
        total: 1000,
        done,
        state,
        recording: false,
        markers: Vec::new(),
        open_on_arrival: false,
    }
}

#[test]
fn transfers_update_in_place_with_a_speed() {
    let mut s = AppState::default();
    let t0 = Instant::now();
    s.update_transfer(transfer("a", 0, TransferState::Running), t0);
    s.update_transfer(transfer("b", 0, TransferState::Waiting), t0);
    assert_eq!(s.transfers.iter().map(|t| t.transfer.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    s.update_transfer(transfer("a", 500, TransferState::Running), t0 + std::time::Duration::from_secs(1));
    let a = s.transfers.iter().find(|t| t.transfer.id == "a").unwrap();
    assert_eq!((a.transfer.done, a.rate), (500, 500.0));
    s.update_transfer(transfer("a", 1000, TransferState::Done { saved: Vec::new() }), t0);
    assert_eq!(s.transfers[1].rate, 0.0, "no speed once finished");

    assert_eq!(s.clear_finished_transfers(), Changes::TRANSFERS);
    assert_eq!(s.transfers.len(), 1, "the waiting one stays");
    for i in 0..(MAX_FINISHED_TRANSFERS + 5) {
        s.update_transfer(transfer(&i.to_string(), 1000, TransferState::Done { saved: Vec::new() }), t0);
    }
    assert_eq!(s.transfers.len(), MAX_FINISHED_TRANSFERS + 1);
}

#[test]
fn unpairing_a_phone_removes_its_transfers_for_good() {
    let mut s = AppState::default();
    let phone = DeviceId([1; 32]);
    s.apply(&NodeEvent::Transfer(transfer("t1", 450, TransferState::Running)));
    let mut other = transfer("t2", 450, TransferState::Running);
    other.device = DeviceId([2; 32]);
    s.apply(&NodeEvent::Transfer(other));

    assert!(s.apply(&NodeEvent::DeviceRemoved(phone)).intersects(Changes::TRANSFERS));
    assert_eq!(s.transfers.len(), 1);
    assert_eq!(s.transfers[0].transfer.id, "t2");

    // Unpairing cancels it, and that news arrives after the row has gone.
    assert_eq!(s.apply(&NodeEvent::Transfer(transfer("t1", 450, TransferState::Cancelled))), Changes::NONE);
    assert_eq!(s.transfers.len(), 1);
}

#[test]
fn transfer_events_update_matching_send_queue_item_in_place() {
    let mut s = AppState::default();
    let peer = DeviceId([1; 32]);
    s.set_send_queue(vec![g7link_core::QueueItem {
        id: "q-transfer-1".into(),
        seq: 1,
        peer,
        peer_name: "Pixel".into(),
        kind: g7link_core::QueueKind::Files,
        status: g7link_core::QueueStatus::Sending,
        created_at: 100,
        expires_at: 200,
        attempts: 1,
        title: "a.bin".into(),
        detail: "1000 B".into(),
        bytes_total: 1000,
        bytes_done: 0,
        files_total: 1,
        files_done: 0,
        files: Vec::new(),
    }]);

    let t = transfer("q-transfer-1", 450, TransferState::Running);
    let changes = s.apply(&NodeEvent::Transfer(t));
    assert_eq!(changes, Changes::TRANSFERS | Changes::QUEUE);
    assert_eq!(s.send_queue[0].bytes_done, 450);
    assert_eq!(s.send_queue[0].bytes_total, 1000);
}
