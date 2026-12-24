// SPDX-License-Identifier: MPL-2.0
use g7link_core::{DeviceKind, NodeEvent, PcCaptureError, TransferState};

use crate::files::{saved, wait_transfer};
use crate::harness::{device, device_with, pair_qr, wait_for, with_timeout};

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_takes_screenshots_and_recordings_of_a_pc_that_lets_it_see_the_screen() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::pc_capture::CAP]).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let shots = tempfile::tempdir().unwrap();
    let png = shots.path().join("G7 Link screenshot.png");
    std::fs::write(&png, b"\x89PNG not really").unwrap();
    *pc.platform.capture_file.lock().unwrap() = Some(png.clone());

    // Seeing the screen is off until the PC allows it, and then nothing is captured.
    assert_eq!(phone.node.pc_capture_shot(pc_id).await, Err(PcCaptureError::Off));
    assert_eq!(phone.node.pc_capture_record_start(pc_id).await, Err(PcCaptureError::Off));
    assert!(pc.platform.capture_asks.lock().unwrap().is_empty());

    // Allowed: the PC shows its dialog, takes the shot and sends it as a transfer.
    pc.node.set_device_toggle(phone_id, g7link_core::PC_MIRROR_TOGGLE, true).unwrap();
    pc.platform.capture_prompts.store(true, std::sync::atomic::Ordering::SeqCst);
    let file = with_timeout("shot", phone.node.pc_capture_shot(pc_id)).await.expect("a screenshot");
    assert_eq!(file.name, "G7 Link screenshot.png");
    wait_for(&mut phone, "the PC's dialog", |e| match e {
        NodeEvent::PcCapturePrompt { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    let received = wait_transfer(&mut phone, &file.transfer, "the screenshot", saved).await;
    assert_eq!(std::fs::read(&received[0]).unwrap(), b"\x89PNG not really");

    // A locked PC says so.
    *pc.platform.capture_file.lock().unwrap() = None;
    assert_eq!(phone.node.pc_capture_shot(pc_id).await, Err(PcCaptureError::Locked));

    // One recording at a time; stopping it brings the video.
    let video = shots.path().join("G7 Link screen recording.mp4");
    std::fs::write(&video, b"not really a video").unwrap();
    *pc.platform.capture_file.lock().unwrap() = Some(video.clone());
    assert_eq!(phone.node.pc_capture_record_stop(pc_id).await, Err(PcCaptureError::NotRecording));
    with_timeout("record", phone.node.pc_capture_record_start(pc_id)).await.expect("recording");
    assert_eq!(phone.node.pc_capture_record_start(pc_id).await, Err(PcCaptureError::Busy));
    let file = with_timeout("stop", phone.node.pc_capture_record_stop(pc_id)).await.expect("the video");
    assert_eq!(file.name, "G7 Link screen recording.mp4");
    let received = wait_transfer(&mut phone, &file.transfer, "the recording", saved).await;
    assert_eq!(std::fs::read(&received[0]).unwrap(), b"not really a video");
    assert_eq!(*pc.platform.capture_asks.lock().unwrap(), ["shot", "shot", "record", "stop"]);

    // A recording the PC ends by itself still reaches the phone, which hears that it stopped.
    with_timeout("ended", pc.node.pc_capture_record_ended(phone_id, Some(video))).await;
    let mut ended = None;
    let mut arrived = std::collections::HashSet::new();
    wait_for(&mut phone, "the recording ended, and its file", |e| {
        match e {
            NodeEvent::PcCaptureRecordEnded { device, file } if *device == pc_id => {
                ended = Some(file.clone());
            }
            NodeEvent::Transfer(t) if matches!(t.state, TransferState::Done { .. }) => {
                arrived.insert(t.id.clone());
            }
            _ => {}
        }
        match &ended {
            Some(Some(file)) if arrived.contains(&file.transfer) => Some(()),
            Some(None) => panic!("the PC saved the recording, so it sends it"),
            _ => None,
        }
    })
    .await;

    // With files off for the phone, the PC can't send the shot.
    *pc.platform.capture_file.lock().unwrap() = Some(png);
    pc.node.set_device_toggle(phone_id, "files", false).unwrap();
    assert_eq!(phone.node.pc_capture_shot(pc_id).await, Err(PcCaptureError::FilesOff));
}
