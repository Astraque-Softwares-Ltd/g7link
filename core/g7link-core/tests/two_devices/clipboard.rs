// SPDX-License-Identifier: MPL-2.0
use std::time::Duration;

use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::files::data;
use crate::harness::{device, pair_qr, until, wait_for, with_timeout};

/// A PC tells a phone what its clipboard got, for the phone's Paste chip: only
/// with the clipboard on for it, and a preview only with text.
#[tokio::test(flavor = "multi_thread")]
async fn a_pc_says_what_its_clipboard_got() {
    use g7link_core::PcClipKind;

    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    let pick = |e: &NodeEvent| match e {
        NodeEvent::PcClip { device, kind, preview } => Some((*device, *kind, preview.clone())),
        _ => None,
    };

    // The clipboard is off for the phone: nothing goes.
    pc.node.set_device_toggle(phone_id, "clipboard", false).unwrap();
    with_timeout("clip while off", pc.node.announce_clip(phone_id, PcClipKind::Image, None)).await.unwrap();
    pc.node.set_device_toggle(phone_id, "clipboard", true).unwrap();

    // Text the PC doesn't send the phone by itself (automatic sending is off): no preview.
    with_timeout("text", pc.node.announce_clip(phone_id, PcClipKind::Text, None)).await.unwrap();
    // The first the phone hears is the one sent with the clipboard on.
    assert_eq!(wait_for(&mut phone, "text", pick).await, (pc_id, PcClipKind::Text, None));

    let preview = Some("Meeting at 3".to_owned());
    with_timeout("previewed", pc.node.announce_clip(phone_id, PcClipKind::Text, preview.clone()))
        .await
        .unwrap();
    assert_eq!(wait_for(&mut phone, "previewed", pick).await, (pc_id, PcClipKind::Text, preview));

    // Nothing of a private clip is told, whatever the caller passes.
    let leaked = Some("hunter2".to_owned());
    with_timeout("private", pc.node.announce_clip(phone_id, PcClipKind::Private, leaked)).await.unwrap();
    assert_eq!(wait_for(&mut phone, "private", pick).await, (pc_id, PcClipKind::Private, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn clipboard_text_goes_both_ways_with_consent() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    with_timeout("pc to phone", pc.node.send_clipboard(phone_id, "from the PC".into())).await.expect("sent");
    assert_eq!(*phone.platform.clipboard.lock().unwrap(), ["from the PC"]);
    wait_for(&mut phone, "clipboard received", |e| match e {
        NodeEvent::ClipboardReceived { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;

    with_timeout("phone to pc", phone.node.send_clipboard(pc_id, "from the phone ✓".into()))
        .await
        .expect("sent");
    assert_eq!(*pc.platform.clipboard.lock().unwrap(), ["from the phone ✓"]);

    // Rich text (HTML + RTF) accompanies plain text both ways.
    with_timeout(
        "rich pc to phone",
        pc.node.send_clipboard_rich(
            phone_id,
            "Hello world".into(),
            Some("<b>Hello</b> world".into()),
            Some("{\\rtf1\\ansi\\b Hello\\b0  world}".into()),
        ),
    )
    .await
    .expect("rich sent");
    assert_eq!(
        phone.platform.clipboard_rich.lock().unwrap().last(),
        Some(&(
            "Hello world".to_owned(),
            Some("<b>Hello</b> world".to_owned()),
            Some("{\\rtf1\\ansi\\b Hello\\b0  world}".to_owned()),
        )),
    );

    // Oversized rich text markup is dropped so the plain text still arrives.
    let big_rtf = "r".repeat(g7link_core::CLIP_MAX_BYTES);
    with_timeout(
        "oversized rtf dropped",
        pc.node.send_clipboard_rich(
            phone_id,
            "Plain survives".into(),
            Some("<i>Plain</i> survives".into()),
            Some(big_rtf),
        ),
    )
    .await
    .expect("plain + html sent");
    assert_eq!(
        phone.platform.clipboard_rich.lock().unwrap().last(),
        Some(&("Plain survives".to_owned(), Some("<i>Plain</i> survives".to_owned()), None)),
    );

    // The receiver turned the clipboard off for the sender.
    phone.node.set_device_toggle(pc_id, "clipboard", false).unwrap();
    let denied = with_timeout("denied", pc.node.send_clipboard(phone_id, "nope".into())).await;
    assert!(matches!(denied, Err(Error::Denied)), "{denied:?}");
    // The sender turned it off: nothing leaves.
    let not_sent = with_timeout("not sent", phone.node.send_clipboard(pc_id, "nope".into())).await;
    assert!(matches!(not_sent, Err(Error::Denied)), "{not_sent:?}");
    assert_eq!(phone.platform.clipboard.lock().unwrap().len(), 3);

    let huge = "x".repeat(g7link_core::CLIP_MAX_BYTES + 1);
    assert!(matches!(pc.node.send_clipboard(phone_id, huge).await, Err(Error::TooLarge)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_arrives_marked_private_and_leaves_no_record() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    phone.node.set_device_toggle(pc_id, "clipboard", true).unwrap();
    pc.node.set_device_toggle(phone_id, "clipboard", true).unwrap();
    with_timeout("send", phone.node.send_clipboard_private(pc_id, "hunter2".into())).await.expect("sent");

    assert_eq!(pc.platform.clipboard_private.lock().unwrap().as_slice(), ["hunter2"]);
    assert!(pc.platform.clipboard.lock().unwrap().is_empty(), "not the normal clipboard call");
    assert!(pc.node.clipboard_history(None).is_empty(), "nothing in the PC's history");
    assert!(phone.node.clipboard_history(None).is_empty(), "nothing in the phone's history");

    // It doesn't stay: the receiver is told to take it off the clipboard.
    let cleared = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !pc.platform.clipboard_cleared.lock().unwrap().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(cleared.is_ok(), "the password was left on the clipboard");
    assert_eq!(pc.platform.clipboard_cleared.lock().unwrap().as_slice(), ["hunter2"]);
    assert!(phone.platform.clipboard_cleared.lock().unwrap().is_empty(), "only the receiver clears");

    // Never queued for later.
    let stranger = pc.node.device_id();
    pc.node.shutdown().await;
    let later = with_timeout("offline", phone.node.send_clipboard_private(stranger, "hunter2".into())).await;
    assert!(later.is_err(), "{later:?}");
    assert!(phone.node.send_queue(None).unwrap().is_empty(), "nothing left in the queue");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_password_replaces_the_one_waiting_to_be_cleared() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    phone.node.set_device_toggle(pc_id, "clipboard", true).unwrap();
    pc.node.set_device_toggle(phone_id, "clipboard", true).unwrap();
    with_timeout("first", phone.node.send_clipboard_private(pc_id, "hunter2".into())).await.expect("sent");
    with_timeout("second", phone.node.send_clipboard_private(pc_id, "swordfish".into())).await.expect("sent");

    until("the clipboard cleared", || !pc.platform.clipboard_cleared.lock().unwrap().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Only the one still there is cleared; the replaced one was let go, not kept for its timer.
    assert_eq!(pc.platform.clipboard_cleared.lock().unwrap().as_slice(), ["swordfish"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn clipboard_images_go_both_ways_with_consent() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // A large screenshot, and a small photo the other way.
    let screenshot = data(9 * 1024 * 1024 + 17, 3);
    with_timeout(
        "pc to phone",
        pc.node.send_clipboard_image(phone_id, "image/png".into(), screenshot.clone()),
    )
    .await
    .expect("sent");
    assert_eq!(*phone.platform.images.lock().unwrap(), [("image/png".to_owned(), screenshot)]);
    wait_for(&mut phone, "clipboard received", |e| match e {
        NodeEvent::ClipboardReceived { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;
    let photo = data(40_000, 4);
    with_timeout("phone to pc", phone.node.send_clipboard_image(pc_id, "image/jpeg".into(), photo.clone()))
        .await
        .expect("sent");
    assert_eq!(*pc.platform.images.lock().unwrap(), [("image/jpeg".to_owned(), photo)]);

    // Only PNG and JPEG, and not too large.
    let gif = pc.node.send_clipboard_image(phone_id, "image/gif".into(), vec![1; 10]).await;
    assert!(matches!(gif, Err(Error::Internal(_))), "{gif:?}");
    let max = usize::try_from(g7link_core::CLIP_MAX_IMAGE_BYTES).unwrap();
    let huge = pc.node.send_clipboard_image(phone_id, "image/png".into(), vec![0; max + 1]).await;
    assert!(matches!(huge, Err(Error::TooLarge)), "{huge:?}");

    // The receiver turned the clipboard off for the sender; the sender's
    // stream is refused and nothing lands.
    phone.node.set_device_toggle(pc_id, "clipboard", false).unwrap();
    let denied = with_timeout(
        "denied",
        pc.node.send_clipboard_image(phone_id, "image/png".into(), data(2_000_000, 5)),
    )
    .await;
    assert!(matches!(denied, Err(Error::Denied)), "{denied:?}");
    assert_eq!(phone.platform.images.lock().unwrap().len(), 1);
    // And the connection still works.
    with_timeout("still connected", pc.node.send_clipboard(phone_id, "x".into()))
        .await
        .expect_err("still off");
}

#[tokio::test(flavor = "multi_thread")]
async fn clipboard_history_tracks_text_and_images_and_excludes_otps() {
    let mut pc = device("Desktop", DeviceKind::Desktop).await;
    let mut phone = device("Pixel", DeviceKind::Phone).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    // Text clip sent PC -> phone is recorded on both sides (outgoing on PC, incoming on phone).
    with_timeout("pc to phone text", pc.node.send_clipboard(phone_id, "https://g7.astraque.io/docs".into()))
        .await
        .expect("sent");
    wait_for(&mut phone, "clipboard received", |e| match e {
        NodeEvent::ClipboardReceived { device } if *device == pc_id => Some(()),
        _ => None,
    })
    .await;

    // OTP clip is never recorded in clipboard history on either side.
    with_timeout("otp clip", phone.node.send_clipboard(pc_id, "482913".into())).await.expect("sent");
    wait_for(&mut pc, "otp received", |e| match e {
        NodeEvent::ClipboardReceived { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    // Image clip sent phone -> PC is recorded on both sides.
    let img = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
    with_timeout(
        "phone to pc image",
        phone.node.send_clipboard_image(pc_id, "image/png".into(), img.clone()),
    )
    .await
    .expect("sent");
    wait_for(&mut pc, "image received", |e| match e {
        NodeEvent::ClipboardReceived { device } if *device == phone_id => Some(()),
        _ => None,
    })
    .await;

    let pc_hist = pc.node.clipboard_history(None);
    assert_eq!(pc_hist.len(), 2, "OTP clip was excluded from PC history");
    assert_eq!(pc_hist[0].kind, g7link_core::ClipboardItemKind::Image);
    assert!(pc_hist[0].incoming);
    assert_eq!(pc_hist[0].device_name, "Pixel");
    assert_eq!(pc.node.clipboard_history_image(&pc_hist[0].id), Some(("image/png".to_owned(), img.clone())));
    assert_eq!(pc_hist[1].kind, g7link_core::ClipboardItemKind::Text);
    assert_eq!(pc_hist[1].text, "https://g7.astraque.io/docs");
    assert!(!pc_hist[1].incoming);

    let phone_hist = phone.node.clipboard_history(None);
    assert_eq!(phone_hist.len(), 2, "OTP clip was excluded from phone history");
    assert!(!phone_hist[0].incoming);
    assert!(phone_hist[1].incoming);

    // Search, pin, copy again, delete, and clear all.
    assert_eq!(pc.node.clipboard_history(Some("astraque")).len(), 1);
    let text_id = pc_hist[1].id.clone();
    let img_id = pc_hist[0].id.clone();
    assert!(pc.node.pin_clipboard_history(&text_id, true));
    assert_eq!(pc.node.clipboard_history(None)[0].id, text_id);

    pc.node.copy_clipboard_history(&text_id).unwrap();
    assert_eq!(
        pc.platform.clipboard.lock().unwrap().last().map(String::as_str),
        Some("https://g7.astraque.io/docs")
    );

    assert!(pc.node.delete_clipboard_history(&img_id));
    assert_eq!(pc.node.clipboard_history_image(&img_id), None);
    pc.node.clear_clipboard_history().unwrap();
    assert!(pc.node.clipboard_history(None).is_empty());
}
