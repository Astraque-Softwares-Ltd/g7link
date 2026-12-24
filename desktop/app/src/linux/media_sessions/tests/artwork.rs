// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use g7link_core::ArtFormat;

use super::super::artwork::{
    ART_BYTES, ART_FULL_BYTES, ART_RETRY, FullArt, HTTPS_ART_BYTES, KEPT_FULL_ART, MAX_ART_URL_BYTES,
    PNG_SIGNATURE, Pictures, art_key, curl_art_args, fnv, https_art_url, picture_header, read_art_file,
    resolve_art_file_url,
};
use super::super::*;
use crate::sys::image::Bitmap;

/// A picture whose JPEG doesn't compress much: noise from `seed`.
fn noisy(width: u32, height: u32, seed: u64) -> Bitmap {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let [b, g, r, ..] = state.to_le_bytes();
        bgra.extend_from_slice(&[b, g, r, 255]);
    }
    Bitmap { width, height, bgra }
}

/// A smooth picture, which compresses well.
fn smooth(width: u32, height: u32) -> Bitmap {
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            bgra.extend_from_slice(&[(x / 4 % 256) as u8, (y / 4 % 256) as u8, 128, 255]);
        }
    }
    Bitmap { width, height, bgra }
}

fn jpeg(bitmap: &Bitmap, quality: u8) -> Vec<u8> {
    super::super::super::image::encode_jpeg(bitmap, quality).unwrap()
}

fn longest(bytes: &[u8]) -> u32 {
    picture_header(bytes).map(|(_, w, h)| w.max(h)).expect("a JPEG or PNG")
}

fn store() -> &'static Mutex<FullArt> {
    Box::leak(Box::new(Mutex::new(FullArt::new())))
}

#[test]
fn reads_a_pictures_size_from_its_header() {
    let small = jpeg(&smooth(300, 200), 80);
    assert_eq!(picture_header(&small), Some((ArtFormat::Jpeg, 300, 200)));
    let png = super::super::super::image::encode_png(&smooth(40, 70)).unwrap();
    assert_eq!(picture_header(&png), Some((ArtFormat::Png, 40, 70)));
    // A JPEG with an APP segment and fill bytes before its frame.
    let mut padded = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x04, 0xAA, 0xBB, 0xFF, 0xFF];
    padded.extend_from_slice(&[0xC2, 0x00, 0x0B, 0x08, 0x02, 0x58, 0x03, 0x20, 0x03, 0x01, 0x22, 0x00]);
    assert_eq!(picture_header(&padded), Some((ArtFormat::Jpeg, 800, 600)));
    let garbage: [&[u8]; 6] =
        [b"GIF89a", b"", b"\xFF\xD8", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2], &png[..20], &small[..30]];
    for garbage in garbage {
        assert_eq!(picture_header(garbage), None, "{garbage:?}");
    }
}

#[test]
fn a_small_cover_file_passes_through_and_a_bigger_one_gets_a_large_picture() {
    let small = jpeg(&smooth(300, 300), 90);
    let pictures = Pictures::from_file(&small);
    assert_eq!(pictures.small.as_ref().map(|a| &a.bytes), Some(&small), "as it is");
    assert_eq!(pictures.small.as_ref().map(|a| a.key.clone()), Some(art_key(&small)));
    assert!(pictures.full.is_none(), "no bigger than the small one");

    let medium = jpeg(&noisy(700, 700, 1), 90);
    assert!((ART_BYTES..=ART_FULL_BYTES).contains(&medium.len()), "{}", medium.len());
    let pictures = Pictures::from_file(&medium);
    let small = pictures.small.expect("a small picture");
    assert!(small.bytes.len() <= ART_BYTES && longest(&small.bytes) <= 360);
    let full = pictures.full.expect("a large picture");
    assert_eq!(full.bytes, medium, "the original, which fits");
    assert_eq!((full.key, full.kind), (art_key(&medium), ArtFormat::Jpeg));
}

#[test]
fn a_big_cover_file_is_encoded_again_under_the_limits() {
    // An uncompressed PNG: over 2 MiB, though only 1000 px wide.
    let heavy = super::super::super::image::encode_png(&smooth(1000, 700)).unwrap();
    assert!(heavy.len() > ART_FULL_BYTES);
    let full = Pictures::from_file(&heavy).full.expect("a large picture");
    assert_eq!(full.kind, ArtFormat::Jpeg);
    assert!(full.bytes.len() <= ART_FULL_BYTES);
    assert_eq!(longest(&full.bytes), 1000);

    // Over 1200 px on its longer side.
    let wide = super::super::super::image::encode_png(&smooth(1600, 120)).unwrap();
    let full = Pictures::from_file(&wide).full.expect("a large picture");
    assert_eq!(picture_header(&full.bytes), Some((ArtFormat::Jpeg, 1200, 90)));
}

#[test]
fn art_files_are_read_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let cover = dir.path().join("cover.jpg");
    std::fs::write(&cover, jpeg(&smooth(64, 64), 80)).unwrap();
    assert!(read_art_file(&cover).is_some());

    let huge = dir.path().join("huge.jpg");
    File::create(&huge).unwrap().set_len(20 * 1024 * 1024).unwrap();
    assert_eq!(read_art_file(&huge), None, "over 16 MiB");
    std::fs::write(dir.path().join("empty.jpg"), b"").unwrap();
    assert_eq!(read_art_file(&dir.path().join("empty.jpg")), None);
    assert_eq!(read_art_file(dir.path()), None, "not a file");
    assert_eq!(read_art_file(&dir.path().join("missing.jpg")), None);
}

#[test]
fn artwork_from_the_network_is_never_passed_on_as_it_came() {
    let small = jpeg(&smooth(300, 300), 90);
    let pictures = Pictures::from_network(&small);
    let art = pictures.small.expect("a small picture");
    assert_ne!(art.bytes, small, "encoded again");
    assert_eq!(longest(&art.bytes), 300);
    assert!(pictures.full.is_none());

    let cover = jpeg(&noisy(640, 480, 2), 90);
    let pictures = Pictures::from_network(&cover);
    assert!(pictures.small.as_ref().is_some_and(|a| longest(&a.bytes) == 360));
    let full = pictures.full.expect("a large picture");
    assert_ne!(full.bytes, cover);
    assert_eq!(picture_header(&full.bytes), Some((ArtFormat::Jpeg, 640, 480)));

    // Not JPEG or PNG, corrupt, or too many pixels for its size: nothing.
    let mut corrupt = small.clone();
    corrupt.truncate(small.len() / 3);
    let mut huge = PNG_SIGNATURE.to_vec();
    huge.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0x4E, 0x20, 0, 0, 0x4E, 0x20]);
    huge.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let refused: [&[u8]; 4] = [b"GIF89a\x01\x00\x01\x00", b"<html></html>", &corrupt, &huge];
    for refused in refused {
        assert!(Pictures::from_network(refused).is_empty());
    }
}

#[test]
fn only_plain_https_urls_are_fetched() {
    for url in [
        "https://i.scdn.co/image/ab67616d0000b273",
        " HTTPS://Example.com/cover.jpg?size=640 ",
        "https://example.com/c.jpg?from=a@b",
    ] {
        assert!(https_art_url(url).is_some(), "{url}");
    }
    let long = format!("https://example.com/{}", "a".repeat(MAX_ART_URL_BYTES));
    for url in [
        "http://example.com/cover.jpg",
        "https://user:secret@example.com/cover.jpg",
        "https://user@example.com/cover.jpg",
        "https:///cover.jpg",
        "https://example.com/a cover.jpg",
        "https://exa\nmple.com/cover.jpg",
        "https://example.com\\@evil/cover.jpg",
        "file:///tmp/cover.jpg",
        "ftp://example.com/cover.jpg",
        "https:",
        long.as_str(),
    ] {
        assert_eq!(https_art_url(url), None, "{url}");
    }
    assert_eq!(fetch_https_art("http://example.com/cover.jpg"), Err("not an https URL"));
}

#[test]
fn curl_is_bounded_and_carries_no_cookies_or_credentials() {
    let args = curl_art_args("https://example.com/cover.jpg");
    assert_eq!(args[0], "-q", "first, so no curlrc is read");
    let pair = |flag: &str, value: &str| args.windows(2).any(|w| w[0] == flag && w[1] == value);
    assert!(pair("--proto", "=https") && pair("--proto-redir", "=https"));
    assert!(pair("--max-redirs", "3") && pair("--max-time", "5"));
    assert!(pair("--max-filesize", &HTTPS_ART_BYTES.to_string()));
    assert!(args.iter().any(|a| a == "--globoff") && args.iter().any(|a| a == "--fail"));
    assert_eq!(&args[args.len() - 2..], ["--", "https://example.com/cover.jpg"]);
    for never in ["-b", "--cookie", "-c", "--cookie-jar", "-n", "--netrc", "-u", "--user", "-k", "--insecure"]
    {
        assert!(!args.iter().any(|a| a == never), "{never}");
    }
}

#[test]
fn failed_artwork_is_tried_again_after_ten_minutes() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn failing(_: &str) -> Result<Vec<u8>, &'static str> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        Err("fetch failed")
    }
    let mut cache = ArtCache::new(store(), failing);
    let start = Instant::now();
    let url = Some("https://example.com/cover.jpg");
    for after in [0, 60, 9 * 60] {
        let art = cache.resolve(url, start + Duration::from_secs(after));
        assert!(art.small.is_none() && art.full.is_none());
        cache.end_state();
    }
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    cache.resolve(url, start + ART_RETRY + Duration::from_secs(1));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);

    let missing = cache.resolve(Some("file:///nonexistent/g7link/cover.jpg"), start);
    assert!(missing.small.is_none());
    for never in ["http://example.com/c.jpg", "data:image/png;base64,AAAA", "https://u:p@example.com/c"] {
        cache.resolve(Some(never), start);
    }
    assert_eq!(CALLS.load(Ordering::SeqCst), 2, "only https URLs are fetched");
}

#[test]
fn large_pictures_are_served_by_key_and_at_most_four_kept() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn covers(url: &str) -> Result<Vec<u8>, &'static str> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        Ok(jpeg(&noisy(480, 480, fnv(url.as_bytes())), 90))
    }
    let full = store();
    let mut cache = ArtCache::new(full, covers);
    let now = Instant::now();
    let urls: Vec<String> = (0..5).map(|n| format!("https://example.com/{n}.jpg")).collect();
    let mut keys = Vec::new();
    for url in &urls {
        let art = cache.resolve(Some(url), now);
        cache.end_state();
        assert!(art.small.is_some());
        let key = art.full.expect("a large picture");
        let (bytes, kind) = lock(full).get(&key).unwrap();
        assert_eq!((kind, longest(&bytes), art_key(&bytes)), (ArtFormat::Jpeg, 480, key.clone()));
        keys.push(key);
    }
    assert_eq!(CALLS.load(Ordering::SeqCst), 5);
    assert_eq!(lock(full).pictures.len(), KEPT_FULL_ART);
    assert!(lock(full).get(&keys[0]).is_none(), "the oldest went");

    // Shown again: still cached, nothing fetched.
    assert_eq!(cache.resolve(Some(&urls[4]), now).full.as_ref(), Some(&keys[4]));
    cache.end_state();
    assert_eq!(CALLS.load(Ordering::SeqCst), 5);
    // Back after a while: its large picture is made again.
    assert_eq!(cache.resolve(Some(&urls[0]), now).full.as_ref(), Some(&keys[0]));
    assert_eq!(CALLS.load(Ordering::SeqCst), 6);
    assert!(lock(full).get(&keys[0]).is_some());
}

#[test]
fn resolves_art_file_url_with_percent_encoding() {
    assert_eq!(
        resolve_art_file_url("file:///path/with%20spaces/cover%231.png"),
        Some(PathBuf::from("/path/with spaces/cover#1.png"))
    );
    assert!(resolve_art_file_url("https://example.com/cover.jpg").is_none());
    assert!(resolve_art_file_url("").is_none());
}
