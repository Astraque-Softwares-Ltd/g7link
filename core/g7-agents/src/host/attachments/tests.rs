// SPDX-License-Identifier: MPL-2.0

use super::codec::fitted;
use super::*;
use crate::api::{MAX_IMAGE_NAME, MAX_IMAGE_UPLOAD};
use image::codecs::png::PngEncoder;
use image::{DynamicImage, Rgb, RgbImage};

#[test]
fn types_are_told_by_their_first_bytes() {
    assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some(Source::Png));
    assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0]), Some(Source::Jpeg));
    assert_eq!(sniff(b"GIF89a.."), Some(Source::Gif));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(Source::WebP));
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), None);
    assert_eq!(sniff(b"<svg"), None);
    assert_eq!(sniff(b""), None);
}

#[test]
fn fitted_keeps_the_aspect_and_never_grows() {
    assert_eq!(fitted(4096, 2048, 2048), (2048, 1024));
    assert_eq!(fitted(100, 50, 2048), (100, 50));
    assert_eq!(fitted(12_000, 1, 2048), (2048, 1));
    assert_eq!(fitted(3, 9000, 2048), (1, 2048));
}

#[test]
fn names_are_one_clean_line() {
    assert_eq!(clean_name("/home/me/Pictures/cat.png"), "cat.png");
    assert_eq!(clean_name("C:\\x\\dog.jpg"), "dog.jpg");
    assert_eq!(clean_name("a\nb\u{202e}c"), "a bc");
    assert_eq!(clean_name("   "), "image");
    assert!(clean_name(&"é".repeat(200)).len() <= MAX_IMAGE_NAME);
}

#[test]
fn an_upload_never_takes_more_than_it_announced() {
    let mut up = Upload::begin("a.png", 4).unwrap();
    assert_eq!(up.chunk(1, "AAAA"), Err(ImageError::BadRequest("A chunk arrived out of order.")));
    up.chunk(0, &BASE64.encode(b"abc")).unwrap();
    assert_eq!(up.chunk(1, &BASE64.encode(b"de")), Err(ImageError::TooLarge));
    up.chunk(1, &BASE64.encode(b"d")).unwrap();
    assert_eq!(up.finish().unwrap(), ("a.png".to_owned(), b"abcd".to_vec()));
    assert_eq!(Upload::begin("x", MAX_IMAGE_UPLOAD + 1).unwrap_err(), ImageError::TooLarge);
    assert!(Upload::begin("x", 0).is_err());
    let short = Upload::begin("x", 10).unwrap();
    assert!(short.finish().is_err());
    let mut bad = Upload::begin("x", 10).unwrap();
    assert!(bad.chunk(0, "not base64!").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_image_is_given_to_another_owner_and_stays_given() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("images");
    let store = ImageStore::open(root.clone(), Vec::new()).unwrap();
    let mut png = Vec::new();
    DynamicImage::ImageRgb8(RgbImage::from_pixel(3, 2, Rgb([9, 99, 199])))
        .write_with_encoder(PngEncoder::new(&mut png))
        .unwrap();
    let photo = store.add_bytes("photo.png", png, "link").await.unwrap();
    assert_eq!(store.give(&photo.id, "launcher", "test").await, Err(ImageError::NotFound), "not its");
    assert_eq!(store.give(&"0".repeat(32), "link", "launcher").await, Err(ImageError::NotFound));
    let given = store.give(&photo.id, "link", "launcher").await.unwrap();
    assert_eq!(given.place, Place::Pending { owner: "launcher".into() });
    assert_eq!((given.name.as_str(), given.bytes), ("photo.png", photo.bytes));
    assert_eq!(store.give(&photo.id, "link", "launcher").await, Err(ImageError::NotFound), "once");

    let again = ImageStore::open(root, Vec::new()).unwrap();
    assert_eq!(again.info(&photo.id).unwrap().place, Place::Pending { owner: "launcher".into() });
    let thread = "a".repeat(32);
    assert_eq!(
        again.claim(std::slice::from_ref(&photo.id), Some("link"), &thread).await,
        Err(ImageError::NotFound)
    );
    let claimed = again.claim(std::slice::from_ref(&photo.id), Some("launcher"), &thread).await.unwrap();
    assert_eq!(claimed[0].place, Place::Thread(thread.clone()));
    assert_eq!(again.give(&photo.id, "launcher", "link").await, Err(ImageError::NotFound), "sent: kept");
}
