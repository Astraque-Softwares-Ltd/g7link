// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_square_is_cut_from_the_middle() {
    // 4 x 2: columns 0..4 hold their index in every channel.
    let bgra = (0..2).flat_map(|_| (0..4u8).flat_map(|x| [x; 4])).collect();
    let square = crop_square(&Bitmap { width: 4, height: 2, bgra });
    assert_eq!((square.width, square.height), (2, 2));
    assert_eq!(square.bgra, [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 2, 2, 2, 2]);
    // A tall one keeps its middle rows.
    let bgra = [[0u8; 4], [9; 4], [0; 4]].concat();
    let tall = crop_square(&Bitmap { width: 1, height: 3, bgra });
    assert_eq!(tall.bgra, [9; 4]);
}

fn sample_bitmap(width: u32, height: u32) -> Bitmap {
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            bgra.push((x * 17) as u8);
            bgra.push((y * 31) as u8);
            bgra.push(((x + y) * 13) as u8);
            bgra.push(0xFF);
        }
    }
    Bitmap { width, height, bgra }
}

#[test]
fn png_round_trip_preserves_dimensions_and_pixels() {
    let original = sample_bitmap(16, 12);
    let png = encode_png(&original).expect("encode_png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let decoded = decode(&png).expect("decode png");
    assert_eq!(decoded, original);
}

#[test]
fn jpeg_encode_and_decode_round_trips_solid_color() {
    let mut bgra = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        bgra.extend_from_slice(&[40, 120, 220, 255]); // B=40, G=120, R=220
    }
    let original = Bitmap { width: 16, height: 16, bgra };
    let jpeg = encode_jpeg(&original, 90).expect("encode_jpeg");
    assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
    assert!(jpeg.ends_with(&[0xFF, 0xD9]));

    let decoded = decode(&jpeg).expect("decode jpeg");
    assert_eq!(decoded.width, 16);
    assert_eq!(decoded.height, 16);
    assert!(decoded.bgra[0].abs_diff(40) <= 8);
    assert!(decoded.bgra[1].abs_diff(120) <= 8);
    assert!(decoded.bgra[2].abs_diff(220) <= 8);
    assert_eq!(decoded.bgra[3], 255);
}

#[test]
fn a_jpeg_keeps_what_is_in_the_picture() {
    // Light with a dark box, whose edges lie inside the blocks of 8, and a
    // slope of colour below it.
    let (width, height) = (48u32, 40u32);
    let bgra = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| match (x, y) {
            (11..=29, 5..=18) => [30, 20, 25, 255],
            (_, 24..) => [(x * 5) as u8, (y * 6) as u8, 90, 255],
            _ => [225, 240, 242, 255],
        })
        .collect();
    let original = Bitmap { width, height, bgra };
    let decoded = decode(&encode_jpeg(&original, 90).expect("encoded")).expect("decoded");
    let off = |(a, b): (&u8, &u8)| u32::from(a.abs_diff(*b));
    let sum: u32 = original.bgra.iter().zip(&decoded.bgra).map(off).sum();
    let mean = f64::from(sum) / f64::from(width * height * 3);
    assert!(mean < 3.0, "{mean}");
}

#[test]
fn scale_to_shrinks_oversized_and_keeps_small() {
    let small = sample_bitmap(32, 24);
    assert_eq!(scale_to(&small, 64), small);

    let large = sample_bitmap(200, 100);
    let scaled = scale_to(&large, 50);
    assert_eq!(scaled.width, 50);
    assert_eq!(scaled.height, 25);
}

#[test]
fn a_thumbnail_is_made_from_a_picture_scaled_as_its_read() {
    let png = encode_png(&sample_bitmap(40, 20)).unwrap();
    let small = decode_small(&png, 10).unwrap();
    assert_eq!((small.width, small.height), (20, 10), "covers a square of that side");
    let same = decode_small(&png, 30).unwrap();
    assert_eq!((same.width, same.height), (40, 20), "never enlarged");
}

#[test]
fn a_jpeg_claiming_a_huge_size_is_refused_before_allocating() {
    assert!(fits(10_000, 10_000));
    assert!(!fits(10_001, 10_000));
    assert!(!fits(65_535, 65_535));
    // SOF0 claiming 65535 x 65535, three components, then SOS.
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0x03];
    jpeg.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    jpeg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x0C, 0x03, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    assert!(decode_baseline_jpeg(&jpeg).is_none());
}

#[test]
fn decode_rejects_empty_and_garbage_input() {
    assert!(decode(&[]).is_err());
    assert!(decode(b"not an image").is_err());
    assert!(bmp_from_dib(&[0u8; 12]).is_none());
}

#[test]
fn decode_reads_a_compressed_png_without_ffmpeg() {
    // 3x2 RGBA, zlib level 9 (fixed Huffman blocks, not stored ones).
    const PNG: [u8; 88] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00,
        0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x9d, 0x74, 0x66, 0x1a, 0x00,
        0x00, 0x00, 0x1f, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x0c, 0x19,
        0xfe, 0x37, 0x30, 0x70, 0x89, 0xc8, 0xfd, 0x3f, 0x91, 0x62, 0xc4, 0xc0, 0xc8, 0xc4, 0xfc, 0x1f, 0x00,
        0x81, 0x64, 0x09, 0x1a, 0x94, 0x68, 0x16, 0x5b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
        0x42, 0x60, 0x82,
    ];
    assert!(decode_stored_png(&PNG).is_none(), "the test image must need a real inflater");
    let decoded = decode_with_qt(&PNG, 0).expect("Qt decodes a compressed PNG");
    assert_eq!((decoded.width, decoded.height), (3, 2));
    // BGRA: red, then the half-transparent blue pixel.
    assert_eq!(&decoded.bgra[0..4], &[0, 0, 255, 255]);
    assert_eq!(&decoded.bgra[8..12], &[255, 0, 0, 128]);
}

#[test]
fn ffmpeg_reads_a_picture_but_not_a_list_of_other_files() {
    if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let png = encode_png(&sample_bitmap(4, 3)).unwrap();
    let decoded = decode_with_ffmpeg(&png).expect("ffmpeg decodes a PNG");
    assert_eq!((decoded.width, decoded.height), (4, 3));

    // A concat list naming a local picture must not be followed.
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("secret.png");
    std::fs::write(&picture, &png).unwrap();
    let list = format!("ffconcat version 1.0\nfile '{}'\n", picture.display());
    assert!(decode_with_ffmpeg(list.as_bytes()).is_none());
}

#[test]
fn decode_handles_420_subsampled_camera_jpeg() {
    let out = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x2878dc:s=32x24:d=1",
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "-pix_fmt",
            "yuvj420p",
            "pipe:1",
        ])
        .output();
    let Ok(out) = out else { return };
    if !out.status.success() || out.stdout.is_empty() {
        return;
    }
    let decoded = decode(&out.stdout).expect("decode 4:2:0 camera jpeg");
    assert_eq!(decoded.width, 32);
    assert_eq!(decoded.height, 24);
    assert_eq!(decoded.bgra[3], 255);
}
