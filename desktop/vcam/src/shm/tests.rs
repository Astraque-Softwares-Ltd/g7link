// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn nv12_fit_preserves_uv_pairs_and_neutral_letterbox() {
    let mut src = vec![90; 160 * 120 * 3 / 2];
    for pair in src[160 * 120..].as_chunks_mut::<2>().0 {
        pair.copy_from_slice(&[32, 224]);
    }
    let mut dst = vec![0; 320 * 180 * 3 / 2];
    assert!(fit_nv12_aspect(&src, 160, 120, &mut dst, 320, 180));
    assert_eq!(dst[0], 16);
    assert_eq!(dst[40], 90);
    let uv = 320 * 180;
    assert_eq!(&dst[uv..uv + 2], &[128, 128]);
    assert_eq!(&dst[uv + 40..uv + 42], &[32, 224]);
    assert!(!fit_nv12_aspect(&src, 161, 120, &mut dst, 320, 180));
    assert!(!fit_nv12_aspect(&src, u32::MAX, u32::MAX, &mut dst, 320, 180));
}

#[test]
fn a_busy_writer_keeps_the_last_complete_live_frame() {
    let name = format!("vcam_read_cache_{}_busy", std::process::id());
    let mapping = SharedFrameMapping::open_or_create(&name).unwrap();
    let first = vec![42u8; 160 * 120 * 4];
    let second = vec![99u8; 160 * 120 * 4];
    let mut output = vec![0u8; first.len()];
    mapping.write_frame("Pixel", 160, 120, 123, &first, false);
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (true, 123));
    assert_eq!(output, first);

    // Deterministically hold the writer in the middle of its next update.
    let seq = mapping.header().seq.load(Ordering::Acquire);
    mapping.header().seq.store(seq + 1, Ordering::Release);
    output.fill(0);
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (true, 123));
    assert_eq!(output, first, "writer contention must not flash the idle card");

    mapping.write_frame("Pixel", 160, 120, 456, &second, false);
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (true, 456));
    assert_eq!(output, second);

    mapping.set_idle("Pixel");
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (false, 0));
    assert_ne!(output, second, "an explicit stop must still show the idle card");

    mapping.header().active.store(1, Ordering::Release);
    let seq = mapping.header().seq.load(Ordering::Acquire);
    mapping.header().seq.store(seq + 1, Ordering::Release);
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (false, 0));
    assert_ne!(output, second, "an idle transition must clear the cached live frame");
}

#[test]
fn a_frame_is_known_by_its_timestamp_before_its_pixels_are_read() {
    let name = format!("vcam_read_cache_{}_timestamp", std::process::id());
    let mapping = SharedFrameMapping::open_or_create(&name).unwrap();
    assert_eq!(mapping.live_timestamp(), None);
    mapping.write_frame("Pixel", 160, 120, 123, &vec![42u8; 160 * 120 * 4], false);
    assert_eq!(mapping.live_timestamp(), Some(123));

    let seq = mapping.header().seq.load(Ordering::Acquire);
    mapping.header().seq.store(seq + 1, Ordering::Release);
    assert_eq!(mapping.live_timestamp(), None, "a busy writer's frame isn't known yet");
    mapping.header().seq.store(seq + 2, Ordering::Release);
    assert_eq!(mapping.live_timestamp(), Some(123));

    mapping.set_idle("Pixel");
    assert_eq!(mapping.live_timestamp(), None);
}

#[test]
fn busy_reads_do_not_reuse_a_frame_at_different_dimensions() {
    let name = format!("vcam_read_cache_{}_resize", std::process::id());
    let mapping = SharedFrameMapping::open_or_create(&name).unwrap();
    mapping.write_frame("Pixel", 160, 120, 123, &vec![42u8; 160 * 120 * 4], false);
    let mut output = vec![0u8; 160 * 120 * 4];
    assert_eq!(mapping.read_bgrx(160, 120, &mut output), (true, 123));
    let seq = mapping.header().seq.load(Ordering::Acquire);
    mapping.header().seq.store(seq + 1, Ordering::Release);
    assert_eq!(mapping.read_bgrx(120, 160, &mut output), (false, 0));
}

#[test]
fn the_camera_always_gets_a_mapping_and_the_app_finds_it() {
    // Use a private mapping so this test cannot overwrite an active webcam.
    let name = format!("vcam_mapping_test_{}", std::process::id());
    let camera = SharedFrameMapping::for_camera(&name).unwrap();
    camera.set_idle("Pixel 9");
    let app = SharedFrameMapping::open_existing(&name).unwrap();
    assert_eq!(app.load_phone_name(), "Pixel 9");
}

#[test]
fn opening_a_missing_mapping_fails() {
    let name = format!("vcam_missing_{}", std::process::id());
    assert!(SharedFrameMapping::open_existing(&name).is_err());
}

#[test]
fn placeholder_renders_mark_and_antialiased_figtree_text() {
    let (w, h) = (1280u32, 720u32);
    let mut frame = vec![0u8; (w * h * 4) as usize];
    render_placeholder_bgrx(&mut frame, w, h, "Pixel 9");
    // Corner pixel is dark neutral background (#111318 -> BGR 0x18, 0x13, 0x11).
    assert_eq!(&frame[0..4], &[0x18, 0x13, 0x11, 0xFF]);
    // Center card contains the honey mark (#8A5100 -> BGR 0x00, 0x51, 0x8A) and anti-aliased text.
    let has_honey_mark = frame
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[0] == 0x00 && px[1] == 0x51 && px[2] == 0x8A && px[3] == 0xFF);
    assert!(has_honey_mark, "placeholder should include the G7 Link honey mark");
    let has_text_ink = frame.as_chunks::<4>().0.iter().any(|px| px[0] > 0xD0 && px[1] > 0xD0 && px[2] > 0xD0);
    assert!(has_text_ink, "placeholder should include bright headline text ink");
}

#[test]
fn supports_4k_uhd_frame_dimensions_and_mapping_v2() {
    assert_eq!(MAX_WIDTH, 3840);
    assert_eq!(MAX_HEIGHT, 2160);
    assert_eq!(MAX_FRAME_BYTES, 3840 * 2160 * 4);
    assert!(DEFAULT_MAPPING_NAME.ends_with("_v2"));
    assert!(LOCAL_MAPPING_NAME.ends_with("_v2"));
}

#[test]
#[allow(unsafe_code)]
fn unix_shm_enforces_owner_only_permissions_and_uid_scope() {
    use std::os::unix::fs::MetadataExt;
    let name = format!("vcam_perm_test_{}", std::process::id());
    let path = unix_shm_path(&name);
    let uid = unsafe { libc::geteuid() };
    assert!(
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with(&format!("g7link_shm_{uid}_")))
    );
    let _mapping = SharedFrameMapping::open_or_create(&name).expect("create mapping");
    let meta = std::fs::symlink_metadata(&path).expect("shm file metadata");
    assert_eq!(meta.uid(), uid);
    assert_eq!(meta.mode() & 0o777, 0o600);
    let _ = std::fs::remove_file(&path);
}
