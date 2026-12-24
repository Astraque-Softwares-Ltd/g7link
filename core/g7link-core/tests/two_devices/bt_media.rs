// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{DeviceKind, NodeEvent};

use crate::harness::{TestDevice, apart, device, pair_qr, together, wait_for};

/// Unlike other toggles, `bt_media` is kept the same on both devices: a
/// change on either reaches the other, which doesn't send it back.
#[tokio::test(flavor = "multi_thread")]
async fn bt_media_is_kept_the_same_on_both_devices() {
    use g7link_core::BT_MEDIA_TOGGLE;
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let allowed = |dev: &TestDevice, peer: g7link_core::DeviceId| {
        dev.node.device_toggles(peer).unwrap().contains(&(BT_MEDIA_TOGGLE, true))
    };
    let changed_by = |from: g7link_core::DeviceId, to: bool| {
        move |e: &NodeEvent| match e {
            NodeEvent::DeviceToggleChanged { device, toggle, on }
                if *device == from && toggle == BT_MEDIA_TOGGLE && *on == to =>
            {
                Some(())
            }
            _ => None,
        }
    };
    assert!(!allowed(&pc, phone_id) && !allowed(&phone, pc_id), "off by default on both");

    // Turned on and straight off again on the PC: the phone ends up off.
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, true).unwrap();
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, false).unwrap();
    wait_for(&mut phone, "on from the PC", changed_by(pc_id, true)).await;
    wait_for(&mut phone, "off from the PC", changed_by(pc_id, false)).await;
    assert!(!allowed(&phone, pc_id));
    // No echo: an "on" sent back would turn the PC's on again.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!allowed(&pc, phone_id), "the phone didn't send the change back");
    while let Ok(event) = pc.events.try_recv() {
        assert!(!matches!(event, NodeEvent::DeviceToggleChanged { .. }), "echoed: {event:?}");
    }

    // On the phone: the PC follows.
    phone.node.set_device_toggle(pc_id, BT_MEDIA_TOGGLE, true).unwrap();
    wait_for(&mut pc, "on from the phone", changed_by(phone_id, true)).await;
    assert!(allowed(&pc, phone_id) && allowed(&phone, pc_id));
    tokio::time::sleep(Duration::from_secs(1)).await;
    while let Ok(event) = phone.events.try_recv() {
        assert!(!matches!(event, NodeEvent::DeviceToggleChanged { .. }), "echoed: {event:?}");
    }
}

fn bt_media_on(dev: &TestDevice, peer: g7link_core::DeviceId) -> bool {
    dev.node.device_toggles(peer).unwrap().contains(&(g7link_core::BT_MEDIA_TOGGLE, true))
}

fn bt_media_from(from: g7link_core::DeviceId, to: bool) -> impl FnMut(&NodeEvent) -> Option<()> {
    move |e| match e {
        NodeEvent::DeviceToggleChanged { device, toggle, on }
            if *device == from && toggle == g7link_core::BT_MEDIA_TOGGLE && *on == to =>
        {
            Some(())
        }
        _ => None,
    }
}

/// Waits a second, then fails if `dev` reported a `bt_media` change since
/// its events were last read.
async fn no_bt_media_change(dev: &mut TestDevice) {
    tokio::time::sleep(Duration::from_secs(1)).await;
    while let Ok(event) = dev.events.try_recv() {
        assert!(!matches!(event, NodeEvent::DeviceToggleChanged { .. }), "{}: {event:?}", dev.name);
    }
}

/// A `bt_media` change made while the other device is offline reaches it when
/// they connect again.
#[tokio::test(flavor = "multi_thread")]
async fn bt_media_changed_while_apart_reaches_the_other_device() {
    use g7link_core::BT_MEDIA_TOGGLE;
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, true).unwrap();
    wait_for(&mut phone, "on from the PC", bt_media_from(pc_id, true)).await;

    apart(&pc, &phone).await;
    phone.node.set_device_toggle(pc_id, BT_MEDIA_TOGGLE, false).unwrap();
    assert!(bt_media_on(&pc, phone_id), "the PC doesn't know yet");
    no_bt_media_change(&mut phone).await;

    together(&pc, &phone).await;
    wait_for(&mut pc, "off from the phone", bt_media_from(phone_id, false)).await;
    assert!(!bt_media_on(&pc, phone_id) && !bt_media_on(&phone, pc_id));
    // The PC's older "on", sent as they connected, didn't undo it.
    no_bt_media_change(&mut phone).await;
    assert!(!bt_media_on(&phone, pc_id));
}

/// Changed on both while apart: the later change wins on both.
#[tokio::test(flavor = "multi_thread")]
async fn bt_media_changed_on_both_while_apart_keeps_the_later_change() {
    use g7link_core::BT_MEDIA_TOGGLE;
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    apart(&pc, &phone).await;
    phone.node.set_device_toggle(pc_id, BT_MEDIA_TOGGLE, true).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, false).unwrap();
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, true).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    phone.node.set_device_toggle(pc_id, BT_MEDIA_TOGGLE, false).unwrap();
    no_bt_media_change(&mut pc).await;
    no_bt_media_change(&mut phone).await;

    // The phone turned it off last.
    together(&pc, &phone).await;
    wait_for(&mut pc, "off from the phone", bt_media_from(phone_id, false)).await;
    no_bt_media_change(&mut phone).await;
    assert!(!bt_media_on(&pc, phone_id) && !bt_media_on(&phone, pc_id));

    // And the other way round: the PC last.
    apart(&pc, &phone).await;
    phone.node.set_device_toggle(pc_id, BT_MEDIA_TOGGLE, false).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, true).unwrap();
    no_bt_media_change(&mut pc).await;
    no_bt_media_change(&mut phone).await;
    together(&pc, &phone).await;
    wait_for(&mut phone, "on from the PC", bt_media_from(pc_id, true)).await;
    no_bt_media_change(&mut pc).await;
    assert!(bt_media_on(&pc, phone_id) && bt_media_on(&phone, pc_id));
}

/// A device that never changed `bt_media` sends nothing on connect, so its
/// default doesn't replace a choice made on the other one.
#[tokio::test(flavor = "multi_thread")]
async fn a_bt_media_never_changed_doesnt_override_the_other_device() {
    use g7link_core::BT_MEDIA_TOGGLE;
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Never changed on either: nothing happens on connect.
    apart(&pc, &phone).await;
    together(&pc, &phone).await;
    no_bt_media_change(&mut pc).await;
    no_bt_media_change(&mut phone).await;
    assert!(!bt_media_on(&pc, phone_id) && !bt_media_on(&phone, pc_id), "both still off");

    // Turned on on the PC while apart; the phone's default "off" stays home.
    apart(&pc, &phone).await;
    pc.node.set_device_toggle(phone_id, BT_MEDIA_TOGGLE, true).unwrap();
    together(&pc, &phone).await;
    wait_for(&mut phone, "on from the PC", bt_media_from(pc_id, true)).await;
    no_bt_media_change(&mut pc).await;
    assert!(bt_media_on(&pc, phone_id) && bt_media_on(&phone, pc_id));
}
