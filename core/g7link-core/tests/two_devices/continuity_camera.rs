// SPDX-License-Identifier: MPL-2.0
use g7link_core::{DeviceKind, Error, FeatureState, LinkState, NodeEvent};

use crate::harness::{TestDevice, device_with, pair_qr, wait_for, with_timeout};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continuity_camera_photo_and_scan_flow() {
    use g7link_core::{CameraCaptureMode, CameraCaptureResultMeta};

    let mut pc = device_with("pc", DeviceKind::Desktop, &["camera.continuity"]).await;
    let mut phone = device_with("phone", DeviceKind::Phone, &["camera.capture"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    assert_eq!(
        pc.node.capabilities(phone_id).unwrap().state("camera.continuity"),
        Some(FeatureState::Available)
    );

    // 1. Request a photo capture from PC.
    with_timeout(
        "request photo capture",
        pc.node.request_camera_capture(phone_id, "req-photo-1".into(), CameraCaptureMode::Photo),
    )
    .await
    .unwrap();

    let (req_peer, req_id, req_mode) = wait_for(&mut phone, "photo capture requested", |e| match e {
        NodeEvent::CameraCaptureRequested { device, request_id, mode } => {
            Some((*device, request_id.clone(), *mode))
        }
        _ => None,
    })
    .await;
    assert_eq!(req_peer, pc_id);
    assert_eq!(req_id, "req-photo-1");
    assert_eq!(req_mode, CameraCaptureMode::Photo);

    let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 0xFF, 0xD9];
    let photo_meta = CameraCaptureResultMeta {
        request_id: "req-photo-1".into(),
        mode: CameraCaptureMode::Photo,
        file_name: "IMG_20260409.jpg".into(),
        mime: "image/jpeg".into(),
        size: fake_jpeg.len() as u64,
        width: 1920,
        height: 1080,
    };
    with_timeout(
        "send photo capture result",
        phone.node.send_camera_capture_result(pc_id, photo_meta, fake_jpeg.clone()),
    )
    .await
    .unwrap();

    let (recv_peer, recv_id, recv_mode, recv_name, recv_mime, recv_w, recv_h, recv_data, saved_path) =
        wait_for(&mut pc, "photo capture received", |e| match e {
            NodeEvent::CameraCaptureReceived {
                device,
                request_id,
                mode,
                file_name,
                mime,
                width,
                height,
                data,
                saved_path,
            } => Some((
                *device,
                request_id.clone(),
                *mode,
                file_name.clone(),
                mime.clone(),
                *width,
                *height,
                data.clone(),
                saved_path.clone(),
            )),
            _ => None,
        })
        .await;
    assert_eq!(recv_peer, phone_id);
    assert_eq!(recv_id, "req-photo-1");
    assert_eq!(recv_mode, CameraCaptureMode::Photo);
    assert_eq!(recv_name, "IMG_20260409.jpg");
    assert_eq!(recv_mime, "image/jpeg");
    assert_eq!(recv_w, 1920);
    assert_eq!(recv_h, 1080);
    assert_eq!(recv_data, fake_jpeg);
    let path = saved_path.expect("saved to downloads_dir");
    assert_eq!(std::fs::read(&path).unwrap(), fake_jpeg);

    // 2. Request a document scan from PC.
    with_timeout(
        "request scan capture",
        pc.node.request_camera_capture(phone_id, "req-scan-2".into(), CameraCaptureMode::Scan),
    )
    .await
    .unwrap();

    let (_, scan_id, scan_mode) = wait_for(&mut phone, "scan capture requested", |e| match e {
        NodeEvent::CameraCaptureRequested { device, request_id, mode } => {
            Some((*device, request_id.clone(), *mode))
        }
        _ => None,
    })
    .await;
    assert_eq!(scan_id, "req-scan-2");
    assert_eq!(scan_mode, CameraCaptureMode::Scan);

    let fake_scan = vec![0xFF, 0xD8, 0xFF, 0xDB, 9, 8, 7, 6, 5, 0xFF, 0xD9];
    let scan_meta = CameraCaptureResultMeta {
        request_id: "req-scan-2".into(),
        mode: CameraCaptureMode::Scan,
        // A drive-prefixed name must still land in the downloads folder.
        file_name: "C:Scan_20260409.jpg".into(),
        mime: "image/jpeg".into(),
        size: fake_scan.len() as u64,
        width: 1654,
        height: 2339,
    };
    with_timeout(
        "send scan capture result",
        phone.node.send_camera_capture_result(pc_id, scan_meta, fake_scan.clone()),
    )
    .await
    .unwrap();

    let (_, got_scan_id, got_scan_mode, got_scan_name, _, got_w, got_h, got_scan_data, got_scan_path) =
        wait_for(&mut pc, "scan capture received", |e| match e {
            NodeEvent::CameraCaptureReceived {
                device,
                request_id,
                mode,
                file_name,
                mime,
                width,
                height,
                data,
                saved_path,
            } => Some((
                *device,
                request_id.clone(),
                *mode,
                file_name.clone(),
                mime.clone(),
                *width,
                *height,
                data.clone(),
                saved_path.clone(),
            )),
            _ => None,
        })
        .await;
    assert_eq!(got_scan_id, "req-scan-2");
    assert_eq!(got_scan_mode, CameraCaptureMode::Scan);
    assert_eq!(got_scan_name, "C_Scan_20260409.jpg");
    assert_eq!(got_w, 1654);
    assert_eq!(got_h, 2339);
    assert_eq!(got_scan_data, fake_scan);
    let got_scan_path = got_scan_path.unwrap();
    assert!(got_scan_path.exists());
    assert_eq!(got_scan_path.parent(), path.parent());
    assert_eq!(got_scan_path.file_name().unwrap(), "C_Scan_20260409.jpg");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

/// Asks `phone` for a photo for `purpose`, has it send `bytes`, and returns
/// the PC's event for that request: its data and where it was saved.
async fn capture_for(
    pc: &mut TestDevice,
    phone: &mut TestDevice,
    request_id: &str,
    purpose: g7link_core::continuity_camera::CaptureFor,
    bytes: &[u8],
) -> (Vec<u8>, Option<std::path::PathBuf>) {
    use g7link_core::{CameraCaptureMode, CameraCaptureResultMeta};
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    with_timeout(
        "request a capture",
        pc.node.request_camera_capture_for(phone_id, request_id.into(), CameraCaptureMode::Photo, purpose),
    )
    .await
    .unwrap();
    wait_for(phone, "capture requested", |e| match e {
        NodeEvent::CameraCaptureRequested { device, request_id: id, .. }
            if *device == pc_id && id == request_id =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let meta = CameraCaptureResultMeta {
        request_id: request_id.into(),
        mode: CameraCaptureMode::Photo,
        file_name: format!("{request_id}.jpg"),
        mime: "image/jpeg".into(),
        size: bytes.len() as u64,
        width: 640,
        height: 480,
    };
    with_timeout("send the capture", phone.node.send_camera_capture_result(pc_id, meta, bytes.to_vec()))
        .await
        .unwrap();
    wait_for(pc, "capture received", |e| match e {
        NodeEvent::CameraCaptureReceived { device, request_id: id, data, saved_path, .. }
            if *device == phone_id && id == request_id =>
        {
            Some((data.clone(), saved_path.clone()))
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continuity_camera_for_an_agent_keeps_no_copy_and_no_timeline_row() {
    use g7link_core::{TimelineKind, TimelineQuery, continuity_camera::CaptureFor};

    let mut pc = device_with("pc", DeviceKind::Desktop, &["camera.continuity"]).await;
    let mut phone = device_with("phone", DeviceKind::Phone, &["camera.capture"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();
    let downloads = pc.dir.path().join("received");
    let files = |dir: &std::path::Path| std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
    let photo_rows = |pc: &TestDevice| {
        let query =
            TimelineQuery { kind: Some(TimelineKind::Photo), device: Some(phone_id), ..Default::default() };
        pc.node.timeline_page(&query).unwrap().entries.iter().filter(|e| e.incoming).count()
    };

    // For an agent: the picture reaches the PC's event and nowhere else.
    let for_agent = vec![0xFF, 0xD8, 0xFF, 0xE0, 7, 7, 7, 0xFF, 0xD9];
    let (data, saved) = capture_for(&mut pc, &mut phone, "req-agent-1", CaptureFor::Agent, &for_agent).await;
    assert_eq!(data, for_agent);
    assert_eq!(saved, None, "not saved");
    assert_eq!(files(&downloads), 0, "nothing in the downloads folder");
    assert_eq!(photo_rows(&pc), 0, "no timeline row");

    // For the user, as always: saved, and in the timeline.
    let for_user = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9];
    let (data, saved) = capture_for(&mut pc, &mut phone, "req-user-1", CaptureFor::User, &for_user).await;
    assert_eq!(data, for_user);
    let saved = saved.expect("saved to downloads_dir");
    assert_eq!(saved.parent(), Some(downloads.as_path()));
    assert_eq!(std::fs::read(&saved).unwrap(), for_user);
    assert_eq!(files(&downloads), 1);
    assert_eq!(photo_rows(&pc), 1);

    // An agent capture goes only to a phone that's connected: never queued.
    phone.node.set_reconnect(pc.node.device_id(), false).unwrap();
    wait_for(&mut pc, "phone offline", |e| match e {
        NodeEvent::LinkChanged { device, link }
            if *device == phone_id && !matches!(link, LinkState::Online { .. }) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let later = pc
        .node
        .request_camera_capture_for(
            phone_id,
            "req-agent-2".into(),
            g7link_core::CameraCaptureMode::Photo,
            CaptureFor::Agent,
        )
        .await;
    assert!(matches!(later, Err(Error::Offline)), "{later:?}");
    assert!(pc.node.send_queue(Some(phone_id)).unwrap().is_empty(), "nothing queued for later");

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continuity_camera_cancel_propagates() {
    use g7link_core::CameraCaptureMode;

    let mut pc = device_with("pc", DeviceKind::Desktop, &["camera.continuity"]).await;
    let mut phone = device_with("phone", DeviceKind::Phone, &["camera.capture"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Phone cancels an active request -> PC receives CameraCaptureCancelled.
    with_timeout(
        "request capture 1",
        pc.node.request_camera_capture(phone_id, "req-cancel-1".into(), CameraCaptureMode::Photo),
    )
    .await
    .unwrap();
    wait_for(&mut phone, "capture 1 requested", |e| match e {
        NodeEvent::CameraCaptureRequested { request_id, .. } if request_id == "req-cancel-1" => Some(()),
        _ => None,
    })
    .await;

    with_timeout(
        "phone cancels capture 1",
        phone.node.cancel_camera_capture(pc_id, "req-cancel-1".into(), Some("user dismissed".into())),
    )
    .await
    .unwrap();

    let (from, id, reason) = wait_for(&mut pc, "pc sees cancel 1", |e| match e {
        NodeEvent::CameraCaptureCancelled { device, request_id, reason } => {
            Some((*device, request_id.clone(), reason.clone()))
        }
        _ => None,
    })
    .await;
    assert_eq!(from, phone_id);
    assert_eq!(id, "req-cancel-1");
    assert_eq!(reason.as_deref(), Some("user dismissed"));

    // PC cancels an active request -> Phone receives CameraCaptureCancelled.
    with_timeout(
        "request capture 2",
        pc.node.request_camera_capture(phone_id, "req-cancel-2".into(), CameraCaptureMode::Scan),
    )
    .await
    .unwrap();
    wait_for(&mut phone, "capture 2 requested", |e| match e {
        NodeEvent::CameraCaptureRequested { request_id, .. } if request_id == "req-cancel-2" => Some(()),
        _ => None,
    })
    .await;

    with_timeout(
        "pc cancels capture 2",
        pc.node.cancel_camera_capture(phone_id, "req-cancel-2".into(), Some("cancelled on PC".into())),
    )
    .await
    .unwrap();

    let (from2, id2, reason2) = wait_for(&mut phone, "phone sees cancel 2", |e| match e {
        NodeEvent::CameraCaptureCancelled { device, request_id, reason } => {
            Some((*device, request_id.clone(), reason.clone()))
        }
        _ => None,
    })
    .await;
    assert_eq!(from2, pc_id);
    assert_eq!(id2, "req-cancel-2");
    assert_eq!(reason2.as_deref(), Some("cancelled on PC"));

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continuity_camera_respects_photos_toggle() {
    use g7link_core::CameraCaptureMode;

    let mut pc = device_with("pc", DeviceKind::Desktop, &["camera.continuity"]).await;
    let mut phone = device_with("phone", DeviceKind::Phone, &["camera.capture"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (_pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Turning off photos toggle on PC blocks outgoing request_camera_capture with Error::Denied.
    pc.node.set_device_toggle(phone_id, "photos", false).unwrap();
    let res =
        pc.node.request_camera_capture(phone_id, "req-denied-pc".into(), CameraCaptureMode::Photo).await;
    assert!(matches!(res, Err(Error::Denied)));

    // Re-enable on PC, but disable photos toggle on phone -> phone replies with cancel.
    pc.node.set_device_toggle(phone_id, "photos", true).unwrap();
    phone.node.set_device_toggle(pc.node.device_id(), "photos", false).unwrap();
    with_timeout(
        "request with phone photos toggle off",
        pc.node.request_camera_capture(phone_id, "req-denied-phone".into(), CameraCaptureMode::Photo),
    )
    .await
    .unwrap();

    let (from, id, reason) = wait_for(&mut pc, "phone cancels because photos off", |e| match e {
        NodeEvent::CameraCaptureCancelled { device, request_id, reason } => {
            Some((*device, request_id.clone(), reason.clone()))
        }
        _ => None,
    })
    .await;
    assert_eq!(from, phone_id);
    assert_eq!(id, "req-denied-phone");
    assert!(reason.unwrap_or_default().contains("photos"));

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_the_pc_never_asked_for_isnt_saved() {
    use g7link_core::{CameraCaptureMode, CameraCaptureResultMeta};

    let mut pc = device_with("pc", DeviceKind::Desktop, &["camera.continuity"]).await;
    let mut phone = device_with("phone", DeviceKind::Phone, &["camera.capture"]).await;
    pair_qr(&mut pc, &mut phone).await;
    let pc_id = pc.node.device_id();

    let picture = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 0xFF, 0xD9];
    let meta = CameraCaptureResultMeta {
        request_id: "never-asked".into(),
        mode: CameraCaptureMode::Photo,
        file_name: "unasked.jpg".into(),
        mime: "image/jpeg".into(),
        size: picture.len() as u64,
        width: 1,
        height: 1,
    };
    let sent =
        with_timeout("send an unasked capture", phone.node.send_camera_capture_result(pc_id, meta, picture))
            .await;
    assert!(sent.is_err(), "the PC turns it away");
    assert!(!pc.dir.path().join("received").join("unasked.jpg").exists());

    pc.node.shutdown().await;
    phone.node.shutdown().await;
}
