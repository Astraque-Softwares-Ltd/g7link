// SPDX-License-Identifier: MPL-2.0
use std::{sync::Arc, time::Duration};

use g7link_core::{DeviceKind, Error, FeatureState, NodeEvent, PowerLevel};

use crate::harness::{device_with, pair_qr, until, wait_for, with_timeout};
use crate::platform::Gate;

#[tokio::test(flavor = "multi_thread")]
async fn contacts_list_search_page_and_respect_permissions_and_toggles() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::CONTACTS_SHOW]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Without `contacts.read` on the phone, listing contacts is unsupported.
    assert!(matches!(pc.node.contacts(phone_id, None, 0, 10).await, Err(Error::Unsupported)));

    phone
        .node
        .update_power(
            PowerLevel::NotApplicable,
            vec!["media.control".into(), g7link_core::CONTACTS_READ.into()],
        )
        .await;
    wait_for(&mut pc, "contacts.read unlocked", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == phone_id && m.state("contacts.read") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    let first_two = with_timeout("contacts page 1", pc.node.contacts(phone_id, None, 0, 2)).await.unwrap();
    assert_eq!(first_two.len(), 2);
    assert_eq!((&*first_two[0].name, first_two[0].starred), ("Sam Rivera", true));
    assert_eq!(first_two[0].photo.as_deref(), Some(&[0xff, 0xd8][..]));
    // Oversized photo on c2 was stripped rather than dropping the contact.
    assert_eq!((&*first_two[1].name, first_two[1].photo.as_ref()), ("Alex Chen", None));

    let rest = with_timeout("contacts page 2", pc.node.contacts(phone_id, None, 2, 10)).await.unwrap();
    assert_eq!(rest.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Jordan Patel", "Priya Nair"]);

    let searched = with_timeout("contacts search", pc.node.contacts(phone_id, Some("patel".into()), 0, 10))
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].name, "Jordan Patel");

    phone.node.contacts_changed().await;
    wait_for(&mut pc, "contacts changed", |e| match e {
        NodeEvent::ContactsChanged { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    // Turning `contacts` off for this PC refuses contact queries.
    phone.node.set_device_toggle(pc_id, "contacts", false).unwrap();
    assert!(matches!(pc.node.contacts(phone_id, None, 0, 10).await, Err(Error::Denied)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_cant_keep_more_contact_lookups_running_than_the_background_limit() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::CONTACTS_SHOW]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::CONTACTS_READ]).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    let gate = Arc::new(Gate::default());
    *phone.platform.contacts_gate.lock().unwrap() = Some(gate.clone());
    let asks: Vec<_> = (0..40)
        .map(|_| {
            let pc = pc.node.clone();
            tokio::spawn(async move { pc.contacts(phone_id, None, 0, 10).await })
        })
        .collect();
    // The PC has at most 16 RPCs in flight to a phone; the rest wait their turn.
    until("the first lookups running", || gate.held() >= 16).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let running = gate.held();
    assert!(running <= 16, "{running} lookups running at once");
    assert!(asks.iter().all(|a| !a.is_finished()), "none is turned away");

    gate.open();
    for ask in asks {
        if let Err(e) = with_timeout("contacts lookup", ask).await.unwrap() {
            panic!("unexpected {e:?}");
        }
    }
    let counters = pc.node.wire_counters(phone_id).unwrap();
    assert_eq!(counters.busy_received, 0);
}
