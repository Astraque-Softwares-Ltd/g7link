// SPDX-License-Identifier: MPL-2.0
use std::{sync::Arc, time::Duration};

use g7link_core::{DeviceKind, Error, LinkState, NodeEvent, PowerLevel};

use crate::harness::{TestDevice, WAIT, device_with, pair_qr, start_in, wait_for, with_timeout};

/// A phone that refuses the PC's taps (Xiaomi without USB debugging (Security
/// settings)) says so, and the PC hears which window it's about.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_refuses_taps_tells_the_pc() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_VIEW]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_CAPTURE]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    with_timeout("notice", phone.node.mirror_notice(pc_id, 2, g7link_core::MIRROR_NOTICE_INPUT_BLOCKED))
        .await
        .unwrap();
    let (device, session, code) = wait_for(&mut pc, "the notice", |e| match e {
        NodeEvent::MirrorNotice { device, session, code } => Some((*device, *session, code.clone())),
        _ => None,
    })
    .await;
    assert_eq!((device, session, code.as_str()), (phone_id, 2, g7link_core::MIRROR_NOTICE_INPUT_BLOCKED));
}

/// Each packet is reported back to the sender, and well past what a device
/// from before reports reads (64 bytes): the stream carries on.
#[tokio::test(flavor = "multi_thread")]
async fn a_video_stream_outlasts_its_reports() {
    use g7link_core::{MirrorSend, PacketKind};

    let pc_offers = [g7link_core::MIRROR_VIEW];
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &pc_offers).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_CAPTURE]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let options = g7link_core::MirrorStart {
        max_size: 1280,
        fps: 30,
        bitrate: 4_000_000,
        audio: false,
        session: 0,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: false,
        apps_only: false,
        agent: None,
    };
    with_timeout("start", pc.node.mirror_start(phone_id, options)).await.unwrap();
    let stream = Arc::new(with_timeout("open", phone.node.mirror_open(pc_id)).await.unwrap());
    let config = g7link_core::MirrorConfig { codec: "h264".into(), width: 1280, height: 720, session: 0 };
    let sender = stream.clone();
    tokio::task::spawn_blocking(move || {
        assert_eq!(sender.send(PacketKind::Config, 0, config.to_cbor()), MirrorSend::Queued);
        assert_eq!(sender.send(PacketKind::Keyframe, 0, vec![0; 2_000]), MirrorSend::Queued);
    })
    .await
    .unwrap();
    wait_for(&mut pc, "showing", |e| matches!(e, NodeEvent::Mirroring { on: true, .. }).then_some(())).await;

    let screen = pc.platform.screen.clone();
    let packets = 300u64;
    let sender = stream.clone();
    tokio::task::spawn_blocking(move || {
        for time in 1..=packets {
            while sender.send(PacketKind::Frame, time, vec![0; 500]) != MirrorSend::Queued {
                assert!(!sender.is_closed(), "the stream ended at {time}");
                sender.send(PacketKind::Keyframe, time, vec![0; 500]);
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    })
    .await
    .unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    let last = format!("frame {packets} 500");
    while !screen.got.lock().unwrap().contains(&last) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(screen.got.lock().unwrap().contains(&last), "the last frame arrives");
    assert!(!stream.is_closed());
    assert_eq!(stream.link_measure(), None, "a clear link never makes it wait");
}

#[tokio::test(flavor = "multi_thread")]
async fn mirror_open_waits_for_a_connection_that_is_coming_back() {
    let pc_offers = [g7link_core::MIRROR_VIEW, g7link_core::MIRROR_LISTEN];
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &pc_offers).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_CAPTURE]).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();

    // The PC drops off right after asking for the screen.
    pc.node.shutdown().await;
    wait_for(&mut phone, "pc offline", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;

    // If it stays away, opening gives up after a while instead of hanging.
    let started = std::time::Instant::now();
    let gone = with_timeout("open while away", phone.node.mirror_open(pc_id)).await;
    assert!(matches!(gone, Err(Error::Offline)), "{:?}", gone.err());
    assert!(started.elapsed() >= Duration::from_secs(5), "waits for the PC first");

    // If it comes back meanwhile, the stream opens on the new connection.
    let TestDevice { node: old_pc, dir, .. } = pc;
    drop(old_pc);
    let (opened, _pc) =
        tokio::join!(with_timeout("open while reconnecting", phone.node.mirror_open(pc_id)), async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let pc = start_in(dir, "Desktop", DeviceKind::Desktop).await;
            let mut caps = vec!["media.control".to_owned()];
            caps.extend(pc_offers.iter().map(|c| (*c).to_owned()));
            pc.node.update_power(PowerLevel::NotApplicable, caps).await;
            pc
        });
    assert!(opened.is_ok(), "opens once the PC is back: {:?}", opened.err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_screen_streams_to_the_pc() {
    use g7link_core::{MirrorSend, PacketKind};
    let mut pc =
        device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_VIEW, g7link_core::MIRROR_LISTEN])
            .await;
    let mut phone = device_with(
        "Pixel",
        DeviceKind::Phone,
        &[g7link_core::MIRROR_CAPTURE, g7link_core::MIRROR_INPUT, g7link_core::MIRROR_AUDIO_PLAYBACK],
    )
    .await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let options = g7link_core::MirrorStart {
        max_size: 1920,
        fps: 60,
        bitrate: 8_000_000,
        audio: true,
        session: 0,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: false,
        apps_only: false,
        agent: None,
    };
    with_timeout("start", pc.node.mirror_start(phone_id, options)).await.unwrap();
    assert_eq!(*phone.platform.mirror_asks.lock().unwrap(), ["start 1920 with sound"]);

    // The user agreed: the phone streams.
    let stream = Arc::new(with_timeout("open", phone.node.mirror_open(pc_id)).await.unwrap());
    let config = g7link_core::MirrorConfig { codec: "h264".into(), width: 1080, height: 2400, session: 0 };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, config.to_cbor()),
            sender.send(PacketKind::Keyframe, 1, vec![0; 90_000]),
            sender.send(PacketKind::Frame, 16_667, vec![0; 4_000]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");
    wait_for(&mut pc, "showing", |e| matches!(e, NodeEvent::Mirroring { on: true, .. }).then_some(())).await;
    let screen = pc.platform.screen.clone();
    let deadline = tokio::time::Instant::now() + WAIT;
    while screen.got.lock().unwrap().len() < 3 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(*screen.got.lock().unwrap(), ["config 1080x2400", "key 1 90000", "frame 16667 4000"]);

    // And its sound, on a stream of its own.
    let sound = Arc::new(with_timeout("open sound", phone.node.mirror_open_audio(pc_id)).await.unwrap());
    let format =
        g7link_core::MirrorAudioConfig { codec: g7link_core::MIRROR_PCM.into(), rate: 48_000, channels: 2 };
    let sender = sound.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, format.to_cbor()),
            sender.send(PacketKind::Frame, 10_000, vec![0; 1_920]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");
    let deadline = tokio::time::Instant::now() + WAIT;
    while screen.got.lock().unwrap().len() < 5 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(screen.got.lock().unwrap()[3..], ["sound 48000 Hz x2", "sound 10000 1920"]);

    pc.node.mirror_keyframe(phone_id, 0).await;
    pc.node.mirror_power(phone_id, true, true).await.unwrap();
    // Muted on the PC, the sound goes back to the phone.
    pc.node.mirror_sound(phone_id, false).await.unwrap();
    // The PC's mouse on the phone's screen; nonsense never leaves the PC.
    use g7link_core::{MirrorInput, TouchAction};
    pc.node
        .mirror_input(phone_id, 0, MirrorInput::Touch { action: TouchAction::Down, x: 0.5, y: 0.25 })
        .await
        .unwrap();
    pc.node.mirror_input(phone_id, 0, MirrorInput::Key { key: "back".into() }).await.unwrap();
    pc.node.mirror_input(phone_id, 0, MirrorInput::Key { key: "lock".into() }).await.unwrap();
    assert!(pc.node.mirror_input(phone_id, 0, MirrorInput::Key { key: "power".into() }).await.is_err());
    // The PC stops watching: the phone hears it, and its stream closes.
    pc.node.mirror_stop(phone_id, 0).await;
    wait_for(&mut pc, "stopped", |e| matches!(e, NodeEvent::Mirroring { on: false, .. }).then_some(())).await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !screen.got.lock().unwrap().iter().any(|g| g == "sound ended")
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let got = screen.got.lock().unwrap().clone();
    assert!(got.iter().any(|g| g == "ended") && got.iter().any(|g| g == "sound ended"), "{got:?}");
    let deadline = tokio::time::Instant::now() + WAIT;
    while !stream.is_closed() && tokio::time::Instant::now() < deadline {
        let s = stream.clone();
        tokio::task::spawn_blocking(move || s.send(PacketKind::Frame, 0, vec![0])).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(stream.is_closed(), "the phone's stream closes");
    let deadline = tokio::time::Instant::now() + WAIT;
    while !sound.is_closed() && tokio::time::Instant::now() < deadline {
        let s = sound.clone();
        tokio::task::spawn_blocking(move || s.send(PacketKind::Frame, 0, vec![0])).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(sound.is_closed(), "and its sound stream");
    // The phone records the stop after the streams close; under load that can lag a little.
    let wanted = [
        "keyframe 0",
        "power awake=true off=true",
        "sound on=false",
        "Touch(Down) on 0",
        "Key(back) on 0",
        "Key(lock) on 0",
        "stop 0",
    ];
    let deadline = tokio::time::Instant::now() + WAIT;
    let asks = loop {
        let asks = phone.platform.mirror_asks.lock().unwrap().clone();
        let complete = wanted.iter().all(|w| asks.iter().any(|a| a == w));
        if complete || tokio::time::Instant::now() >= deadline {
            break asks;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    for wanted in wanted {
        assert!(asks.iter().any(|a| a == wanted), "{wanted}: {asks:?}");
    }
    let shown = pc.platform.mirror_asks.lock().unwrap().clone();
    assert_eq!(shown, ["sink 0", "sink 0"], "the screen and its sound");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_finds_and_uses_an_app() {
    use g7link_core::{AppAct, AppActError, MirrorAct};
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_VIEW]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_CAPTURE]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let find = |app: &str| MirrorAct { session: 0, act: AppAct::Find { app: app.into() } };

    let acted = pc.node.mirror_act(phone_id, find("habits")).await.unwrap();
    assert_eq!(acted.error, Some(AppActError::NotElevated));
    phone
        .node
        .update_power(
            PowerLevel::Elevated,
            vec![g7link_core::MIRROR_CAPTURE.into(), g7link_core::MIRROR_VIRTUAL_DISPLAY.into()],
        )
        .await;
    let acted = pc.node.mirror_act(phone_id, find("habits")).await.unwrap();
    assert_eq!(acted.app.map(|a| (a.pkg, a.label)), Some(("com.example.habits".into(), "Habits".into())));
    let acted = pc.node.mirror_act(phone_id, find("bank")).await.unwrap();
    assert_eq!((acted.error, acted.apps), (Some(AppActError::NoApp), vec!["Habits".to_owned()]));

    // A picture as big as they come arrives; a bigger one is left out.
    let acted = pc.node.mirror_act(phone_id, MirrorAct { session: 7, act: AppAct::Look }).await.unwrap();
    assert_eq!(acted.picture.map(|p| p.len()), Some(900 * 1024));
    assert_eq!(acted.elements.len(), 120);
    let first = &acted.elements[0];
    assert_eq!((first.text.chars().count(), first.x, first.y), (120, 0.0, 1.0));
    // The log needs no window: it says why the last one closed.
    let log = |app: &str| MirrorAct { session: 0, act: AppAct::Log { app: app.into() } };
    let acted = pc.node.mirror_act(phone_id, log("com.example.habits")).await.unwrap();
    let text = acted.log.unwrap();
    assert!(text.len() <= 64 * 1024 && text.ends_with("com.example.habits crashed"));
    assert!(matches!(pc.node.mirror_act(phone_id, log("habits")).await, Err(Error::Protocol(_))));
    let acted = pc.node.mirror_act(phone_id, MirrorAct { session: 7, act: AppAct::Back }).await.unwrap();
    assert_eq!((acted.picture, acted.error), (None, None));

    // Nothing that makes no sense leaves the PC, and a phone never asks a PC.
    let tap = |session: u32, x: f32| MirrorAct { session, act: AppAct::Tap { x, y: 0.5, long: false } };
    assert!(matches!(pc.node.mirror_act(phone_id, tap(0, 0.5)).await, Err(Error::Protocol(_))));
    assert!(matches!(pc.node.mirror_act(phone_id, tap(7, 1.5)).await, Err(Error::Protocol(_))));
    assert!(phone.node.mirror_act(pc_id, tap(7, 0.5)).await.is_err());

    phone.platform.phone_locked.store(true, std::sync::atomic::Ordering::SeqCst);
    let acted = pc.node.mirror_act(phone_id, tap(7, 0.5)).await.unwrap();
    assert_eq!(acted.error, Some(AppActError::Locked));
    let asks = phone.platform.mirror_asks.lock().unwrap().clone();
    assert_eq!(asks, ["act Find on 0", "act Find on 0", "act Look on 7", "act Log on 0", "act Back on 7"]);

    // Stop on the phone says which window it was.
    phone.node.mirror_notice(pc_id, 7, g7link_core::MIRROR_NOTICE_STOPPED).await.unwrap();
    let stopped = wait_for(&mut pc, "stopped", |e| match e {
        NodeEvent::MirrorNotice { session, code, .. } => Some((*session, code.clone())),
        _ => None,
    })
    .await;
    assert_eq!(stopped, (7, "stopped".to_owned()));

    // Off on the phone for this PC, or on the PC for this phone: nothing is
    // asked, and app windows the user opens themself still work.
    phone.platform.phone_locked.store(false, std::sync::atomic::Ordering::SeqCst);
    let window = |session: u32, agent: Option<g7link_core::MirrorAgent>| g7link_core::MirrorStart {
        max_size: 1080,
        fps: 60,
        bitrate: 8_000_000,
        audio: false,
        session,
        app: Some("com.example.habits".into()),
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: false,
        apps_only: false,
        agent,
    };
    let claude = || Some(g7link_core::MirrorAgent { name: "Claude".into(), thread: "t1".into() });
    pc.node.mirror_start(phone_id, window(8, claude())).await.unwrap();
    phone.node.set_device_toggle(pc_id, "agent_apps", false).unwrap();
    assert!(matches!(pc.node.mirror_act(phone_id, find("habits")).await, Err(Error::Denied)));
    assert!(matches!(pc.node.mirror_start(phone_id, window(9, claude())).await, Err(Error::Denied)));
    pc.node.mirror_start(phone_id, window(10, None)).await.unwrap();
    phone.node.set_device_toggle(pc_id, "agent_apps", true).unwrap();
    pc.node.set_device_toggle(phone_id, "agent_apps", false).unwrap();
    assert!(matches!(pc.node.mirror_act(phone_id, find("habits")).await, Err(Error::Denied)));
    let after = phone.platform.mirror_asks.lock().unwrap().clone();
    assert!(after[asks.len()..].iter().all(|a| !a.starts_with("act")), "{after:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn phone_apps_open_in_windows_of_their_own() {
    use g7link_core::{MirrorInput, MirrorSend, PacketKind};
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_VIEW]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_CAPTURE]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let app = |session: u32| g7link_core::MirrorStart {
        max_size: 1280,
        fps: 30,
        bitrate: 4_000_000,
        audio: false,
        session,
        app: Some("com.example.chat".into()),
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: false,
        apps_only: false,
        agent: None,
    };

    // Not Elevated yet: no apps, no app windows.
    assert!(pc.node.mirror_apps(phone_id).await.is_err());
    assert!(pc.node.mirror_start(phone_id, app(7)).await.is_err());
    phone
        .node
        .update_power(
            PowerLevel::Elevated,
            vec![g7link_core::MIRROR_CAPTURE.into(), g7link_core::MIRROR_VIRTUAL_DISPLAY.into()],
        )
        .await;
    let deadline = tokio::time::Instant::now() + WAIT;
    let apps = loop {
        match pc.node.mirror_apps(phone_id).await {
            Ok(apps) => break apps,
            Err(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await
            }
            Err(e) => panic!("no apps: {e}"),
        }
    };
    let listed: Vec<_> = apps.iter().map(|a| (a.label.as_str(), a.icon.is_some())).collect();
    assert_eq!(listed, [("Chat", true), ("Maps", false), ("notes", true)], "by name; big icons left out");

    // Nothing opens while the phone is locked, and the PC hears why.
    phone.platform.phone_locked.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(matches!(pc.node.mirror_start(phone_id, app(7)).await, Err(Error::Declined)));
    phone.platform.phone_locked.store(false, std::sync::atomic::Ordering::SeqCst);

    // An app window is a session of its own; the screen's (0) can't have an app.
    assert!(pc.node.mirror_start(phone_id, app(0)).await.is_err());
    with_timeout("start", pc.node.mirror_start(phone_id, app(7))).await.unwrap();
    let stream = Arc::new(with_timeout("open", phone.node.mirror_open(pc_id)).await.unwrap());
    let config = g7link_core::MirrorConfig { codec: "h264".into(), width: 720, height: 1280, session: 7 };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, config.to_cbor()),
            sender.send(PacketKind::Keyframe, 1, vec![0; 10]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");
    let session = wait_for(&mut pc, "showing", |e| match e {
        NodeEvent::Mirroring { session, on: true, .. } => Some(*session),
        _ => None,
    })
    .await;
    assert_eq!(session, 7);
    assert!(matches!(pc.node.mirror_resize(phone_id, 0, 800, 600).await, Err(Error::Protocol(_))));
    assert!(matches!(pc.node.mirror_resize(phone_id, 7, 10, 600).await, Err(Error::Protocol(_))));
    pc.node.mirror_resize(phone_id, 7, 1024, 768).await.unwrap();
    pc.node.mirror_input(phone_id, 7, MirrorInput::Key { key: "back".into() }).await.unwrap();
    pc.node.mirror_keyframe(phone_id, 7).await;
    pc.node.mirror_stop(phone_id, 7).await;
    let ended = wait_for(&mut pc, "stopped", |e| match e {
        NodeEvent::Mirroring { session, on: false, .. } => Some(*session),
        _ => None,
    })
    .await;
    assert_eq!(ended, 7);
    // The phone handles some of these off the control stream, so give it a
    // moment to get to all of them.
    for wanted in
        ["start 1280 com.example.chat as 7", "resize 7 1024x768", "Key(back) on 7", "keyframe 7", "stop 7"]
    {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !phone.platform.mirror_asks.lock().unwrap().iter().any(|a| a == wanted) {
            let asks = phone.platform.mirror_asks.lock().unwrap().clone();
            assert!(std::time::Instant::now() < deadline, "{wanted}: {asks:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    assert_eq!(*pc.platform.mirror_asks.lock().unwrap(), ["sink 7"]);

    // The app closes on the phone: its window's stream ends at once, even
    // with no more pictures to send.
    with_timeout("start again", pc.node.mirror_start(phone_id, app(8))).await.unwrap();
    let stream = Arc::new(with_timeout("open again", phone.node.mirror_open(pc_id)).await.unwrap());
    let config = g7link_core::MirrorConfig { codec: "h264".into(), width: 720, height: 1280, session: 8 };
    let sender = stream.clone();
    tokio::task::spawn_blocking(move || sender.send(PacketKind::Config, 0, config.to_cbor())).await.unwrap();
    wait_for(&mut pc, "showing 8", |e| {
        matches!(e, NodeEvent::Mirroring { session: 8, on: true, .. }).then_some(())
    })
    .await;
    stream.close();
    wait_for(&mut pc, "ended 8", |e| {
        matches!(e, NodeEvent::Mirroring { session: 8, on: false, .. }).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn screen_mirroring_prefers_hevc_only_when_the_receiver_advertises_it() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_HEVC]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[]).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();

    assert_eq!(phone.node.mirror_codecs(pc_id).unwrap(), ["h265", "h264"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn screen_mirroring_uses_h264_for_receivers_without_hevc_support() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[]).await;
    pair_qr(&mut pc, &mut phone).await;

    assert_eq!(phone.node.mirror_codecs(pc.node.device_id()).unwrap(), ["h264"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn reverse_mirror_requires_pc_consent_and_remote_input_toggle() {
    use g7link_core::{
        MIRROR_CAPTURE, MIRROR_INPUT, MIRROR_SCREEN, MirrorConfig, MirrorInput, MirrorSend, MirrorStart,
        PC_MIRROR_TOGGLE, PacketKind, TouchAction,
    };
    use std::sync::atomic::Ordering;

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MIRROR_CAPTURE, MIRROR_INPUT]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[g7link_core::MIRROR_VIEW]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let options = MirrorStart {
        max_size: 1280,
        fps: 30,
        bitrate: 4_000_000,
        audio: false,
        session: MIRROR_SCREEN,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: false,
        apps_only: false,
        agent: None,
    };

    // (a) A paired phone calling `mirror_start` against a PC is denied by default
    // (`pc_mirror` is false by default), and emits `NodeEvent::PcMirrorRequested` on the PC.
    let denied_default = phone.node.mirror_start(pc_id, options.clone()).await;
    assert!(
        matches!(denied_default, Err(Error::Denied)),
        "expected Denied by default, got {denied_default:?}"
    );
    let prompt_opts = wait_for(&mut pc, "pc mirror consent prompt event", |e| match e {
        NodeEvent::PcMirrorRequested { device, options } if *device == phone_id => Some(options.clone()),
        _ => None,
    })
    .await;
    assert_eq!(prompt_opts.max_size, 1280);
    assert!(pc.platform.mirror_asks.lock().unwrap().is_empty());

    // Opening a PC mirror stream from the PC while `pc_mirror` is off is also denied.
    assert!(matches!(pc.node.mirror_open(phone_id).await, Err(Error::Denied)));

    // (b) Even after enabling `pc_mirror` on the PC, if the platform consent hook
    // (`Platform::mirror_requested`) rejects, `mirror_start` is denied.
    pc.node.set_device_toggle(phone_id, PC_MIRROR_TOGGLE, true).unwrap();
    pc.platform.mirror_reject.store(true, Ordering::SeqCst);
    let declined = phone.node.mirror_start(pc_id, options.clone()).await;
    assert!(
        matches!(declined, Err(Error::Denied)),
        "expected Denied when consent hook rejects, got {declined:?}"
    );
    assert!(pc.platform.mirror_asks.lock().unwrap().is_empty());

    // Once both `pc_mirror` is enabled on the PC AND the platform consent hook approves,
    // `mirror_start` succeeds and the PC streams frames to the phone.
    pc.platform.mirror_reject.store(false, Ordering::SeqCst);
    with_timeout("mirror_start after toggle + consent", phone.node.mirror_start(pc_id, options.clone()))
        .await
        .unwrap();
    assert_eq!(*pc.platform.mirror_asks.lock().unwrap(), ["start 1280"]);

    let stream = Arc::new(with_timeout("pc mirror_open", pc.node.mirror_open(phone_id)).await.unwrap());
    let cfg = MirrorConfig { codec: "h264".into(), width: 1280, height: 720, session: MIRROR_SCREEN };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, cfg.to_cbor()),
            sender.send(PacketKind::Keyframe, 100, vec![9u8; 4096]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");
    wait_for(&mut phone, "phone mirroring on", |e| {
        matches!(e, NodeEvent::Mirroring { on: true, .. }).then_some(())
    })
    .await;

    // (c) `remote_input` is the PC's to decide: the phone has no such switch of its
    // own, so with it off on the PC the input is refused there and the PC asks.
    let touch = MirrorInput::Touch { action: TouchAction::Down, x: 0.5, y: 0.5 };
    phone.node.mirror_input(pc_id, MIRROR_SCREEN, touch.clone()).await.unwrap();
    wait_for(&mut pc, "pc remote input prompt event", |e| match e {
        NodeEvent::RemoteInputRequested { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(
        *pc.platform.mirror_asks.lock().unwrap(),
        ["start 1280"],
        "PC must refuse to inject mirror_input while remote_input is off on PC"
    );

    // Once the PC also enables `remote_input`, `mirror_input` succeeds.
    pc.node.set_device_toggle(phone_id, "remote_input", true).unwrap();
    with_timeout("mirror_input with remote_input on", phone.node.mirror_input(pc_id, MIRROR_SCREEN, touch))
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while pc.platform.mirror_asks.lock().unwrap().len() < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(pc.platform.mirror_asks.lock().unwrap().len(), 2);

    phone.node.mirror_stop(pc_id, MIRROR_SCREEN).await;
    pc.node.shutdown().await;
    phone.node.shutdown().await;
}
