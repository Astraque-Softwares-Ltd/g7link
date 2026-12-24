// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn clip_set_rich_text_validates_and_round_trips() {
    let plain = ClipSet { text: "Hello".into(), html: None, rtf: None, sensitive: false };
    assert!(plain.is_valid());
    let env_plain = Envelope::new(types::CLIP_SET, &plain).unwrap();
    assert!(!format!("{:?}", env_plain.b).contains("html"));
    assert!(!format!("{:?}", env_plain.b).contains("rtf"));
    let back_plain: ClipSet = Envelope::from_cbor(&env_plain.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_plain, plain);

    let rich = ClipSet {
        text: "Hello world".into(),
        html: Some("<b>Hello</b> world".into()),
        rtf: Some(r"{\rtf1\ansi\b Hello\b0  world}".into()),
        sensitive: false,
    };
    assert!(rich.is_valid());
    assert!(!format!("{rich:?}").contains("Hello"));
    let env_rich = Envelope::new(types::CLIP_SET, &rich).unwrap();
    let back_rich: ClipSet = Envelope::from_cbor(&env_rich.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back_rich, rich);

    let oversized = ClipSet {
        text: "a".repeat(CLIP_MAX_BYTES),
        html: Some("<b>a</b>".into()),
        rtf: None,
        sensitive: false,
    };
    assert!(!oversized.is_valid());

    let secret = ClipSet { text: "x".into(), html: None, rtf: None, sensitive: true };
    let env_secret = Envelope::new(types::CLIP_SET, &secret).unwrap();
    let back_secret: ClipSet = Envelope::from_cbor(&env_secret.to_cbor()).unwrap().body().unwrap();
    assert!(back_secret.sensitive);
}

#[test]
fn clip_changed_carries_a_kind_and_at_most_one_short_line() {
    let text = ClipChanged { kind: PcClipKind::Text, preview: Some("Meeting at 3".into()) };
    assert!(text.is_valid());
    assert!(!format!("{text:?}").contains("Meeting"));
    let env = Envelope::new(types::CLIP_CHANGED, &text).unwrap();
    let back: ClipChanged = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, text);

    let private = ClipChanged { kind: PcClipKind::Private, preview: None };
    let env = Envelope::new(types::CLIP_CHANGED, &private).unwrap();
    assert!(!format!("{:?}", env.b).contains("preview"));
    let back: ClipChanged = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, private);

    // A preview is for text, one line, within the limit.
    assert!(!ClipChanged { kind: PcClipKind::Private, preview: Some("x".into()) }.is_valid());
    assert!(!ClipChanged { kind: PcClipKind::Image, preview: Some("x".into()) }.is_valid());
    assert!(!ClipChanged { kind: PcClipKind::Text, preview: Some("a\nb".into()) }.is_valid());
    assert!(!ClipChanged { kind: PcClipKind::Text, preview: Some("a".repeat(81)) }.is_valid());

    #[derive(Serialize)]
    struct Future {
        kind: &'static str,
    }
    let env = Envelope::new(types::CLIP_CHANGED, &Future { kind: "video" }).unwrap();
    assert!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<ClipChanged>().is_err());
}

#[test]
fn clip_preview_is_the_first_line_cut_short() {
    assert_eq!(clip_preview("\n  Hello there  \nsecond").as_deref(), Some("Hello there"));
    assert_eq!(clip_preview(" \n\t\n"), None);
    assert_eq!(clip_preview("a\tb").as_deref(), Some("a b"));
    let long = clip_preview(&"word ".repeat(40)).unwrap();
    assert_eq!(long.chars().count(), CLIP_PREVIEW_MAX_CHARS);
    assert!(long.ends_with("word…"));
    let wide = clip_preview(&"é".repeat(200)).unwrap();
    assert_eq!(wide.chars().count(), CLIP_PREVIEW_MAX_CHARS);
    assert!(ClipChanged { kind: PcClipKind::Text, preview: Some(wide) }.is_valid());
}
