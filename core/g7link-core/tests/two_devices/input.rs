// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{DeviceKind, Error, FeatureState, NodeEvent, PowerLevel};

use crate::harness::{WAIT, device, device_with, pair_qr, wait_for, with_timeout};

/// A PC tells a phone that may control it when a text box gets the focus,
/// and tells no phone that may not.
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_says_when_a_text_box_has_the_focus() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &["input.inject"]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Remote input is off for the phone: nothing goes.
    with_timeout("focus while off", pc.node.remote_text_focus(phone_id, true)).await.unwrap();
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    with_timeout("focus", pc.node.remote_text_focus(phone_id, true)).await.unwrap();
    let first = wait_for(&mut phone, "text focus", |e| match e {
        NodeEvent::PcTextFocus { device, editable } => Some((*device, *editable)),
        _ => None,
    })
    .await;
    // The first the phone hears is the one sent while remote input was on.
    assert_eq!(first, (pc_id, true));
    with_timeout("blur", pc.node.remote_text_focus(phone_id, false)).await.unwrap();
    let second = wait_for(&mut phone, "text blur", |e| match e {
        NodeEvent::PcTextFocus { device, editable } => Some((*device, *editable)),
        _ => None,
    })
    .await;
    assert_eq!(second, (pc_id, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_input_needs_toggle_and_delivers_motion_keys_and_slides() {
    use g7link_core::{
        ButtonAction, INPUT_INJECT, KeyMod, MouseButton, RemoteInput, SlideAction, remote_keys,
    };

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Without `input.inject` on the PC, remote input is unsupported.
    assert!(matches!(phone.node.remote_check(pc_id).await, Err(Error::Unsupported)));
    assert!(matches!(
        phone
            .node
            .remote_input(
                pc_id,
                RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Click }
            )
            .await,
        Err(Error::Unsupported)
    ));

    // The PC announces `input.inject`.
    pc.node.update_power(PowerLevel::NotApplicable, vec!["media.control".into(), INPUT_INJECT.into()]).await;
    wait_for(&mut phone, "input.remote available on phone", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == pc_id && m.state("input.remote") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    // On the PC, `remote_input` is off by default: the first ask is refused and
    // triggers the one-time prompt event on the PC.
    let toggles = pc.node.device_toggles(phone_id).unwrap();
    assert!(toggles.contains(&("remote_input", false)));
    assert!(matches!(phone.node.remote_check(pc_id).await, Err(Error::Denied)));
    wait_for(&mut pc, "remote input prompt", |e| match e {
        NodeEvent::RemoteInputRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    // While the toggle is off, discrete and datagram inputs are both refused.
    assert!(matches!(
        phone
            .node
            .remote_input(
                pc_id,
                RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Click }
            )
            .await,
        Err(Error::Denied)
    ));
    assert!(matches!(
        phone.node.remote_input(pc_id, RemoteInput::Move { dx: 10.0, dy: 20.0 }).await,
        Err(Error::Denied)
    ));
    phone.node.remote_move(pc_id, 10.0, 20.0).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(pc.platform.remote_inputs.lock().unwrap().is_empty(), "nothing injected while toggle is off");

    // The PC user enables `remote_input` for this phone.
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    with_timeout("remote_check allowed", phone.node.remote_check(pc_id)).await.unwrap();

    // Pointer motion (datagram), buttons, drag, scroll, text, keys, slides, and laser.
    phone.node.remote_move(pc_id, 18.5, -12.0).await.unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if pc.platform.remote_inputs.lock().unwrap().contains(&RemoteInput::Move { dx: 18.5, dy: -12.0 }) {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for move datagram");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let events = vec![
        RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Click },
        RemoteInput::Button { button: MouseButton::Right, action: ButtonAction::Click },
        RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Down },
        RemoteInput::Button { button: MouseButton::Left, action: ButtonAction::Up },
        RemoteInput::Scroll { dx: 0.0, dy: -3.0 },
        RemoteInput::Text { text: "Hello G7 Link 🐝".into() },
        RemoteInput::Key { key: remote_keys::ENTER.into(), mods: vec![] },
        RemoteInput::Key { key: "c".into(), mods: vec![KeyMod::Ctrl] },
        RemoteInput::Key { key: remote_keys::COPY.into(), mods: vec![] },
        RemoteInput::Slide { action: SlideAction::Next },
        RemoteInput::Slide { action: SlideAction::Previous },
        RemoteInput::Slide { action: SlideAction::Black },
    ];
    for ev in &events {
        with_timeout("remote_input", phone.node.remote_input(pc_id, ev.clone())).await.unwrap();
    }
    with_timeout("laser off", phone.node.remote_laser(pc_id, false, 0.0, 0.0)).await.unwrap();

    // Scrolls are injected by the PC's motion worker, on its own thread, so
    // they may land just after the answer.
    let deadline = tokio::time::Instant::now() + WAIT;
    let recorded = loop {
        let recorded = pc.platform.remote_inputs.lock().unwrap().clone();
        if events.iter().all(|ev| recorded.contains(ev)) || tokio::time::Instant::now() >= deadline {
            break recorded;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    for ev in &events {
        assert!(recorded.contains(ev), "missing {ev:?} in {recorded:?}");
    }
    assert!(recorded.contains(&RemoteInput::Laser { on: false, x: 0.0, y: 0.0 }));

    // Voice typing rewrites what it typed: the phone sends a backspace for each
    // character it replaces, then the new text, each as soon as the last is
    // answered. None of it may be refused (GitHub #52).
    pc.platform.remote_inputs.lock().unwrap().clear();
    let backspace = RemoteInput::Key { key: remote_keys::BACKSPACE.into(), mods: vec![] };
    let rewrite = RemoteInput::Text { text: "नमस्ते, how are you doing today".into() };
    for _ in 0..80 {
        with_timeout("backspace", phone.node.remote_input(pc_id, backspace.clone())).await.unwrap();
    }
    with_timeout("rewritten text", phone.node.remote_input(pc_id, rewrite.clone())).await.unwrap();
    // Pointer and laser events from the first half can still land after the clear
    // (they go through the motion worker); only the keys and text are checked here.
    let recorded: Vec<RemoteInput> = pc
        .platform
        .remote_inputs
        .lock()
        .unwrap()
        .iter()
        .filter(|e| {
            !matches!(e, RemoteInput::Laser { .. } | RemoteInput::Move { .. } | RemoteInput::Scroll { .. })
        })
        .cloned()
        .collect();
    let mut expected = vec![backspace; 80];
    expected.push(rewrite);
    assert_eq!(recorded, expected, "every backspace and the text arrive, in order");

    // Invalid inputs are rejected.
    assert!(
        phone
            .node
            .remote_input(pc_id, RemoteInput::Key { key: "unknown_key".into(), mods: vec![] })
            .await
            .is_err()
    );
    assert!(phone.node.remote_move(pc_id, 99999.0, 0.0).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watching_phone_hears_the_pcs_text_field_and_edits_it() {
    use g7link_core::{
        INPUT_APP_ICON, INPUT_INJECT, INPUT_TEXT_MIRROR, RemoteInput, RemoteTextState, TextFieldKind,
    };

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // A PC without the mirror: the phone can't watch.
    pc.node.update_power(PowerLevel::NotApplicable, vec![INPUT_INJECT.into()]).await;
    wait_for(&mut phone, "input.remote available", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == pc_id && m.state("input.remote") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    assert!(!phone.node.remote_mirrors_text(&pc_id));
    assert!(matches!(phone.node.remote_text_watch(pc_id, true).await, Err(Error::Unsupported)));
    let icon_key = "0123456789abcdef".to_owned();
    assert!(matches!(phone.node.remote_app_icon(pc_id, icon_key.clone()).await, Err(Error::Unsupported)));

    pc.node
        .update_power(
            PowerLevel::NotApplicable,
            vec![INPUT_INJECT.into(), INPUT_TEXT_MIRROR.into(), INPUT_APP_ICON.into()],
        )
        .await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !phone.node.remote_mirrors_text(&pc_id) {
        assert!(tokio::time::Instant::now() < deadline, "the phone learns the PC mirrors text");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Remote input is off on the PC: the watch isn't heard.
    phone.node.remote_text_watch(pc_id, true).await.unwrap();
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    phone.node.remote_text_watch(pc_id, true).await.unwrap();
    wait_for(&mut pc, "the phone watches", |e| match e {
        NodeEvent::TextWatch { device, on: true } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    let state = RemoteTextState {
        focus: 4,
        field: 77,
        epoch: 0,
        rev: 1,
        applied: 0,
        kind: TextFieldKind::Mirror,
        app: Some("Firefox".into()),
        label: Some("Search".into()),
        window: false,
        multiline: false,
        start: 0,
        before: "hello".into(),
        after: String::new(),
        anchor: None,
        more_before: false,
        more_after: false,
        icon: Some(icon_key.clone()),
    };
    pc.node.remote_text_state(phone_id, &state).await.unwrap();
    let heard = wait_for(&mut phone, "the PC's field", |e| match e {
        NodeEvent::PcTextState { device, state } if *device == pc_id => Some(state.clone()),
        _ => None,
    })
    .await;
    assert_eq!(heard, state);

    // The icon the state names: not kept yet, then kept and fetched.
    assert!(phone.node.remote_app_icon(pc_id, icon_key.clone()).await.is_err());
    let png = b"\x89PNG\r\n\x1a\nicon".to_vec();
    assert!(pc.node.keep_app_icon("not a key".into(), png.clone()).is_err());
    assert!(pc.node.keep_app_icon(icon_key.clone(), b"GIF89a".to_vec()).is_err());
    pc.node.keep_app_icon(icon_key.clone(), png.clone()).unwrap();
    assert_eq!(phone.node.remote_app_icon(pc_id, icon_key.clone()).await.unwrap(), png);
    assert!(matches!(phone.node.remote_app_icon(pc_id, "../etc".into()).await, Err(Error::Protocol(_))));

    let edit = RemoteInput::Edit {
        focus: 4,
        seq: 1,
        range: Some((0, 5)),
        moves: 0,
        backspaces: 0,
        text: "hi".into(),
    };
    phone.node.remote_input(pc_id, edit.clone()).await.unwrap();
    assert!(pc.platform.remote_inputs.lock().unwrap().contains(&edit));

    phone.node.remote_text_watch(pc_id, false).await.unwrap();
    wait_for(&mut pc, "the phone stops watching", |e| match e {
        NodeEvent::TextWatch { device, on: false } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn smooth_scroll_reaches_the_pc_in_fractions_of_a_click() {
    use g7link_core::{INPUT_INJECT, RemoteInput};

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    pc.node.update_power(PowerLevel::NotApplicable, vec!["media.control".into(), INPUT_INJECT.into()]).await;
    wait_for(&mut phone, "input.remote available on phone", |e| match e {
        NodeEvent::Capabilities(m)
            if m.device == pc_id && m.state("input.remote") == Some(FeatureState::Available) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    with_timeout("remote_check allowed", phone.node.remote_check(pc_id)).await.unwrap();

    // A two-finger scroll sends a little each frame, up, down and sideways.
    let steps = [(0.0, 0.125), (0.0, -0.75), (0.25, 0.0), (-1.5, 2.5)];
    for (dx, dy) in steps {
        with_timeout("scroll", phone.node.remote_scroll_fast(pc_id, dx, dy)).await.unwrap();
    }
    // The PC adds up scrolls that arrive together (remote.rs `coalesce`), so what
    // reaches it is the same total in fractions of a click, maybe in fewer events.
    // These steps are exact binary fractions, so any grouping adds up exactly.
    let want = steps.iter().fold((0.0f32, 0.0f32), |(x, y), &(dx, dy)| (x + dx, y + dy));
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let recorded = pc.platform.remote_inputs.lock().unwrap().clone();
        let total = recorded.iter().fold((0.0f32, 0.0f32), |(x, y), event| match event {
            RemoteInput::Scroll { dx, dy } => (x + dx, y + dy),
            _ => (x, y),
        });
        if total == want {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for scrolls: {recorded:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(want, (-1.25, 1.875), "the steps themselves are fractions of a click");

    // More than the protocol allows in one event never leaves the phone.
    assert!(phone.node.remote_scroll_fast(pc_id, 0.0, 500.0).await.is_err());
}
