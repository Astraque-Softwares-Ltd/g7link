// SPDX-License-Identifier: MPL-2.0
use std::{sync::Arc, time::Duration};

use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::harness::{WAIT, device, device_with, pair_qr, wait_for, with_timeout};

/// The phone's sound on its own (#94): the PC asks for the sound alone, the
/// phone gets that request, and its sound stream plays without any video. A
/// phone that doesn't offer it is never asked to share its screen instead.
#[tokio::test(flavor = "multi_thread")]
async fn the_phone_sound_plays_on_the_pc_without_its_screen() {
    use g7link_core::{MirrorSend, PacketKind};
    let sound_only = g7link_core::MirrorStart {
        max_size: 0,
        fps: 0,
        bitrate: 0,
        audio: true,
        session: 0,
        app: None,
        stay_awake: false,
        screen_off: false,
        watch: None,
        sound_only: true,
        apps_only: false,
        agent: None,
    };

    // An older phone: no mirror.sound, so the request is refused, not
    // turned into screen sharing.
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::MIRROR_LISTEN]).await;
    let mut old_phone = device_with(
        "Old phone",
        DeviceKind::Phone,
        &[g7link_core::MIRROR_CAPTURE, g7link_core::MIRROR_AUDIO_PLAYBACK],
    )
    .await;
    pair_qr(&mut pc, &mut old_phone).await;
    let refused = with_timeout(
        "start on an old phone",
        pc.node.mirror_start(old_phone.node.device_id(), sound_only.clone()),
    )
    .await;
    assert!(matches!(refused, Err(Error::Unsupported)), "{refused:?}");
    assert!(old_phone.platform.mirror_asks.lock().unwrap().is_empty(), "the old phone was never asked");

    let mut phone = device_with(
        "Pixel",
        DeviceKind::Phone,
        &[g7link_core::MIRROR_CAPTURE, g7link_core::MIRROR_AUDIO_PLAYBACK, g7link_core::MIRROR_SOUND],
    )
    .await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let for_apps = g7link_core::MirrorStart { apps_only: true, ..sound_only.clone() };
    with_timeout("start for app windows", pc.node.mirror_start(phone_id, for_apps)).await.unwrap();
    with_timeout("start", pc.node.mirror_start(phone_id, sound_only)).await.unwrap();
    assert_eq!(
        *phone.platform.mirror_asks.lock().unwrap(),
        ["start 0 with sound, the app windows' sound only", "start 0 with sound, sound only"],
        "the phone hears which sound is wanted"
    );

    // The phone sends only its sound.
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
    let screen = pc.platform.screen.clone();
    let deadline = tokio::time::Instant::now() + WAIT;
    while screen.got.lock().unwrap().len() < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        *screen.got.lock().unwrap(),
        ["sound 48000 Hz x2", "sound 10000 1920"],
        "sound, and no picture"
    );

    // Turning it off: the phone hears it, and the sound stream ends.
    pc.node.mirror_stop(phone_id, 0).await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !phone.platform.mirror_asks.lock().unwrap().iter().any(|a| a == "stop 0")
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(phone.platform.mirror_asks.lock().unwrap().iter().any(|a| a == "stop 0"));
    let deadline = tokio::time::Instant::now() + WAIT;
    while !screen.got.lock().unwrap().iter().any(|g| g == "sound ended")
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(screen.got.lock().unwrap().iter().any(|g| g == "sound ended"));
}

#[tokio::test(flavor = "multi_thread")]
async fn pc_audio_reaches_the_phone_over_both_paths() {
    use g7link_core::{DECK_ACTIONS, PC_AUDIO};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[DECK_ACTIONS, PC_AUDIO]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    // "Phone speaker" can be turned on from either device, so the phone plays whatever its
    // paired PC streams: small frames go as datagrams, larger ones on a stream.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut heard = 0;
    while heard == 0 && tokio::time::Instant::now() < deadline {
        let _ = pc.node.send_pc_audio_pcm(&phone_id, 48_000, 2, vec![1u8; 480]).await;
        let _ = pc.node.send_pc_audio_pcm(&phone_id, 48_000, 2, vec![2u8; 4000]).await;
        while let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(40), phone.events.recv()).await {
            if matches!(ev, NodeEvent::PcAudioFrame { .. }) {
                heard += 1;
            }
        }
    }
    assert!(heard > 0, "the phone never surfaced the PC's audio");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lagging_event_subscriber_doesnt_keep_sound_piling_up() {
    use g7link_core::{DECK_ACTIONS, PC_AUDIO};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[DECK_ACTIONS, PC_AUDIO]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    // `phone.events` isn't read from here on. Sound comes in pieces of at most
    // 960 bytes (`docs/protocol/v1.md` §5), so the event ring holds at most its
    // 2048 events of it, under 2 MiB: a subscriber that lags loses the oldest
    // instead of keeping sound piling up. A second subscriber keeps up.
    let mut listener = phone.node.events();
    const FRAME: usize = 64 * 1024;
    const SENT: usize = 64;
    let mut heard = 0;
    for sent in 1..=SENT {
        pc.node.send_pc_audio_pcm(&phone_id, 48_000, 2, vec![0; FRAME]).await.unwrap();
        while heard < sent * FRAME {
            match tokio::time::timeout(Duration::from_millis(500), listener.recv()).await {
                Ok(Ok(NodeEvent::PcAudioFrame { pcm, .. })) => heard += pcm.len(),
                Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
                _ => break,
            }
        }
    }
    assert!(heard > SENT * FRAME / 2, "the phone surfaced {heard} bytes of the PC's audio");
    assert!(
        matches!(phone.events.try_recv(), Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))),
        "the subscriber that didn't read lost the oldest sound rather than holding all of it"
    );

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_streams_its_microphone_when_its_user_agrees() {
    use g7link_core::{MIC_LISTEN, MIC_STREAM, MirrorAudioConfig, MirrorSend, PacketKind};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MIC_LISTEN]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MIC_STREAM]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // The PC asks; the phone asks its user (the platform), nothing streams yet.
    with_timeout("mic_start", pc.node.mic_start(phone_id)).await.unwrap();
    assert_eq!(*phone.platform.mic_asks.lock().unwrap(), ["start"]);

    // The user agreed: the phone streams 48 kHz mono.
    let stream = Arc::new(with_timeout("mic_open", phone.node.mic_open(pc_id)).await.unwrap());
    let config = MirrorAudioConfig { codec: g7link_core::MIRROR_PCM.into(), rate: 48_000, channels: 1 };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, config.to_cbor()),
            sender.send(PacketKind::Frame, 10_000, vec![0u8; 960]),
            sender.send(PacketKind::Frame, 20_000, vec![1u8; 960]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");
    wait_for(&mut pc, "mic on", |e| matches!(e, NodeEvent::Mic { on: true, .. }).then_some(())).await;
    let deadline = std::time::Instant::now() + WAIT;
    while pc.platform.mic.got.lock().unwrap().len() < 3 {
        assert!(std::time::Instant::now() < deadline, "{:?}", pc.platform.mic.got.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(pc.platform.mic.got.lock().unwrap()[..3], ["config 48000 Hz x1", "audio 960", "audio 960"]);

    // The PC stops listening: the phone is told to stop recording.
    pc.node.mic_stop(phone_id).await;
    wait_for(&mut pc, "mic off", |e| matches!(e, NodeEvent::Mic { on: false, .. }).then_some(())).await;
    let deadline = std::time::Instant::now() + WAIT;
    while !phone.platform.mic_asks.lock().unwrap().contains(&"stop".to_owned()) {
        assert!(std::time::Instant::now() < deadline, "the phone wasn't told to stop");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // With the microphone off for the PC on the phone, the PC's ask is refused.
    phone.node.set_device_toggle(pc_id, "mic", false).unwrap();
    let denied = pc.node.mic_start(phone_id).await;
    assert!(matches!(denied, Err(Error::Denied)), "{denied:?}");
    assert_eq!(phone.platform.mic_asks.lock().unwrap().iter().filter(|a| *a == "start").count(), 1);

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_can_start_its_microphone_for_a_pc_itself() {
    use g7link_core::{MIC_LISTEN, MIC_STREAM, MirrorAudioConfig, MirrorSend, PacketKind};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MIC_LISTEN]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MIC_STREAM]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Started on the phone, as the webcam can be: the PC never asked.
    let stream = Arc::new(with_timeout("mic_open", phone.node.mic_open(pc_id)).await.unwrap());
    let config = MirrorAudioConfig { codec: g7link_core::MIRROR_PCM.into(), rate: 48_000, channels: 1 };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || sender.send(PacketKind::Config, 0, config.to_cbor()))
        .await
        .unwrap();
    assert_eq!(sent, MirrorSend::Queued);
    let device = wait_for(&mut pc, "mic on", |e| match e {
        NodeEvent::Mic { device, on: true } => Some(*device),
        _ => None,
    })
    .await;
    assert_eq!(device, phone_id);
    assert!(phone.platform.mic_asks.lock().unwrap().is_empty(), "nobody was asked");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_hears_when_the_phone_declines_its_microphone_request() {
    use g7link_core::{MIC_LISTEN, MIC_STREAM};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[MIC_LISTEN]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MIC_STREAM]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    with_timeout("mic_start", pc.node.mic_start(phone_id)).await.unwrap();
    // The user taps Not now: no sound ever came, and the PC stops waiting.
    phone.node.mic_stop(pc_id).await;
    let device = wait_for(&mut pc, "mic off", |e| match e {
        NodeEvent::Mic { device, on: false } => Some(*device),
        _ => None,
    })
    .await;
    assert_eq!(device, phone_id);

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_without_mic_listen_refuses_a_phones_microphone() {
    use g7link_core::{MIC_STREAM, MirrorAudioConfig, PacketKind};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[]).await;
    let mut phone = device_with("Pixel", DeviceKind::Phone, &[MIC_STREAM]).await;
    pair_qr(&mut pc, &mut phone).await;
    let stream = Arc::new(with_timeout("mic_open", phone.node.mic_open(pc.node.device_id())).await.unwrap());
    let config = MirrorAudioConfig { codec: g7link_core::MIRROR_PCM.into(), rate: 48_000, channels: 1 };
    let sender = stream.clone();
    tokio::task::spawn_blocking(move || sender.send(PacketKind::Config, 0, config.to_cbor())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(pc.platform.mic.got.lock().unwrap().is_empty());
    pc.node.shutdown().await;
    phone.node.shutdown().await;
}
