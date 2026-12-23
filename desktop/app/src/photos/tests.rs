// SPDX-License-Identifier: GPL-3.0-or-later

use g7link_core::{PhotoAlbum, PhotoItem};

use super::{
    full::{FULL_PATIENCE, Full, claim_full},
    save::stage_for_drag_in,
    *,
};

static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn gallery_view_formats_rows_and_prev_dates() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gallery_state(|s| {
        *s = GalleryState {
            status: Status::Ready,
            album: "bucket:1".into(),
            albums: vec![PhotoAlbum {
                id: "bucket:1".into(),
                name: "Camera".into(),
                count: 2,
                cover: Some("media:2".into()),
            }],
            items: vec![
                PhotoItem {
                    id: "media:2".into(),
                    name: "IMG_0002.jpg".into(),
                    date: 1_710_000_000_000,
                    size: 120_000,
                    width: 1920,
                    height: 1080,
                    duration: None,
                    album: Some("bucket:1".into()),
                },
                PhotoItem {
                    id: "video:1".into(),
                    name: "VID_0001.mp4".into(),
                    date: 1_709_900_000_000,
                    size: 4_500_000,
                    width: 1280,
                    height: 720,
                    duration: Some(14_500),
                    album: Some("bucket:1".into()),
                },
            ],
            more: true,
            ..GalleryState::default()
        };
    });

    let v = view();
    assert_eq!(v.status, Status::Ready);
    assert_eq!(v.album, "bucket:1");
    assert!(v.more);
    assert_eq!(v.rows.len(), 2);
    assert_eq!(v.rows[0].id, "media:2");
    assert_eq!(v.rows[0].prev_date, 0);
    assert!(!v.rows[0].is_video);
    assert_eq!(v.rows[1].id, "video:1");
    assert_eq!(v.rows[1].prev_date, 1_710_000_000_000);
    assert!(v.rows[1].is_video);
    assert_eq!(v.rows[1].duration, 14_500);
    gallery_state(|s| *s = GalleryState::default());
}

#[test]
fn a_full_photo_on_its_way_is_fetched_once() {
    let device = DeviceId([7; 32]);
    let mut s = GalleryState { device: Some(device), ..GalleryState::default() };
    let nowhere = |_: DeviceId| None;

    assert_eq!(claim_full(&mut s, "media:1", nowhere), Full::Fetch(device));
    assert_eq!(s.busy_item.as_deref(), Some("media:1"));
    // Copy after pressing the tile waits for the same transfer.
    assert_eq!(claim_full(&mut s, "media:1", nowhere), Full::Coming);
    assert_eq!(claim_full(&mut s, "media:2", nowhere), Full::Fetch(device));

    // One asked for too long ago is asked for again.
    s.fetching_full.insert("media:1".into(), Instant::now() - FULL_PATIENCE);
    assert_eq!(claim_full(&mut s, "media:1", nowhere), Full::Fetch(device));
    assert_eq!(claim_full(&mut s, "media:1", nowhere), Full::Coming);

    let dir = tempfile::tempdir().unwrap();
    let cached = dir.path().join("full.jpg");
    std::fs::write(&cached, b"jpeg").unwrap();
    s.full_files.insert("media:1".into(), cached.clone());
    assert_eq!(claim_full(&mut s, "media:1", nowhere), Full::Here(cached.clone()));
    // Kept by an earlier run.
    assert_eq!(claim_full(&mut s, "media:3", |_| Some(cached.clone())), Full::Here(cached.clone()));
    assert_eq!(s.full_files.get("media:3"), Some(&cached));

    assert_eq!(claim_full(&mut s, "video:4", nowhere), Full::Unavailable);
    s.device = None;
    assert_eq!(claim_full(&mut s, "media:5", nowhere), Full::Unavailable);
}

#[test]
fn free_path_picks_unused_numbered_name() {
    let dir = tempfile::tempdir().unwrap();
    let first = free_path(dir.path(), "IMG_1.jpg");
    assert_eq!(first, dir.path().join("IMG_1.jpg"));
    std::fs::write(&first, b"a").unwrap();

    let second = free_path(dir.path(), "IMG_1.jpg");
    assert_eq!(second, dir.path().join("IMG_1 (2).jpg"));
}

#[test]
fn drag_staging_uses_real_sanitized_filename() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(sanitize_drag_filename("IMG_20261009.jpg", "jpg"), "IMG_20261009.jpg");
    assert_eq!(sanitize_drag_filename("DCIM/Camera/shot:1?.png", "jpg"), "shot_1_.png");
    assert_eq!(sanitize_drag_filename("CON", "jpg"), "_CON.jpg");
    assert_eq!(sanitize_drag_filename("   ", "png"), "photo.png");

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("full-deadbeef.jpg");
    std::fs::write(&src, b"full-res-bytes").unwrap();
    let thumb = dir.path().join("thumb-deadbeef.jpg");
    std::fs::write(&thumb, b"thumb-bytes").unwrap();

    gallery_state(|s| {
        *s = GalleryState {
            items: vec![
                PhotoItem {
                    id: "media:10".into(),
                    name: "IMG_20261009_1422.jpg".into(),
                    date: 1_710_000_000_000,
                    size: 14,
                    width: 4000,
                    height: 3000,
                    duration: None,
                    album: None,
                },
                PhotoItem {
                    id: "media:11".into(),
                    name: "IMG_20261009_1423.jpg".into(),
                    date: 1_710_000_000_000,
                    size: 11,
                    width: 4000,
                    height: 3000,
                    duration: None,
                    album: None,
                },
            ],
            ..GalleryState::default()
        };
        s.full_files.insert("media:10".into(), src.clone());
        s.thumbs.insert("media:11".into(), thumb.clone());
    });

    let drag_dir = dir.path().join("drag");
    let staged_full = stage_for_drag_in("media:10", &drag_dir).expect("staged full");
    assert_eq!(staged_full.file_name().unwrap().to_str().unwrap(), "IMG_20261009_1422.jpg");
    assert_eq!(std::fs::read(&staged_full).unwrap(), b"full-res-bytes");

    let staged_thumb = stage_for_drag_in("media:11", &drag_dir).expect("staged thumb fallback");
    assert_eq!(staged_thumb.file_name().unwrap().to_str().unwrap(), "IMG_20261009_1423 (preview).jpg");
    assert_eq!(std::fs::read(&staged_thumb).unwrap(), b"thumb-bytes");

    gallery_state(|s| *s = GalleryState::default());
}

#[test]
fn scale_10000_photos_in_gallery_sorts_and_queries_smoothly() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let total = 10_000usize;
    let base_date = 1_728_000_000_000i64;
    let albums = vec![
        PhotoAlbum {
            id: "bucket:camera".into(),
            name: "Camera".into(),
            count: 5_000,
            cover: Some("media:0".into()),
        },
        PhotoAlbum {
            id: "bucket:screenshots".into(),
            name: "Screenshots".into(),
            count: 3_000,
            cover: Some("media:1".into()),
        },
        PhotoAlbum {
            id: "bucket:downloads".into(),
            name: "Downloads".into(),
            count: 2_000,
            cover: Some("media:2".into()),
        },
    ];

    let items: Vec<PhotoItem> = (0..total)
        .map(|i| {
            let day_offset = (i as i64 / 50) * 86_400_000;
            let within_day = (i as i64 % 50) * 60_000;
            let date = base_date - day_offset - within_day;
            let is_video = i % 20 == 0;
            let album_id = match i % 10 {
                0..=4 => "bucket:camera",
                5..=7 => "bucket:screenshots",
                _ => "bucket:downloads",
            };
            PhotoItem {
                id: if is_video { format!("video:{i}") } else { format!("media:{i}") },
                name: if is_video { format!("VID_{i:05}.mp4") } else { format!("IMG_{i:05}.jpg") },
                date,
                size: 2_500_000 + (i as u64 * 128),
                width: 4032,
                height: 3024,
                duration: is_video.then_some(15_000),
                album: Some(album_id.into()),
            }
        })
        .collect();

    let start = Instant::now();
    gallery_state(|s| {
        *s = GalleryState {
            status: Status::Ready,
            album: String::new(),
            albums,
            items,
            more: false,
            ..GalleryState::default()
        };
    });

    let v = view();
    let camera_count = v.rows.iter().filter(|r| r.album == "bucket:camera").count();
    let video_count = v.rows.iter().filter(|r| r.is_video).count();
    let day_boundaries = v
        .rows
        .iter()
        .filter(|r| r.prev_date == 0 || (r.prev_date / 86_400_000) != (r.date / 86_400_000))
        .count();
    let elapsed = start.elapsed();

    assert_eq!(v.rows.len(), total);
    assert_eq!(camera_count, 5_000);
    assert_eq!(video_count, 500);
    assert!(day_boundaries >= 200, "expected >= 200 day groups, got {day_boundaries}");
    assert!(
        elapsed < Duration::from_millis(150),
        "10,000-photo gallery view and query took {:?}, expected < 150ms",
        elapsed
    );

    // Clean up the static gallery state so tests stay bounded in memory.
    gallery_state(|s| *s = GalleryState::default());
}
