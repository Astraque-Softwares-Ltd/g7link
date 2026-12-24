// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn only_numbers_take_replies() {
    use sms::{ReplyKind, reply_kind};
    for name in ["M-PESA", "MPESA", "Safaricom", "KCB", "Equity2"] {
        assert_eq!(reply_kind(name), ReplyKind::NoReply, "{name}");
    }
    for number in ["+254712345678", "0712 345 678", "0712-345-678", "(555) 010.0100"] {
        assert_eq!(reply_kind(number), ReplyKind::Phone, "{number}");
    }
    assert_eq!(reply_kind("user@example.com"), ReplyKind::Phone, "an email address, for MMS");
    for code in ["22141", "100", "40404"] {
        assert_eq!(reply_kind(code), ReplyKind::ShortCode, "{code}");
    }
    for nothing in ["", " ", "+", "12", "+123", "*144#"] {
        assert_eq!(reply_kind(nothing), ReplyKind::NoReply, "{nothing:?}");
    }
}

#[test]
fn texts_to_send_are_checked() {
    let send = SmsSend { to: vec!["+15550100".into()], body: "On my way".into(), attachments: Vec::new() };
    assert!(send.is_valid());
    assert!(!format!("{send:?}").contains("way"));
    assert!(!SmsSend { to: vec![], ..send.clone() }.is_valid());
    assert!(!SmsSend { body: "  ".into(), ..send.clone() }.is_valid());
    assert!(!SmsSend { body: "x".repeat(sms::MAX_SEND_BYTES + 1), ..send.clone() }.is_valid());
    assert!(!SmsSend { to: vec!["1".into(); sms::MAX_RECIPIENTS + 1], ..send.clone() }.is_valid());
    assert!(!SmsSend { to: vec!["MPESA".into()], ..send.clone() }.is_valid(), "a sender name");
    assert!(SmsSend { to: vec!["22141".into()], ..send.clone() }.is_valid(), "a short code");
    let with_image = SmsSend {
        body: String::new(),
        attachments: vec![SmsAttachment { mime: "image/png".into(), data: vec![1, 2, 3] }],
        ..send.clone()
    };
    assert!(with_image.is_valid(), "an image attachment can be sent without body text");
    let bad_mime = SmsSend {
        attachments: vec![SmsAttachment { mime: "text/plain".into(), data: vec![1] }],
        ..send.clone()
    };
    assert!(!bad_mime.is_valid());
    let oversized = SmsSend {
        attachments: vec![SmsAttachment {
            mime: "image/jpeg".into(),
            data: vec![0; sms::MAX_ATTACHMENT_BYTES + 1],
        }],
        ..send
    };
    assert!(!oversized.is_valid());
}
