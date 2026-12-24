// SPDX-License-Identifier: MPL-2.0
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use g7link_core::{DeviceKind, Error, FeatureState, NodeEvent, PowerLevel};

use crate::harness::{
    TestDevice, device, device_with, drain, pair_qr, until, wait_for, wait_offline, with_timeout,
};
use crate::notifications::note;

/// The Bluetooth beacon keys `dev` has, once it has `count`.
async fn beacon_keys(dev: &TestDevice, count: usize) -> Vec<(g7link_core::DeviceId, [u8; 32])> {
    with_timeout("beacon keys", async {
        loop {
            let keys = dev.node.ble_beacon_keys();
            if keys.len() == count {
                return keys;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_and_a_pc_share_a_beacon_key_until_unpaired() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    let mut other_pc = device("Laptop", DeviceKind::Desktop).await;
    pair_qr(&mut pc, &mut phone).await;
    pair_qr(&mut pc, &mut other_pc).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let on_pc = beacon_keys(&pc, 1).await;
    assert_eq!(on_pc[0].0, phone_id, "a PC shares one with phones only");
    assert_eq!(beacon_keys(&phone, 1).await, vec![(pc_id, on_pc[0].1)]);
    assert!(other_pc.node.ble_beacon_keys().is_empty());

    with_timeout("unpair", pc.node.unpair(phone_id)).await.unwrap();
    beacon_keys(&pc, 0).await;
    beacon_keys(&phone, 0).await;
}

/// Carries values between two Bluetooth link ends, as the platforms do, until
/// the returned task is aborted.
fn wire(a: Arc<g7link_core::BleEndpoint>, b: Arc<g7link_core::BleEndpoint>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let mut moved = false;
            while let Some(value) = a.next_outbound() {
                moved = true;
                if b.receive(&value).is_err() {
                    return;
                }
            }
            while let Some(value) = b.next_outbound() {
                moved = true;
                if a.receive(&value).is_err() {
                    return;
                }
            }
            if !moved {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    })
}

/// A phone and a PC paired, both letting each other use Bluetooth, with the
/// secret shared.
async fn ble_pair() -> (TestDevice, TestDevice) {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &["ble.link"]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &["ble.link"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    beacon_keys(&phone, 1).await;
    pc.node.set_device_toggle(phone_id, "ble_link", true).unwrap();
    phone.node.set_device_toggle(pc_id, "ble_link", true).unwrap();
    (pc, phone)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bluetooth_link_comes_up_and_carries_a_ring() {
    let (pc, phone) = ble_pair().await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    let pump = wire(on_phone.clone(), on_pc.clone());
    with_timeout("link up", async {
        while !(pc.node.ble_linked(phone_id) && phone.node.ble_linked(pc_id)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(on_pc.peer(), Some(phone_id));
    assert_eq!(on_phone.peer(), Some(pc_id));

    with_timeout("ping", pc.node.ble_ping(phone_id)).await.expect("the phone answers over Bluetooth");
    with_timeout("ping back", phone.node.ble_ping(pc_id)).await.expect("the PC answers over Bluetooth");

    with_timeout("ring", pc.node.ble_ring(phone_id, true)).await.expect("the phone rings");
    assert_eq!(*phone.platform.rings.lock().unwrap(), [true]);
    with_timeout("stop", pc.node.ble_ring(phone_id, false)).await.expect("the phone stops");
    assert_eq!(*phone.platform.rings.lock().unwrap(), [true, false]);

    // A disconnect ends both ends; neither has a link after it.
    pump.abort();
    on_phone.close();
    on_pc.close();
    assert!(!pc.node.ble_linked(phone_id) && !phone.node.ble_linked(pc_id));
    assert!(with_timeout("ping after close", phone.node.ble_ping(pc_id)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn copied_text_and_codes_go_over_bluetooth_without_a_network() {
    let (mut pc, mut phone) = ble_pair().await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    // No network between them: neither reconnects.
    pc.node.set_reconnect(phone_id, false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut pc, phone_id).await;
    wait_offline(&mut phone, pc_id).await;

    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    let pump = wire(on_phone.clone(), on_pc.clone());
    with_timeout("link up", async {
        while !(pc.node.ble_linked(phone_id) && phone.node.ble_linked(pc_id)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;

    // Short text goes over the link, both ways; long text waits for the network.
    with_timeout("clip to phone", pc.node.send_clipboard(phone_id, "over the air".into())).await.unwrap();
    assert_eq!(*phone.platform.clipboard.lock().unwrap(), ["over the air"]);
    with_timeout("clip to pc", phone.node.send_clipboard(pc_id, "and back".into())).await.unwrap();
    assert_eq!(*pc.platform.clipboard.lock().unwrap(), ["and back"]);
    with_timeout("long clip", pc.node.send_clipboard(phone_id, "x".repeat(2049))).await.unwrap();
    assert_eq!(phone.platform.clipboard.lock().unwrap().len(), 1, "queued, not sent");

    // A code in a notification reaches the PC; the notification doesn't.
    let mut code = note("otp", "com.bank", "Bank", false);
    code.text = Some("Your verification code is 493021".into());
    phone.node.notification_posted(code).await;
    let got = wait_for(&mut pc, "code", |e| match e {
        NodeEvent::OneTimeCode { device, code, .. } if *device == phone_id => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got, "493021");

    // With the clipboard off on the phone for the PC, nothing is written there.
    phone.node.set_device_toggle(pc_id, "clipboard", false).unwrap();
    assert!(with_timeout("refused clip", pc.node.send_clipboard(phone_id, "nope".into())).await.is_ok());
    assert_eq!(*phone.platform.clipboard.lock().unwrap(), ["over the air"]);
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_without_a_network_asks_for_the_hotspot_over_bluetooth() {
    use g7link_core::{
        PhoneToggleValue, PhoneToggles, TOGGLES_READ, TOGGLES_SHOW, TOGGLES_WIFI, ringer_modes, toggle_ids,
    };

    let (mut pc, mut phone) = ble_pair().await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.update_power(PowerLevel::NotApplicable, vec!["ble.link".into(), TOGGLES_SHOW.into()]).await;
    phone
        .node
        .update_power(PowerLevel::Elevated, vec!["ble.link".into(), TOGGLES_READ.into(), TOGGLES_WIFI.into()])
        .await;
    wait_for(&mut pc, "toggles.wifi available", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == phone_id && m.state("toggles.wifi") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    pc.node.set_reconnect(phone_id, false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut pc, phone_id).await;
    wait_offline(&mut phone, pc_id).await;

    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    let pump = wire(on_phone.clone(), on_pc.clone());
    with_timeout("link up", async {
        while !(pc.node.ble_linked(phone_id) && phone.node.ble_linked(pc_id)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;

    // The hotspot goes over Bluetooth; nothing else does.
    with_timeout(
        "hotspot",
        pc.node.set_phone_toggle(phone_id, toggle_ids::HOTSPOT.into(), PhoneToggleValue::Bool(true)),
    )
    .await
    .unwrap();
    assert_eq!(
        *phone.platform.phone_toggles.lock().unwrap(),
        [(toggle_ids::HOTSPOT.to_owned(), PhoneToggleValue::Bool(true))]
    );
    let wifi = pc.node.set_phone_toggle(phone_id, toggle_ids::WIFI.into(), PhoneToggleValue::Bool(false));
    assert!(with_timeout("wifi", wifi).await.is_err());

    // The phone's toggles reach the PC over the link, so it sees the hotspot come on.
    let state = PhoneToggles {
        dnd: false,
        ringer: ringer_modes::RING.into(),
        flashlight: None,
        volume: 50,
        brightness: 50,
        wifi: false,
        bluetooth: true,
        hotspot: Some(true),
    };
    phone.node.toggles_changed(state).await.unwrap();
    let got = wait_for(&mut pc, "toggles", |e| match e {
        NodeEvent::PhoneToggles { device, toggles } if *device == phone_id => Some(toggles.hotspot),
        _ => None,
    })
    .await;
    assert_eq!(got, Some(true));
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_touchpad_and_keyboard_work_over_bluetooth() {
    use g7link_core::{INPUT_INJECT, RemoteInput};

    let (mut pc, mut phone) = ble_pair().await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.update_power(PowerLevel::NotApplicable, vec!["ble.link".into(), INPUT_INJECT.into()]).await;
    wait_for(&mut phone, "input.remote available", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == pc_id && m.state("input.remote") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    pc.node.set_reconnect(phone_id, false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut pc, phone_id).await;
    wait_offline(&mut phone, pc_id).await;

    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    // Not pumped yet: motion adds up while the link is busy.
    let mut pump = None;
    for (a, b) in [(&on_phone, &on_pc), (&on_pc, &on_phone)].into_iter().cycle().take(40) {
        while let Some(value) = a.next_outbound() {
            b.receive(&value).unwrap();
        }
        if pc.node.ble_linked(phone_id) && phone.node.ble_linked(pc_id) {
            break;
        }
    }
    assert!(pc.node.ble_linked(phone_id));

    // Turned off on the PC: asked, refused, and nothing moves.
    let check = phone.node.remote_check(pc_id);
    pump.get_or_insert_with(|| wire(on_phone.clone(), on_pc.clone()));
    assert!(matches!(with_timeout("check", check).await, Err(Error::Denied)));
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    with_timeout("check again", phone.node.remote_check(pc_id)).await.unwrap();

    // Motion sent faster than the link takes it arrives added up, in order with keys.
    if let Some(pump) = pump.take() {
        pump.abort();
    }
    for _ in 0..10 {
        phone.node.remote_move(pc_id, 3.0, -2.0).await.unwrap();
    }
    let pump = wire(on_phone.clone(), on_pc.clone());
    let moved = with_timeout("moved", async {
        loop {
            let moved: (f32, f32) = pc
                .platform
                .remote_inputs
                .lock()
                .unwrap()
                .iter()
                .filter_map(|i| match i {
                    RemoteInput::Move { dx, dy } => Some((*dx, *dy)),
                    _ => None,
                })
                .fold((0.0, 0.0), |(x, y), (dx, dy)| (x + dx, y + dy));
            if moved == (30.0, -20.0) {
                return moved;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(moved, (30.0, -20.0));
    let moves = pc.platform.remote_inputs.lock().unwrap().len();
    assert!(moves < 10, "added up into fewer moves: {moves}");

    let key = RemoteInput::Key { key: "enter".into(), mods: Vec::new() };
    with_timeout("key", phone.node.remote_input(pc_id, key.clone())).await.unwrap();
    with_timeout("text", phone.node.remote_input(pc_id, RemoteInput::Text { text: "hi".into() }))
        .await
        .unwrap();
    let inputs = pc.platform.remote_inputs.lock().unwrap().clone();
    assert_eq!(inputs[inputs.len() - 2..], [key, RemoteInput::Text { text: "hi".into() }]);
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_hasnt_turned_bluetooth_on_isnt_linked() {
    let (pc, phone) = ble_pair().await;
    let pc_id = pc.node.device_id();
    phone.node.set_device_toggle(pc_id, "ble_link", false).unwrap();
    assert!(phone.node.ble_connect(pc_id).is_err());

    // Turned off on the PC instead: the phone's handshake is refused.
    phone.node.set_device_toggle(pc_id, "ble_link", true).unwrap();
    pc.node.set_device_toggle(phone.node.device_id(), "ble_link", false).unwrap();
    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    let mut refused = false;
    while let Some(value) = on_phone.next_outbound() {
        refused |= on_pc.receive(&value).is_err();
    }
    assert!(refused && !on_pc.is_up());
}

#[tokio::test(flavor = "multi_thread")]
async fn garbage_before_the_handshake_ends_the_link() {
    let (pc, _phone) = ble_pair().await;
    let on_pc = pc.node.ble_accept();
    // A first fragment announcing 300 bytes: more than a handshake message.
    assert!(on_pc.receive(&[0x80, 0x01, 0x2C, 1, 2, 3]).is_err());
    let on_pc = pc.node.ble_accept();
    assert!(on_pc.receive(&[0x05]).is_err(), "out of sequence");
}

/// A phone and a PC as [`ble_pair`] makes them, with the PC offering
/// `pc_caps` and the phone `phone_caps` (both with `ble.link`), each knowing
/// what the other offers, and the PC taking the phone's input.
async fn remote_pair(pc_caps: &[&str], phone_caps: &[&str]) -> (TestDevice, TestDevice) {
    let (pc, phone) = ble_pair().await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let caps = |extra: &[&str]| -> Vec<String> {
        ["ble.link"].iter().chain(extra).map(|c| (*c).to_owned()).collect()
    };
    pc.node.update_power(PowerLevel::NotApplicable, caps(pc_caps)).await;
    phone.node.update_power(PowerLevel::NotApplicable, caps(phone_caps)).await;
    until("each knows what the other offers", || {
        pc_caps.iter().all(|c| phone.node.peer_offers(pc_id, c))
            && phone_caps.iter().all(|c| pc.node.peer_offers(phone_id, c))
    })
    .await;
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    (pc, phone)
}

/// Brings a Bluetooth link up between `pc` and `phone`, at `att_mtu`: both
/// ends, and the pump carrying values between them with a count of those
/// the phone sent.
async fn link_up(
    pc: &TestDevice,
    phone: &TestDevice,
    att_mtu: u16,
) -> (
    Arc<g7link_core::BleEndpoint>,
    Arc<g7link_core::BleEndpoint>,
    tokio::task::JoinHandle<()>,
    Arc<AtomicUsize>,
) {
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let on_pc = pc.node.ble_accept();
    let on_phone = phone.node.ble_connect(pc_id).unwrap();
    on_pc.set_mtu(att_mtu);
    on_phone.set_mtu(att_mtu);
    let sent = Arc::new(AtomicUsize::new(0));
    let pump = tapped_wire(on_phone.clone(), on_pc.clone(), sent.clone());
    until("link up", || pc.node.ble_linked(phone_id) && phone.node.ble_linked(pc_id)).await;
    (on_pc, on_phone, pump, sent)
}

/// [`wire`], counting the values `phone` sends.
fn tapped_wire(
    phone: Arc<g7link_core::BleEndpoint>,
    pc: Arc<g7link_core::BleEndpoint>,
    sent: Arc<AtomicUsize>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let mut moved = false;
            while let Some(value) = phone.next_outbound() {
                moved = true;
                sent.fetch_add(1, Ordering::SeqCst);
                if pc.receive(&value).is_err() {
                    return;
                }
            }
            while let Some(value) = pc.next_outbound() {
                moved = true;
                if phone.receive(&value).is_err() {
                    return;
                }
            }
            if !moved {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    })
}

fn text_state(rev: u32, applied: u32, before: &str, after: &str) -> g7link_core::RemoteTextState {
    g7link_core::RemoteTextState {
        focus: 3,
        field: 9,
        epoch: 0,
        rev,
        applied,
        kind: g7link_core::TextFieldKind::Mirror,
        app: Some("Writer".into()),
        label: Some("Document".into()),
        window: false,
        multiline: true,
        start: 0,
        before: before.into(),
        after: after.into(),
        anchor: None,
        more_before: false,
        more_after: false,
        icon: Some("0123456789abcdef".into()),
    }
}

fn pc_text_state(
    from: g7link_core::DeviceId,
) -> impl FnMut(&NodeEvent) -> Option<g7link_core::RemoteTextState> {
    move |e| match e {
        NodeEvent::PcTextState { device, state } if *device == from => Some(state.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_typing_box_follows_the_pc_over_bluetooth() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, INPUT_APP_ICON, INPUT_INJECT, INPUT_TEXT_MIRROR, RemoteInput};

    let (mut pc, mut phone) = remote_pair(
        &[BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR, INPUT_APP_ICON],
        &[BLE_REMOTE_CAPABILITY],
    )
    .await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_reconnect(phone_id, false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut pc, phone_id).await;
    wait_offline(&mut phone, pc_id).await;
    let (_on_pc, on_phone, pump, _) = link_up(&pc, &phone, 517).await;

    // The box opens: the PC hears it over the link.
    with_timeout("watch", phone.node.remote_text_watch(pc_id, true)).await.unwrap();
    wait_for(&mut pc, "the phone watches", |e| match e {
        NodeEvent::TextWatch { device, on: true } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    // A long field arrives cut to what a message on the link holds.
    let long = text_state(1, 0, &"b".repeat(4000), &"a".repeat(1000));
    with_timeout("state", pc.node.remote_text_state(phone_id, &long)).await.unwrap();
    let heard = wait_for(&mut phone, "the PC's field", pc_text_state(pc_id)).await;
    assert_eq!((heard.before.len(), heard.after.len()), (2048, 512));
    assert_eq!(heard.start, 4000 - 2048);
    assert!(heard.more_before && heard.more_after);
    assert_eq!(heard.caret(), long.caret());
    assert_eq!(heard.label, long.label);

    // An edit runs, and the next state says it did.
    let edit = RemoteInput::Edit { focus: 3, seq: 1, range: None, moves: 0, backspaces: 1, text: "c".into() };
    with_timeout("edit", phone.node.remote_input(pc_id, edit.clone())).await.unwrap();
    assert!(pc.platform.remote_inputs.lock().unwrap().contains(&edit));
    let after = text_state(2, 1, "bc", "");
    with_timeout("state", pc.node.remote_text_state(phone_id, &after)).await.unwrap();
    let heard = wait_for(&mut phone, "the PC's field", pc_text_state(pc_id)).await;
    assert_eq!((heard.applied, heard.before.as_str()), (1, "bc"));
    assert!(phone.node.remote_route_state(pc_id).ble_linked);

    // Icons need the session: nothing goes on the link for one.
    pump.abort();
    let icon = phone.node.remote_app_icon(pc_id, "0123456789abcdef".into()).await;
    assert!(matches!(icon, Err(Error::Offline)), "{icon:?}");
    assert!(on_phone.next_outbound().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn states_dont_queue_behind_a_slow_link() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR};

    let (mut pc, mut phone) =
        remote_pair(&[BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR], &[BLE_REMOTE_CAPABILITY])
            .await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_reconnect(phone_id, false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut pc, phone_id).await;
    wait_offline(&mut phone, pc_id).await;
    let (on_pc, on_phone, pump, _) = link_up(&pc, &phone, 23).await;

    // The link takes nothing for a while; the field changes thirty times.
    pump.abort();
    for rev in 1..=30 {
        let state = text_state(rev, 0, &format!("draft {rev} ").repeat(40), "");
        pc.node.remote_text_state(phone_id, &state).await.unwrap();
    }
    drain(&mut phone);
    let pump = wire(on_phone.clone(), on_pc.clone());
    let heard = wait_for(&mut phone, "the PC's field", pc_text_state(pc_id)).await;
    assert_eq!(heard.rev, 30, "only the newest went");
    assert!(heard.before.len() <= 512, "cut for a small MTU: {}", heard.before.len());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!drain(&mut phone).iter().any(|e| matches!(e, NodeEvent::PcTextState { .. })));
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_asks_to_use_bluetooth() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, BleUseState};

    let (mut pc, phone) = remote_pair(&[BLE_REMOTE_CAPABILITY], &[BLE_REMOTE_CAPABILITY]).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    pc.node.set_device_toggle(phone_id, "ble_link", false).unwrap();
    drain(&mut pc);
    let requested =
        |e: &NodeEvent| matches!(e, NodeEvent::BleLinkRequested { device } if *device == phone_id);

    // Off on the PC: its user is asked, once.
    let ask = phone.node.ble_use(pc_id, true, true);
    assert_eq!(with_timeout("ask", ask).await.unwrap(), BleUseState::Asking);
    wait_for(&mut pc, "the prompt", |e| requested(e).then_some(())).await;
    let again = phone.node.ble_use(pc_id, true, true);
    assert_eq!(with_timeout("ask again", again).await.unwrap(), BleUseState::Asking, "still showing");
    // "Not now": the phone is told, and asking again within a minute doesn't prompt.
    pc.node.ble_prompt_closed(phone_id);
    let poll = phone.node.ble_use(pc_id, true, false);
    assert_eq!(with_timeout("poll", poll).await.unwrap(), BleUseState::Off);
    let again = phone.node.ble_use(pc_id, true, true);
    assert_eq!(with_timeout("ask again", again).await.unwrap(), BleUseState::Off);
    assert!(!drain(&mut pc).iter().any(requested), "one prompt a minute");
    assert!(!pc.node.ble_held(phone_id));

    // Allowed: held, and the PC can be connected to.
    pc.node.set_device_toggle(phone_id, "ble_link", true).unwrap();
    let poll = phone.node.ble_use(pc_id, true, false);
    assert_eq!(with_timeout("poll", poll).await.unwrap(), BleUseState::Open);
    wait_for(&mut pc, "a window", |e| match e {
        NodeEvent::BleWanted { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(pc.node.ble_held(phone_id));
    let (_on_pc, _on_phone, pump, _) = link_up(&pc, &phone, 517).await;
    let renew = phone.node.ble_use(pc_id, true, false);
    assert_eq!(with_timeout("renew", renew).await.unwrap(), BleUseState::Linked);

    // Let go of.
    drain(&mut pc);
    let stop = phone.node.ble_use(pc_id, false, false);
    assert_eq!(with_timeout("stop", stop).await.unwrap(), BleUseState::Off);
    wait_for(&mut pc, "the hold ends", |e| match e {
        NodeEvent::BleHoldChanged { device, held: false } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert!(!pc.node.ble_held(phone_id));
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_touchpad_opens_no_bluetooth_window_while_the_network_does() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, BleUseReply, BleUseState, RemoteRoute};

    let (mut pc, phone) = remote_pair(&[BLE_REMOTE_CAPABILITY], &[BLE_REMOTE_CAPABILITY]).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    drain(&mut pc);
    let window = |e: &NodeEvent| matches!(e, NodeEvent::BleWanted { device } if *device == phone_id);
    let held_only = BleUseReply { lease: Some(45), window: Some(0), ..BleUseReply::new(BleUseState::Open) };

    // Auto, with a session that answers: the link is held, and no window opens.
    for _ in 0..3 {
        let renew = phone.node.ble_use_renew(pc_id, true);
        assert_eq!(with_timeout("renew", renew).await.unwrap(), held_only);
    }
    assert!(pc.node.ble_held(phone_id));
    assert!(!drain(&mut pc).iter().any(window));

    // Bluetooth picked: one opens, but only when the phone can look for it.
    phone.node.set_remote_route(pc_id, RemoteRoute::Bluetooth).unwrap();
    let renew = phone.node.ble_use_renew(pc_id, false);
    assert_eq!(with_timeout("not looking", renew).await.unwrap(), held_only);
    assert!(!drain(&mut pc).iter().any(window));
    let renew = phone.node.ble_use_renew(pc_id, true);
    let reply = with_timeout("looking", renew).await.unwrap();
    assert_eq!((reply.state, reply.window), (BleUseState::Open, Some(30)));
    wait_for(&mut pc, "a window", |e| window(e).then_some(())).await;

    // Back to Auto: a link that's up is still held.
    phone.node.set_remote_route(pc_id, RemoteRoute::Auto).unwrap();
    let (_on_pc, _on_phone, pump, _) = link_up(&pc, &phone, 517).await;
    let renew = phone.node.ble_use_renew(pc_id, true);
    assert_eq!(with_timeout("linked", renew).await.unwrap().state, BleUseState::Linked);
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_phone_finds_the_pc_busy() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, BleUseState};

    let (mut pc, phone) = remote_pair(&[BLE_REMOTE_CAPABILITY], &[BLE_REMOTE_CAPABILITY]).await;
    let pc_id = pc.node.device_id();
    let mut other = device_with("Galaxy", DeviceKind::Phone, &["ble.link", BLE_REMOTE_CAPABILITY]).await;
    pair_qr(&mut pc, &mut other).await;
    let other_id = other.node.device_id();
    beacon_keys(&other, 1).await;
    pc.node.set_device_toggle(other_id, "ble_link", true).unwrap();
    other.node.set_device_toggle(pc_id, "ble_link", true).unwrap();
    until("the PC knows the other phone", || pc.node.peer_offers(other_id, BLE_REMOTE_CAPABILITY)).await;

    // The PC serves one link: while the first phone has it, the other waits.
    let (_on_pc, _on_phone, pump, _) = link_up(&pc, &phone, 517).await;
    assert_eq!(with_timeout("ask", other.node.ble_use(pc_id, true, true)).await.unwrap(), BleUseState::Busy);
    assert!(!pc.node.ble_held(other_id));
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pinned_route_is_used_and_falls_back() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, INPUT_INJECT, RemoteInput, RemotePath, RemoteRoute};

    let (pc, mut phone) = remote_pair(&[BLE_REMOTE_CAPABILITY, INPUT_INJECT], &[BLE_REMOTE_CAPABILITY]).await;
    let pc_id = pc.node.device_id();
    let (on_pc, on_phone, pump, sent) = link_up(&pc, &phone, 517).await;
    let key = |n: usize| RemoteInput::Key { key: format!("f{n}"), mods: Vec::new() };

    // Pinned to Bluetooth with both up: the key goes on the link.
    phone.node.set_remote_route(pc_id, RemoteRoute::Bluetooth).unwrap();
    let state = wait_for(&mut phone, "the route", |e| match e {
        NodeEvent::RemoteRouteChanged { device, state } if *device == pc_id => Some(*state),
        _ => None,
    })
    .await;
    assert_eq!(
        (state.route, state.active, state.fallback),
        (RemoteRoute::Bluetooth, Some(RemotePath::Ble), false)
    );
    assert!(state.ble_remote && state.ble_linked);
    let before = sent.load(Ordering::SeqCst);
    with_timeout("key", phone.node.remote_input(pc_id, key(1))).await.unwrap();
    assert!(sent.load(Ordering::SeqCst) > before, "it went on the link");

    // Network: the session.
    phone.node.set_remote_route(pc_id, RemoteRoute::Network).unwrap();
    let before = sent.load(Ordering::SeqCst);
    with_timeout("key", phone.node.remote_input(pc_id, key(2))).await.unwrap();
    assert_eq!(sent.load(Ordering::SeqCst), before, "it went on the session");

    // Pinned to Bluetooth and the link goes: the session.
    phone.node.set_remote_route(pc_id, RemoteRoute::Bluetooth).unwrap();
    pump.abort();
    on_phone.close();
    on_pc.close();
    with_timeout("key", phone.node.remote_input(pc_id, key(3))).await.unwrap();
    let state = phone.node.remote_route_state(pc_id);
    assert_eq!((state.active, state.fallback, state.ble_linked), (Some(RemotePath::Session), true, false));
    assert_eq!(pc.platform.remote_inputs.lock().unwrap()[..], [key(1), key(2), key(3)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn input_keeps_its_order_across_a_switch() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, INPUT_INJECT, RemoteInput, RemoteRoute};

    let (pc, phone) = remote_pair(&[BLE_REMOTE_CAPABILITY, INPUT_INJECT], &[BLE_REMOTE_CAPABILITY]).await;
    let pc_id = pc.node.device_id();
    let (_on_pc, _on_phone, pump, sent) = link_up(&pc, &phone, 185).await;
    let handshake = sent.load(Ordering::SeqCst);
    let typed: Vec<RemoteInput> = (0..50).map(|n| RemoteInput::Text { text: format!("{n} ") }).collect();
    for (n, input) in typed.iter().enumerate() {
        let route = if n % 2 == 0 { RemoteRoute::Bluetooth } else { RemoteRoute::Network };
        phone.node.set_remote_route(pc_id, route).unwrap();
        with_timeout("key", phone.node.remote_input(pc_id, input.clone())).await.unwrap();
    }
    assert!(sent.load(Ordering::SeqCst) > handshake, "some went on the link");
    assert_eq!(*pc.platform.remote_inputs.lock().unwrap(), typed, "in order, none twice");
    pump.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_pc_gets_no_ble_use() {
    use g7link_core::{
        BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR, RemoteInput, RemotePath, RemoteRoute,
    };

    // A PC whose link carries input but that doesn't offer `ble.remote`.
    let (pc, phone) = remote_pair(&[INPUT_INJECT, INPUT_TEXT_MIRROR], &[BLE_REMOTE_CAPABILITY]).await;
    let pc_id = pc.node.device_id();
    assert!(matches!(phone.node.ble_use(pc_id, true, true).await, Err(Error::Unsupported)));
    let (on_pc, on_phone, pump, sent) = link_up(&pc, &phone, 517).await;
    let handshake = sent.load(Ordering::SeqCst);

    // With a session, input takes it whatever the route: as before the picker.
    phone.node.set_remote_route(pc_id, RemoteRoute::Bluetooth).unwrap();
    let state = phone.node.remote_route_state(pc_id);
    assert!(!state.ble_remote && !state.fallback);
    assert_eq!(state.active, Some(RemotePath::Session));
    let key = RemoteInput::Key { key: "enter".into(), mods: Vec::new() };
    with_timeout("key", phone.node.remote_input(pc_id, key.clone())).await.unwrap();
    assert_eq!(sent.load(Ordering::SeqCst), handshake, "nothing on the link");
    // The typing box's watch doesn't go on the link either.
    let mut phone = phone;
    pc.node.set_reconnect(phone.node.device_id(), false).unwrap();
    phone.node.set_reconnect(pc_id, false).unwrap();
    wait_offline(&mut phone, pc_id).await;
    assert!(matches!(phone.node.remote_text_watch(pc_id, true).await, Err(Error::Offline)));
    // Without one, the link.
    with_timeout("key", phone.node.remote_input(pc_id, key.clone())).await.unwrap();
    assert!(sent.load(Ordering::SeqCst) > handshake);
    assert_eq!(*pc.platform.remote_inputs.lock().unwrap(), [key.clone(), key]);
    pump.abort();
    drop((on_pc, on_phone));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_state_from_the_old_path_is_dropped() {
    use g7link_core::{BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR, RemoteRoute};

    let (mut pc, mut phone) =
        remote_pair(&[BLE_REMOTE_CAPABILITY, INPUT_INJECT, INPUT_TEXT_MIRROR], &[BLE_REMOTE_CAPABILITY])
            .await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let (_on_pc, _on_phone, pump, _) = link_up(&pc, &phone, 517).await;
    let watching = |e: &NodeEvent| match e {
        NodeEvent::TextWatch { device, on: true } if *device == phone_id => Some(()),
        _ => None,
    };

    // Watching over the session: rev 5 comes that way.
    phone.node.set_remote_route(pc_id, RemoteRoute::Network).unwrap();
    phone.node.remote_text_watch(pc_id, true).await.unwrap();
    wait_for(&mut pc, "the phone watches", watching).await;
    pc.node.remote_text_state(phone_id, &text_state(5, 0, "five", "")).await.unwrap();
    assert_eq!(wait_for(&mut phone, "rev 5", pc_text_state(pc_id)).await.rev, 5);

    // The route moves to the link and the watch with it: rev 4, sent before
    // the move, lands after; it's dropped. Rev 6 isn't.
    phone.node.set_remote_route(pc_id, RemoteRoute::Bluetooth).unwrap();
    phone.node.remote_text_watch(pc_id, true).await.unwrap();
    wait_for(&mut pc, "the phone watches over the link", watching).await;
    pc.node.remote_text_state(phone_id, &text_state(4, 0, "four", "")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    pc.node.remote_text_state(phone_id, &text_state(6, 0, "six", "")).await.unwrap();
    assert_eq!(wait_for(&mut phone, "rev 6", pc_text_state(pc_id)).await.rev, 6, "rev 4 was dropped");
    pump.abort();
}
