// SPDX-License-Identifier: GPL-3.0-or-later

use super::files::{format_uri_list, from_file_uri, parse_uri_list, to_file_uri};
use super::read::has_copied_files_mime;
use super::watch::{is_own_private_echo, report_if_changed, seed_initial_clipboard};
use super::windows_formats::{decode_cf_html, decode_cf_rtf};
use super::write::{clipboard_png, qt_png};
use super::*;
use crate::sys::image::Bitmap;

/// Whether a newline-separated list of clipboard MIME targets carries a
/// password-manager or privacy hint.
fn is_secret_mime_list(targets: &str) -> bool {
    targets.lines().any(|line| {
        let t = line.trim();
        t.eq_ignore_ascii_case("x-gnome-privacy-hint")
            || t.eq_ignore_ascii_case("x-kde-passwordManagerHint")
            || t.eq_ignore_ascii_case("ExcludeClipboardContentFromMonitorProcessing")
            || t.eq_ignore_ascii_case("Clipboard Viewer Ignore")
    })
}

#[test]
fn text_offers_carry_rich_types_and_private_hints() {
    let names = |offers: Vec<(String, Vec<u8>)>| offers.into_iter().map(|(m, _)| m).collect::<Vec<_>>();
    let plain = names(super::write::text_offers("hi", None, None, false));
    assert!(plain.contains(&"text/plain;charset=utf-8".to_owned()));
    assert!(!plain.iter().any(|m| is_secret_mime_list(m)));

    let rich = names(super::write::text_offers("hi", Some("<b>hi</b>"), Some("{\\rtf1}"), false));
    assert!(rich.contains(&"text/html".to_owned()) && rich.contains(&"text/rtf".to_owned()));

    // What a password manager marks private stays marked, and carries nothing richer.
    let private = names(super::write::text_offers("pw", Some("<b>pw</b>"), None, true));
    assert!(is_secret_mime_list(&private.join("\n")));
    assert!(!private.contains(&"text/html".to_owned()));
}

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn only_a_private_write_coming_back_keeps_it_wipeable() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = |t: &str| Clip::Text { text: t.into(), html: None, rtf: None };
    assert!(is_own_private_echo("482913", &text("482913")));
    assert!(!is_own_private_echo("482913", &text("something else")));
    assert!(!is_own_private_echo("482913", &Clip::Image(Image::Png(vec![1]))));

    *OWN_PRIVATE_AT.lock().unwrap() = Some(Instant::now());
    assert!(is_own_private_echo("482913", &Clip::Private));
    // A password manager's copy a while later is the user's, not ours.
    *OWN_PRIVATE_AT.lock().unwrap() = Instant::now().checked_sub(OWN_PRIVATE_ECHO * 2);
    assert!(!is_own_private_echo("482913", &Clip::Private));
    *OWN_PRIVATE_AT.lock().unwrap() = None;
}

#[test]
fn cf_html_falls_back_to_markers_when_offsets_invalid() {
    let raw = b"Version:0.9\r\nStartFragment:99999\r\nEndFragment:99999\r\n<html><body><!--StartFragment--><em>fallback</em><!--EndFragment--></body></html>\0";
    assert_eq!(decode_cf_html(raw).as_deref(), Some("<em>fallback</em>"));
}

#[test]
fn cf_rtf_decodes_and_validates_prefix() {
    let rtf = "{\\rtf1\\ansi\\b Hello\\b0}";
    assert_eq!(decode_cf_rtf(format!("{rtf}\0").as_bytes()).as_deref(), Some(rtf));
    assert!(decode_cf_rtf(b"not rtf\0").is_none());
}

#[test]
fn text_and_rich_text_round_trip_and_preserve_last_written_rich() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write("plain clip").expect("write plain");
    assert_eq!(read(), Clip::Text { text: "plain clip".to_string(), html: None, rtf: None });

    let html = "<p><b>Rich</b> clip</p>";
    let rtf = "{\\rtf1\\ansi{\\b Rich} clip}";
    write_rich("Rich clip", Some(html), Some(rtf)).expect("write rich");
    assert_eq!(
        read(),
        Clip::Text {
            text: "Rich clip".to_string(),
            html: Some(html.to_string()),
            rtf: Some(rtf.to_string()),
        }
    );

    // If a clipboard bridge echoes the same plain text without rich MIME
    // formats, LAST_WRITTEN_RICH preserves the HTML and RTF formats.
    write("Rich clip").expect("echo plain text");
    assert_eq!(
        read(),
        Clip::Text {
            text: "Rich clip".to_string(),
            html: Some(html.to_string()),
            rtf: Some(rtf.to_string()),
        }
    );

    // Writing private text marks the clipboard as Private and clears rich state.
    write_private("948271").expect("write private");
    assert_eq!(read(), Clip::Private);
    assert!(LAST_WRITTEN_RICH.lock().unwrap_or_else(|e| e.into_inner()).is_none());
}

#[test]
fn read_for_paste_returns_private_text() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write_private("secret").expect("write_private");
    assert_eq!(read(), Clip::Private);
    assert_eq!(read_for_paste(), Clip::Text { text: "secret".into(), html: None, rtf: None });
}

#[test]
fn image_png_and_bitmap_round_trip_and_update_fingerprint() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bmp = Bitmap { width: 4, height: 4, bgra: [0x42, 0x84, 0xC6, 0xFF].repeat(16) };
    let png = image::encode_png(&bmp).expect("encode png");
    write_image("image/png", &png).expect("write image");
    let read_png = read_image_png().expect("read_image_png");
    let decoded = image::decode(&read_png).expect("decode round-trip png");
    assert_eq!(decoded, bmp);
}

#[test]
fn a_copied_photo_is_known_as_ours_when_read_back() {
    let bmp = Bitmap {
        width: 64,
        height: 48,
        bgra: (0..64 * 48u32)
            .flat_map(|i| [(i % 251) as u8, (i % 61 * 4) as u8, (i / 64 * 5) as u8, 0xFF])
            .collect(),
    };
    let jpeg = image::encode_jpeg(&bmp, 90).expect("encode jpeg");
    // Decoded once by Qt: a compressed PNG, and the fingerprint the
    // watcher gets when it reads that PNG back, so it isn't sent on as
    // a new copy.
    let (png, pixels) = clipboard_png("image/jpeg", &jpeg, true).expect("a PNG through Qt");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(fingerprint(&Clip::Image(Image::Png(png))), Some(Fingerprint::Image(pixels)));
    // Without Qt, the same holds for the PNG this module stores.
    let (stored, pixels) = clipboard_png("image/jpeg", &jpeg, false).expect("a stored PNG");
    assert_eq!(fingerprint(&Clip::Image(Image::Png(stored))), Some(Fingerprint::Image(pixels)));
    // A PNG goes as it is.
    let as_is = image::encode_png(&bmp).expect("encode png");
    assert_eq!(clipboard_png("image/png", &as_is, true).map(|(png, _)| png == as_is), Ok(true));
    // Qt's pixels are this module's bytes, in the same order (B, G, R, A).
    let (_, through_qt) = qt_png(&as_is, true).expect("Qt reads a PNG");
    assert_eq!(through_qt, fnv(&bmp.bgra));
    assert!(clipboard_png("image/jpeg", b"not an image", true).is_err());
}

#[test]
fn file_uri_encoding_and_write_read_files_round_trip() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from("/path/with spaces/doc #1 (final).pdf");
    let uri = to_file_uri(&path);
    assert_eq!(uri, "file:///path/with%20spaces/doc%20%231%20%28final%29.pdf");
    assert_eq!(from_file_uri(&uri), Some(path.clone()));
    assert_eq!(
        from_file_uri("file://localhost/home/alice/notes%202.txt"),
        Some(PathBuf::from("/home/alice/notes 2.txt"))
    );
    assert_eq!(from_file_uri("# comment line"), None);

    let paths = vec![PathBuf::from("/tmp/g7link_a.txt"), PathBuf::from("/tmp/g7link dir/b café.png")];
    let list = format_uri_list(&paths);
    assert_eq!(parse_uri_list(&list), paths);

    assert!(!write_files(&[]));
    assert!(write_files(&paths));
    assert_eq!(read_files(), Some(paths));
}

#[test]
fn loop_prevention_fingerprint_deduplicates_writes_and_copies() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write("from phone").expect("write from phone");

    // Because write() updated LAST_REPORTED, report_if_changed() must not
    // echo "from phone" back to the phone (even with CRLF differences).
    let mut reported = Vec::new();
    assert!(!report_if_changed(Clip::Text { text: "from phone\r\n".into(), html: None, rtf: None }, |c| {
        reported.push(c)
    }));
    let _ = write("from phone");
    assert!(!report_if_changed(Clip::Text { text: "from phone".into(), html: None, rtf: None }, |c| {
        reported.push(c)
    }));
    assert!(reported.is_empty());

    // When new user content appears on the PC, it is reported exactly once.
    let user_clip = Clip::Text { text: "copied on PC".into(), html: None, rtf: None };
    assert!(report_if_changed(user_clip.clone(), |c| reported.push(c)));
    assert!(!report_if_changed(user_clip, |c| reported.push(c)));
    assert_eq!(reported.len(), 1);

    // Pre-existing clipboard contents when start() runs must be seeded into
    // LAST_REPORTED so the first clipboard event does not send stale content.
    *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) =
        Clip::Text { text: "already on clipboard before launch".into(), html: None, rtf: None };
    *LAST_REPORTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    seed_initial_clipboard();
    assert!(!report_if_changed(read(), |c| reported.push(c)));
    assert_eq!(reported.len(), 1);
}

#[test]
fn password_manager_mime_hint_detection() {
    let normal_targets = "TIMESTAMP\nTARGETS\ntext/plain\ntext/plain;charset=utf-8\n";
    assert!(!is_secret_mime_list(normal_targets));

    let kde_targets = "TARGETS\nx-kde-passwordManagerHint\ntext/plain\n";
    assert!(is_secret_mime_list(kde_targets));
    assert!(is_kde_secret_value(b"secret\n"));
    assert!(is_kde_secret_value(b"secret\0"));
    assert!(!is_kde_secret_value(b"public"));

    let gnome_targets = "text/plain\nx-gnome-privacy-hint\n";
    assert!(is_secret_mime_list(gnome_targets));
}

#[test]
fn copied_files_uri_list_is_not_treated_as_text_clip() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let targets = "text/plain\ntext/uri-list\n";
    assert!(has_copied_files_mime(targets));
    let gnome_targets = "x-special/gnome-copied-files\nUTF8_STRING\n";
    assert!(has_copied_files_mime(gnome_targets));

    assert!(is_copied_file_uri_text(
        "file:///home/jochen/Downloads/G7Link/PXL_20261016_130349832.MP.jpg\r\n"
    ));
    assert!(is_copied_file_uri_text(
        "copy\nfile:///home/jochen/Downloads/G7Link/PXL_20261016_130349832.MP.jpg"
    ));
    assert!(!is_copied_file_uri_text("Check out file:///tmp/a.txt and https://example.com"));

    // After write_files, read() must return Clip::Empty (so send_now falls through to
    // read_files() and the background watcher never echoes file:///... as text).
    let paths = vec![PathBuf::from("/home/jochen/Downloads/G7Link/PXL_20261016_130349832.MP.jpg")];
    assert!(write_files(&paths));
    assert_eq!(read(), Clip::Empty);
    let mut reported = Vec::new();
    assert!(!report_if_changed(
        Clip::Text {
            text: "file:///home/jochen/Downloads/G7Link/PXL_20261016_130349832.MP.jpg".into(),
            html: None,
            rtf: None,
        },
        |c| reported.push(c)
    ));
    assert!(reported.is_empty());
}

fn print(text: &str) -> Fingerprint {
    fingerprint(&Clip::Text { text: text.into(), html: None, rtf: None }).unwrap()
}

#[test]
fn old_pc_text_seen_after_a_write_that_went_nowhere_isnt_a_new_copy() {
    let (phone, old, other) = (print("from the phone"), print("old on the PC"), print("copied now"));
    // The phone's text is what we last wrote; the PC still shows its old text.
    assert_eq!(classify(&old, Some(&phone), Some(&old)), Seen::Stale);
    // Something really copied since still goes.
    assert_eq!(classify(&other, Some(&phone), Some(&old)), Seen::New);
    // The write landed after all.
    assert_eq!(classify(&phone, Some(&phone), Some(&old)), Seen::Same);
    // Elsewhere nothing's stale, so copying the old text again goes too.
    assert_eq!(classify(&old, Some(&phone), None), Seen::New);
}
