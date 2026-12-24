// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn audit_73_validation_rules() {
    // A photo request with both `id` and `ids` asks for all of them, once.
    let get = PhotoGet { id: "a".into(), ids: vec!["b".into(), "a".into(), "c".into()] };
    assert_eq!(get.requested_ids(), ["a", "b", "c"]);
    assert_eq!(PhotoGet { id: String::new(), ids: vec!["b".into()] }.requested_ids(), ["b"]);
    assert!(PhotoGet { id: String::new(), ids: Vec::new() }.requested_ids().is_empty());
    // A long list is gone through once, keeping the first of each in order.
    let ids: Vec<String> = (0..100_000).map(|i| format!("{:08}", i % 60_000)).collect();
    let many = PhotoGet { id: "00000007".into(), ids }.requested_ids();
    assert_eq!(many.len(), 60_000);
    assert_eq!(many[..3], ["00000007", "00000000", "00000001"]);
    assert_eq!(many[59_999], "00059999");

    // Dialled numbers: pauses and waits are fine, control characters aren't.
    assert!(CallDial { number: "+1 555 0100,,23#".into(), sim: None }.is_valid());
    assert!(CallDial { number: "555;1".into(), sim: None }.is_valid());
    assert!(!CallDial { number: "555\n0100".into(), sim: None }.is_valid());

    // `plugged` keeps only the documented values.
    let battery = |plugged: &str| Battery {
        level: 50,
        charging: true,
        plugged: Some(plugged.into()),
        full_in: None,
        cell_bars: None,
        cell_type: None,
        wifi_bars: None,
    };
    assert_eq!(battery("usb").sanitized().plugged.as_deref(), Some("usb"));
    assert_eq!(battery("<b>dock</b>").sanitized().plugged, None);

    // A wake target is a unicast adapter address.
    assert!(parse_mac("aa:bb:cc:dd:ee:ff").is_some());
    assert!(parse_mac("01:00:5e:00:00:01").is_none(), "multicast");
    assert!(parse_mac("ff:ff:ff:ff:ff:ff").is_none(), "broadcast");

    // An offered file's name is a plain file name.
    let file = |name: &str| WatchFile { name: name.into(), size: 1, position: 0 };
    assert!(file("Trip: day 1.mp4").is_valid());
    assert!(!file("..").is_valid());
    assert!(!file("a\u{7}b.mp4").is_valid());
}

#[test]
fn photos_are_validated() {
    let photo = PhotoNew {
        id: "content:42".into(),
        name: "Screenshot_20261006.png".into(),
        size: 1000,
        taken: 1_790_000_000,
        screenshot: true,
        thumb: vec![0xff, 0xd8],
    };
    assert!(photo.is_valid());
    assert!(!format!("{photo:?}").contains("Screenshot_"));
    assert!(!PhotoNew { id: String::new(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { id: "a b".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { id: "../etc/passwd".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { id: "a/b".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { id: "a\\b".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { id: "..".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { name: "../x.png".into(), ..photo.clone() }.is_valid());
    assert!(!PhotoNew { thumb: vec![0; photos::MAX_THUMB_BYTES + 1], ..photo }.is_valid());
}

#[test]
fn gallery_messages_round_trip_and_hide_private_fields() {
    let album =
        PhotoAlbum { id: "b1".into(), name: "Private Vacation".into(), count: 12, cover: Some("p1".into()) };
    assert!(!format!("{album:?}").contains("Vacation"));
    let env = Envelope::new(types::OK, &PhotoAlbumsList { albums: vec![album.clone()] }).unwrap();
    let back: PhotoAlbumsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.albums, vec![album]);

    let item = PhotoItem {
        id: "p1".into(),
        name: "secret_photo.jpg".into(),
        date: 1_790_000_000_000,
        size: 2048,
        width: 1920,
        height: 1080,
        duration: Some(5000),
        album: Some("b1".into()),
    };
    assert!(!format!("{item:?}").contains("secret_photo"));
    let env = Envelope::new(types::OK, &PhotoItems { items: vec![item.clone()] }).unwrap();
    let back: PhotoItems = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.items, vec![item]);

    let thumb = PhotoThumb { id: "p1".into(), data: vec![0xff, 0xd8, 0xff] };
    let env = Envelope::new(types::OK, &PhotoThumbsList { thumbs: vec![thumb.clone()] }).unwrap();
    let back: PhotoThumbsList = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back.thumbs, vec![thumb]);

    let single = PhotoGet { id: "p1".into(), ids: Vec::new() };
    assert_eq!(single.requested_ids(), vec!["p1".to_owned()]);
    let multi = PhotoGet { id: String::new(), ids: vec!["p1".into(), "p2".into()] };
    assert_eq!(multi.requested_ids(), vec!["p1".to_owned(), "p2".to_owned()]);
}
