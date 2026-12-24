// SPDX-License-Identifier: MPL-2.0
use std::{net::SocketAddr, sync::Arc, time::Duration};

use g7link_core::{
    DeviceKind, Error, LinkState, Node, NodeConfig, NodeEvent, PairingEvent, PairingFailure,
    PlainKeyProtector,
};
use tempfile::TempDir;

use crate::files::{outgoing, saved, wait_transfer};
use crate::harness::{
    TestDevice, WAIT, device, info, init_logging, pair_qr, start_in, wait_for, wait_online, with_timeout,
};
use crate::platform::RecordingPlatform;

pub(crate) async fn start_usb_device(
    name: &'static str,
    kind: DeviceKind,
    usb_port: Option<u16>,
    offers: &[&str],
) -> TestDevice {
    start_usb_device_in(tempfile::tempdir().unwrap(), name, kind, usb_port, offers).await
}

pub(crate) async fn start_usb_device_in(
    dir: TempDir,
    name: &'static str,
    kind: DeviceKind,
    usb_port: Option<u16>,
    offers: &[&str],
) -> TestDevice {
    init_logging();
    let mut config = NodeConfig::new(dir.path(), info(name, kind), "0.0.1-test");
    config.lan_discovery = false;
    config.away_mode = false;
    config.usb_port = usb_port;
    config.adb_server = None;
    config.key_protector = Some(Arc::new(PlainKeyProtector));
    let mut caps = vec!["media.control".to_owned()];
    caps.extend(offers.iter().map(|c| (*c).to_owned()));
    config.capabilities = caps;
    let platform = Arc::new(RecordingPlatform::default());
    let node = Node::start(config, platform.clone()).await.expect("usb test node starts");
    let events = node.events();
    TestDevice { node, events, platform, dir, name }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_profiles_on_one_phone_each_get_their_own_usb_port() {
    // Android profiles (personal, work, a cloned app) share one loopback: both apps ask
    // for the same port, and the second takes the next one rather than a random port the
    // PC never tries. Each port then reaches its own profile.
    // Other tests take ports all the time, so a range that looked free can be gone
    // by the time the devices start: then try another one.
    let (base, personal, work) = 'range: loop {
        let base = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let Some(last) = base.checked_add(g7link_core::USB_PORT_COUNT) else { continue };
        if !(base..=last).all(|p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok()) {
            continue;
        }
        let personal = start_usb_device("Pixel", DeviceKind::Phone, Some(base), &[]).await;
        let work = start_usb_device("Pixel (Work)", DeviceKind::Phone, Some(base), &[]).await;
        if personal.node.usb_port().is_some() && work.node.usb_port().is_some() {
            break 'range (base, personal, work);
        }
        personal.node.shutdown().await;
        work.node.shutdown().await;
    };
    let pc = start_usb_device("Desktop", DeviceKind::Desktop, None, &[]).await;

    // Other tests run alongside and take ports too, so which ones are free can vary; what
    // matters is that both stay in the range the PC tries, and apart.
    let range = base..base + g7link_core::USB_PORT_COUNT;
    let personal_port = personal.node.usb_port().expect("personal profile listens");
    let work_port = work.node.usb_port().expect("work profile listens");
    assert!(
        range.contains(&personal_port) && range.contains(&work_port),
        "{personal_port}, {work_port} in {range:?}"
    );
    assert_ne!(personal_port, work_port);

    let at = |port: u16| -> SocketAddr { ("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), port).into() };
    let reached =
        pc.node.connect_usb_tunnel(at(personal_port)).await.expect("tunnel to the personal profile");
    assert_eq!(reached, personal.node.device_id());
    let reached = pc.node.connect_usb_tunnel(at(work_port)).await.expect("tunnel to the work profile");
    assert_eq!(reached, work.node.device_id());

    pc.node.shutdown().await;
    work.node.shutdown().await;
    personal.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usb_auto_pair_requires_consent_on_both_sides_and_connects_over_usb() {
    use g7link_core::ConnectionPath;

    let mut phone = start_usb_device("Pixel USB", DeviceKind::Phone, Some(0), &[]).await;
    let mut pc = start_usb_device("Desktop USB", DeviceKind::Desktop, None, &[]).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let usb_port = phone.node.usb_port().expect("phone bound ephemeral USB TCP listener");
    let tunnel_addr: SocketAddr = ("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), usb_port).into();

    // The phone shows "Pair with PC".
    phone.node.set_discovery_fast(true);
    pc.node.connect_usb_tunnel(tunnel_addr).await.expect("connect USB tunnel");

    // 1. Both PC and Phone emit NodeEvent::Discovered for each other.
    let mut pc_saw_discovered = false;
    let mut pc_code: Option<String> = None;
    while !pc_saw_discovered || pc_code.is_none() {
        let ev = wait_for(&mut pc, "pc discovered + sas code", |e| Some(e.clone())).await;
        match ev {
            NodeEvent::Discovered(d) if d.id == phone_id => pc_saw_discovered = true,
            NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if peer == phone_id => {
                pc_code = Some(code);
            }
            _ => {}
        }
    }

    let mut phone_saw_discovered = false;
    let mut phone_code: Option<String> = None;
    while !phone_saw_discovered || phone_code.is_none() {
        let ev = wait_for(&mut phone, "phone discovered + sas code", |e| Some(e.clone())).await;
        match ev {
            NodeEvent::Discovered(d) if d.id == pc_id => phone_saw_discovered = true,
            NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if peer == pc_id => {
                phone_code = Some(code);
            }
            _ => {}
        }
    }

    // 2. Both emitted matching 6-digit SAS codes without calling pairing_start_qr or pairing_start_nearby.
    let code_a = pc_code.unwrap();
    let code_b = phone_code.unwrap();
    assert_eq!(code_a.len(), 6);
    assert_eq!(code_a, code_b);

    // 3. Before user confirmation on both sides, neither device is paired.
    assert!(pc.node.paired_devices().unwrap().is_empty());
    assert!(phone.node.paired_devices().unwrap().is_empty());

    // 4. Declining on one side aborts pairing and keeps paired_devices() empty on both sides.
    phone.node.pairing_confirm(false).unwrap();
    let phone_fail = wait_for(&mut phone, "phone pairing declined", |e| match e {
        NodeEvent::Pairing(PairingEvent::Failed(r)) => Some(r.clone()),
        _ => None,
    })
    .await;
    let pc_fail = wait_for(&mut pc, "pc pairing rejected", |e| match e {
        NodeEvent::Pairing(PairingEvent::Failed(r)) => Some(r.clone()),
        _ => None,
    })
    .await;
    assert_eq!(phone_fail, PairingFailure::Declined);
    assert_eq!(pc_fail, PairingFailure::Rejected);
    assert!(pc.node.paired_devices().unwrap().is_empty());
    assert!(phone.node.paired_devices().unwrap().is_empty());

    // 5. Re-triggering over USB (via refresh) starts a fresh SAS prompt; confirming on both sides pairs
    //    and connects with ConnectionPath::Usb.
    pc.node.refresh().await;
    let code_pc_2 = wait_for(&mut pc, "pc second sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == phone_id => Some(code.clone()),
        _ => None,
    })
    .await;
    let code_phone_2 = wait_for(&mut phone, "phone second sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == pc_id => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code_pc_2, code_phone_2);

    pc.node.pairing_confirm(true).unwrap();
    phone.node.pairing_confirm(true).unwrap();

    wait_for(&mut pc, "pc paired over usb", |e| match e {
        NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == phone_id => Some(()),
        _ => None,
    })
    .await;
    wait_for(&mut phone, "phone paired over usb", |e| match e {
        NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == pc_id => Some(()),
        _ => None,
    })
    .await;

    wait_for(&mut pc, "pc online over usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == phone_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    wait_for(&mut phone, "phone online over usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == pc_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    // 6. Plugged in, the link stays up: the phone lets the PC dial through the cable instead
    //    of racing it, so neither side sees its connection replaced and dropped.
    let settle = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut drops = 0;
    while tokio::time::Instant::now() < settle {
        tokio::select! {
            ev = pc.events.recv() => if let Ok(NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } }) = ev
                && device == phone_id { drops += 1 },
            ev = phone.events.recv() => if let Ok(NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } }) = ev
                && device == pc_id { drops += 1 },
            () = tokio::time::sleep_until(settle) => {}
        }
    }
    assert_eq!(drops, 0, "the USB link must not drop while plugged in");
    let pc_paired = pc.node.paired_devices().unwrap();
    assert!(
        matches!(pc_paired[0].link, LinkState::Online { path: ConnectionPath::Usb, .. }),
        "still connected over USB after settling"
    );

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

/// Any app on a phone can reach the phone's end of a USB tunnel, so the phone
/// takes a pairing over it only while its own pairing screen is open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usb_pairing_waits_for_the_phones_pairing_screen() {
    let mut phone = start_usb_device("Pixel USB", DeviceKind::Phone, Some(0), &[]).await;
    let mut pc = start_usb_device("Desktop USB", DeviceKind::Desktop, None, &[]).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let usb_port = phone.node.usb_port().expect("phone USB TCP listener");
    let tunnel_addr: SocketAddr = ("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), usb_port).into();

    // Plugged in with the phone's pairing screen closed: the phone refuses the PC's
    // attempt, and neither side shows a code, nor a failure nobody asked about.
    pc.node.connect_usb_tunnel(tunnel_addr).await.expect("connect USB tunnel");
    let quiet_until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < quiet_until {
        tokio::select! {
            ev = pc.events.recv() => if let Ok(NodeEvent::Pairing(p)) = ev { panic!("pc: {p:?}") },
            ev = phone.events.recv() => if let Ok(NodeEvent::Pairing(p)) = ev { panic!("phone: {p:?}") },
            () = tokio::time::sleep_until(quiet_until) => {}
        }
    }
    // Asking from the PC doesn't get past it either.
    assert!(
        with_timeout("pair over USB", pc.node.pairing_start_nearby(phone_id)).await.is_err(),
        "the phone isn't in pairing mode"
    );
    assert!(pc.node.paired_devices().unwrap().is_empty());
    assert!(phone.node.paired_devices().unwrap().is_empty());

    // The phone's "Pair with PC" opens: it starts the code check with the PC itself.
    phone.node.set_discovery_fast(true);
    let code_phone = wait_for(&mut phone, "phone sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == pc_id => Some(code.clone()),
        _ => None,
    })
    .await;
    let code_pc = wait_for(&mut pc, "pc sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == phone_id => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code_pc, code_phone);
    phone.node.pairing_confirm(true).unwrap();
    pc.node.pairing_confirm(true).unwrap();
    wait_for(&mut pc, "pc paired over usb", |e| match e {
        NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == phone_id => Some(()),
        _ => None,
    })
    .await;
    wait_for(&mut phone, "phone paired over usb", |e| match e {
        NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == pc_id => Some(()),
        _ => None,
    })
    .await;

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn usb_transport_carries_features_when_wifi_unavailable() {
    use g7link_core::{ConnectionPath, MirrorSend, PacketKind};

    let mut phone = start_usb_device(
        "Pixel USB",
        DeviceKind::Phone,
        Some(0),
        &["clip.write", g7link_core::MIRROR_CAPTURE],
    )
    .await;
    let mut pc =
        start_usb_device("Desktop USB", DeviceKind::Desktop, None, &["clip.write", g7link_core::MIRROR_VIEW])
            .await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let usb_port = phone.node.usb_port().expect("phone USB TCP listener");
    let tunnel_addr: SocketAddr = ("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), usb_port).into();
    phone.node.set_discovery_fast(true);
    pc.node.connect_usb_tunnel(tunnel_addr).await.expect("connect USB tunnel");

    let code_pc = wait_for(&mut pc, "pc sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == phone_id => Some(code.clone()),
        _ => None,
    })
    .await;
    let code_phone = wait_for(&mut phone, "phone sas code", |e| match e {
        NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) if *peer == pc_id => Some(code.clone()),
        _ => None,
    })
    .await;
    assert_eq!(code_pc, code_phone);

    pc.node.pairing_confirm(true).unwrap();
    phone.node.pairing_confirm(true).unwrap();

    wait_for(&mut pc, "pc online over usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == phone_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    wait_for(&mut phone, "phone online over usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == pc_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    // 4. paired_devices() reports LinkState::Online { path: ConnectionPath::Usb, .. }.
    let pc_paired = pc.node.paired_devices().unwrap();
    assert_eq!(pc_paired.len(), 1);
    assert!(matches!(pc_paired[0].link, LinkState::Online { path: ConnectionPath::Usb, .. }));

    // 1. Clipboard sync over USB tunnel.
    with_timeout("send clipboard over USB", pc.node.send_clipboard(phone_id, "Clipboard over USB!".into()))
        .await
        .unwrap();
    wait_for(&mut phone, "phone clipboard history changed", |e| match e {
        NodeEvent::ClipboardHistoryChanged => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(*phone.platform.clipboard.lock().unwrap(), ["Clipboard over USB!"]);

    // 2. File transfer over USB tunnel.
    let src = tempfile::tempdir().unwrap();
    let payload = b"USB cable file payload 1234567890".repeat(512);
    let transfer_id = with_timeout(
        "send file over USB",
        pc.node.send_files(phone_id, vec![outgoing(src.path(), "usb_file.bin", &payload)]),
    )
    .await
    .unwrap();
    let received_paths = wait_transfer(&mut phone, &transfer_id, "phone received usb_file.bin", saved).await;
    assert_eq!(std::fs::read(&received_paths[0]).unwrap(), payload);
    wait_transfer(&mut pc, &transfer_id, "pc sent usb_file.bin", saved).await;

    // 3. Screen mirroring over USB tunnel.
    let options = g7link_core::MirrorStart {
        max_size: 1280,
        fps: 60,
        bitrate: 6_000_000,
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
    with_timeout("start mirror over USB", pc.node.mirror_start(phone_id, options)).await.unwrap();
    let stream = Arc::new(with_timeout("open mirror over USB", phone.node.mirror_open(pc_id)).await.unwrap());
    let mirror_cfg =
        g7link_core::MirrorConfig { codec: "h264".into(), width: 1080, height: 2400, session: 0 };
    let sender = stream.clone();
    let sent = tokio::task::spawn_blocking(move || {
        [
            sender.send(PacketKind::Config, 0, mirror_cfg.to_cbor()),
            sender.send(PacketKind::Keyframe, 42, vec![7u8; 16_384]),
        ]
    })
    .await
    .unwrap();
    assert!(sent.iter().all(|s| *s == MirrorSend::Queued), "{sent:?}");

    wait_for(&mut pc, "pc mirroring active over USB", |e| {
        matches!(e, NodeEvent::Mirroring { on: true, .. }).then_some(())
    })
    .await;

    let screen = pc.platform.screen.clone();
    let deadline = tokio::time::Instant::now() + WAIT;
    while screen.got.lock().unwrap().len() < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*screen.got.lock().unwrap(), ["config 1080x2400", "key 42 16384"]);

    pc.node.mirror_stop(phone_id, 0).await;
    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test]
async fn usb_upgrade_reconnect_and_realtime_pcm_do_not_starve_control_rpcs() {
    use g7link_core::ConnectionPath;

    let mut phone = start_usb_device("Pixel", DeviceKind::Phone, Some(0), &["find.ring"]).await;
    let mut pc = start_usb_device("Desktop", DeviceKind::Desktop, None, &["find.ring"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    assert!(matches!(
        pc.node.paired_devices().unwrap()[0].link,
        LinkState::Online { path: ConnectionPath::Lan | ConnectionPath::Tailscale, .. }
    ));

    // Attach USB tunnel while a LAN session is already live: both sides upgrade to ConnectionPath::Usb.
    let usb_port = phone.node.usb_port().expect("phone USB TCP listener");
    let tunnel_addr: SocketAddr = ("127.0.0.1".parse::<std::net::IpAddr>().unwrap(), usb_port).into();
    pc.node.connect_usb_tunnel(tunnel_addr).await.expect("connect USB tunnel");

    wait_for(&mut pc, "pc upgrades to usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == phone_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    wait_for(&mut phone, "phone upgrades to usb", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { path: ConnectionPath::Usb, .. } }
            if *device == pc_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;

    // Enqueue a burst of 512 >960-byte PCM frames (2x OUTBOX_CAPACITY, going through
    // try_send_realtime) before the writer task runs and verify that excess frames past
    // half outbox capacity are dropped while control RPCs (ring) still complete promptly.
    const BURST_FRAMES: usize = 512;
    let payload = vec![0u8; 1_000];
    for _ in 0..BURST_FRAMES {
        pc.node
            .send_pc_audio_pcm(&phone_id, 48_000, 2, payload.clone())
            .await
            .expect("realtime PCM enqueue returns Ok even when dropping frames");
    }
    with_timeout("ring during realtime pcm burst", pc.node.ring(phone_id, true))
        .await
        .expect("control RPC succeeds during realtime burst");
    assert_eq!(*phone.platform.rings.lock().unwrap(), [true]);

    let mut received_pcm = 0usize;
    while let Ok(ev) = phone.events.try_recv() {
        if matches!(ev, NodeEvent::PcAudioFrame { .. }) {
            received_pcm += 1;
        }
    }
    assert!(
        (1..=128).contains(&received_pcm),
        "expected excess realtime frames to be dropped past half outbox capacity (128), got {received_pcm}"
    );

    // Shut down the phone (which closes the USB TCP tunnel) and restart it over LAN.
    phone.node.shutdown().await;
    wait_for(&mut pc, "phone offline before restart", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Offline { .. } } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    let TestDevice { node: old_phone, dir, .. } = phone;
    drop(old_phone);
    let mut phone = start_in(dir, "Pixel", DeviceKind::Phone).await;
    wait_online(&mut phone, pc_id).await;
    wait_online(&mut pc, phone_id).await;
    with_timeout("ring after restart", pc.node.ring(phone_id, false))
        .await
        .expect("ring works after restart");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn elevated_over_usb_is_refused_without_a_usb_connection() {
    let mut pc = device("pc", DeviceKind::Desktop).await;
    let mut phone = device("phone", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();
    let apk = "/data/app/~~a==/app.g7link-b==/base.apk".to_owned();
    let token = "0123456789abcdef0123456789abcdef".to_owned();

    // This PC doesn't watch adb, so it can't start anything over USB.
    let refused = phone.node.elevated_usb_start(pc_id, apk.clone(), token.clone(), Vec::new(), None).await;
    assert!(matches!(refused, Err(Error::Unsupported)), "{refused:?}");
    // A request for anything but the app's own helper never leaves the phone.
    let bad = phone.node.elevated_usb_start(pc_id, apk, token, vec!["reboot".into()], None).await;
    assert!(matches!(bad, Err(Error::Protocol(_))), "{bad:?}");

    // The PC's user presses Try again: the phone is told to ask again.
    let phone_id = phone.node.device_id();
    pc.node.elevated_retry(phone_id).await.unwrap();
    wait_for(&mut phone, "the PC asks to try again", |event| match event {
        NodeEvent::ElevatedRetry { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(pc.node.elevated_adb_problem(&phone_id), None);
    // A PC with no adb of its own can't pair it with a code either.
    let paired = pc.node.elevated_pair(phone_id, "012345", None).await;
    assert_eq!(paired, Err(g7link_core::AdbPairError::Missing));

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spoofed_usb_hello_is_not_trusted_without_matching_quic_identity() {
    use g7link_core::{ConnectionPath, DeviceId};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn send_usb_hello(stream: &mut tokio::net::TcpStream, id: &DeviceId, name: &str) {
        let json = format!(r#"{{"v":1,"id":"{id}","name":"{name}"}}"#);
        let bytes = json.as_bytes();
        let mut header = [0u8; 6];
        header[..4].copy_from_slice(b"G7QU");
        header[4..6].copy_from_slice(&(bytes.len() as u16).to_be_bytes());
        stream.write_all(&header).await.unwrap();
        stream.write_all(bytes).await.unwrap();
        stream.flush().await.unwrap();
    }

    async fn read_usb_hello(stream: &mut tokio::net::TcpStream) {
        let mut header = [0u8; 6];
        stream.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], b"G7QU");
        let len = u16::from_be_bytes([header[4], header[5]]) as usize;
        let mut payload = vec![0u8; len];
        stream.read_exact(&mut payload).await.unwrap();
    }

    let mut phone = start_usb_device("Pixel", DeviceKind::Phone, Some(0), &[]).await;
    let mut pc = start_usb_device("Desktop", DeviceKind::Desktop, None, &[]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    assert!(matches!(
        phone.node.paired_devices().unwrap()[0].link,
        LinkState::Online { path: ConnectionPath::Lan | ConnectionPath::Tailscale, .. }
    ));

    // 1. Phone side: a local TCP client sends a spoofed UsbHello claiming the paired PC's
    //    DeviceId (and another claiming an unpaired DeviceId) without completing QUIC TLS.
    let usb_port = phone.node.usb_port().expect("phone USB TCP listener");
    let mut spoof_pc = tokio::net::TcpStream::connect(("127.0.0.1", usb_port)).await.unwrap();
    send_usb_hello(&mut spoof_pc, &pc_id, "Spoofed PC").await;
    read_usb_hello(&mut spoof_pc).await;

    let fake_id = DeviceId([0x42; 32]);
    let mut spoof_unpaired = tokio::net::TcpStream::connect(("127.0.0.1", usb_port)).await.unwrap();
    send_usb_hello(&mut spoof_unpaired, &fake_id, "Spoofed Unpaired").await;
    read_usb_hello(&mut spoof_unpaired).await;

    // 2. PC side: a local TCP listener replies to connect_usb_tunnel with a spoofed UsbHello
    //    claiming the paired phone's DeviceId, without forwarding QUIC traffic to the phone.
    let fake_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let fake_addr = fake_listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        let (mut s, _) = fake_listener.accept().await.unwrap();
        read_usb_hello(&mut s).await;
        send_usb_hello(&mut s, &phone_id, "Spoofed Phone").await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let claimed = pc.node.connect_usb_tunnel(fake_addr).await.unwrap();
    assert_eq!(claimed, phone_id);

    tokio::time::sleep(Duration::from_millis(400)).await;

    // Neither side trusts the unauthenticated UsbHello: links stay direct (on a machine with
    // Tailscale up, two local nodes may settle on its address, named `Tailscale`), never USB,
    // and fake_id is not discovered.
    assert!(
        matches!(
            phone.node.paired_devices().unwrap()[0].link,
            LinkState::Online { path: ConnectionPath::Lan | ConnectionPath::Tailscale, .. }
        ),
        "phone session must remain on Lan when UsbHello is not backed by QUIC identity"
    );
    assert!(
        matches!(
            pc.node.paired_devices().unwrap()[0].link,
            LinkState::Online { path: ConnectionPath::Lan | ConnectionPath::Tailscale, .. }
        ),
        "pc session must remain on Lan when UsbHello is not backed by QUIC identity"
    );
    assert!(
        !phone.node.discovered_devices().iter().any(|d| d.id == fake_id),
        "unauthenticated UsbHello must not emit or record DiscoveredDevice"
    );

    server_task.abort();
    pc.node.shutdown().await;
    phone.node.shutdown().await;
}
