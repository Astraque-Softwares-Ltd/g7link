// SPDX-License-Identifier: MPL-2.0
use g7link_core::{DeviceKind, Error, NodeEvent};

use crate::harness::{device_with, pair_qr, wait_for, with_timeout};

#[tokio::test(flavor = "multi_thread")]
async fn the_pc_reads_and_sends_texts_through_the_phone() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::SMS_SHOW]).await;
    let mut phone =
        device_with("Pixel", DeviceKind::Phone, &[g7link_core::SMS_READ, g7link_core::SMS_SEND]).await;
    pair_qr(&mut pc, &mut phone).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());

    let threads = with_timeout("threads", pc.node.sms_threads(phone_id, 3)).await.unwrap();
    assert_eq!(threads.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["0", "1", "2"]);
    // With the phone's SMS app, for its icon.
    let (_, app) = with_timeout("threads", pc.node.sms_threads_and_app(phone_id, 1)).await.unwrap();
    assert_eq!(app.as_deref(), Some("com.example.messaging"));

    // Paging back through a conversation.
    let latest = pc.node.sms_messages(phone_id, "1".into(), None, 10).await.unwrap();
    assert_eq!((latest[0].date, latest.len()), (99, 10));
    let older = pc.node.sms_messages(phone_id, "1".into(), Some(latest[9].date), 10).await.unwrap();
    assert_eq!(older[0].date, 89);

    let (mime, data) = pc.node.sms_part(phone_id, "p1".into()).await.unwrap();
    assert_eq!((mime.as_str(), data.as_slice()), ("image/jpeg", [1u8, 2, 3].as_slice()));

    pc.node.sms_send(phone_id, vec!["+15550100".into()], "On my way".into()).await.unwrap();
    assert_eq!(
        *phone.platform.texts.lock().unwrap(),
        [(vec!["+15550100".to_owned()], "On my way".to_owned())]
    );
    assert!(matches!(pc.node.sms_send(phone_id, vec![], "x".into()).await, Err(Error::Protocol(_))));

    // The phone says what changed.
    phone.node.sms_changed(Some("1".into())).await;
    let changed = wait_for(&mut pc, "a change", |e| match e {
        NodeEvent::SmsChanged { device, thread } if *device == phone_id => Some(thread.clone()),
        _ => None,
    })
    .await;
    assert_eq!(changed.as_deref(), Some("1"));

    // The phone's user turned messages off for this PC.
    phone.node.set_device_toggle(pc_id, "messages", false).unwrap();
    assert!(matches!(pc.node.sms_threads(phone_id, 3).await, Err(Error::Denied)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sender_name_takes_no_reply() {
    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::SMS_SHOW]).await;
    let mut phone =
        device_with("Pixel", DeviceKind::Phone, &[g7link_core::SMS_READ, g7link_core::SMS_SEND]).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    let sent = with_timeout("send", pc.node.sms_send(phone_id, vec!["MPESA".into()], "Hi".into())).await;
    assert!(matches!(sent, Err(Error::Protocol(_))), "{sent:?}");
    assert!(phone.platform.texts.lock().unwrap().is_empty(), "nothing reached the phone's radio");

    // A short code still takes a text.
    with_timeout("send", pc.node.sms_send(phone_id, vec!["22141".into()], "STOP".into())).await.unwrap();
    assert_eq!(*phone.platform.texts.lock().unwrap(), [(vec!["22141".to_owned()], "STOP".to_owned())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn mms_image_attachments_send_over_sms_service() {
    use g7link_core::{SMS_MAX_ATTACHMENT_BYTES, SmsAttachment};

    let mut pc = device_with("Desktop", DeviceKind::Desktop, &[g7link_core::SMS_SHOW]).await;
    let mut phone =
        device_with("Pixel", DeviceKind::Phone, &[g7link_core::SMS_READ, g7link_core::SMS_SEND]).await;
    pair_qr(&mut pc, &mut phone).await;
    let phone_id = phone.node.device_id();

    let jpeg = SmsAttachment { mime: "image/jpeg".into(), data: vec![0xff, 0xd8, 1, 2, 3, 4] };
    let png = SmsAttachment { mime: "image/png".into(), data: vec![0x89, b'P', b'N', b'G', 5, 6] };

    // Send MMS with both caption and a JPEG attachment.
    with_timeout(
        "send mms with caption",
        pc.node.send_sms_with_attachments(
            phone_id,
            vec!["+15550100".into()],
            "Check this out".into(),
            vec![jpeg.clone()],
        ),
    )
    .await
    .unwrap();

    // Send image-only MMS (empty body, PNG attachment).
    with_timeout(
        "send image-only mms",
        pc.node.send_sms_with_attachments(
            phone_id,
            vec!["+15550188".into()],
            String::new(),
            vec![png.clone()],
        ),
    )
    .await
    .unwrap();

    let sent = phone.platform.mms_sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, vec!["+15550100".to_owned()]);
    assert_eq!(sent[0].1, "Check this out");
    assert_eq!(sent[0].2, vec![jpeg.clone()]);
    assert_eq!(sent[1].0, vec!["+15550188".to_owned()]);
    assert_eq!(sent[1].1, "");
    assert_eq!(sent[1].2, vec![png.clone()]);

    // Unsupported MIME type is rejected as a protocol error; oversized or too many attachments return TooLarge.
    let bad_mime = SmsAttachment { mime: "application/x-executable".into(), data: vec![1, 2, 3] };
    assert!(matches!(
        pc.node
            .send_sms_with_attachments(phone_id, vec!["+15550100".into()], String::new(), vec![bad_mime])
            .await,
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        pc.node
            .send_sms_with_attachments(phone_id, vec!["+15550100".into()], String::new(), vec![jpeg, png])
            .await,
        Err(Error::TooLarge)
    ));
    let oversized =
        SmsAttachment { mime: "image/jpeg".into(), data: vec![0u8; SMS_MAX_ATTACHMENT_BYTES + 1] };
    assert!(matches!(
        pc.node
            .send_sms_with_attachments(phone_id, vec!["+15550100".into()], String::new(), vec![oversized])
            .await,
        Err(Error::TooLarge)
    ));
}
