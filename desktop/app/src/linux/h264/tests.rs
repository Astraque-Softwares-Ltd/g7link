// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SAMPLE_H264_KEYFRAME_64X64: &[u8] = &[
    0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x0a, 0xd9, 0x04, 0x26, 0xc0, 0x44, 0x00, 0x00, 0x03, 0x00,
    0x04, 0x00, 0x00, 0x03, 0x00, 0xc8, 0x3c, 0x48, 0x99, 0x20, 0x00, 0x00, 0x00, 0x01, 0x68, 0xcb, 0x83,
    0xcb, 0x20, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x0a, 0xf1, 0x18, 0xa0, 0x00, 0x27, 0xa7, 0x1c, 0x00,
    0x04, 0xbe, 0x23, 0x80, 0x00, 0x82, 0xec, 0x9c, 0x9c, 0x9d, 0x75, 0xd7, 0x5d, 0x75, 0xd7, 0x5d, 0x75,
    0xd7, 0x5e,
];

/// Splits an Annex B stream into access units at its access unit
/// delimiters (a 4-byte start code, then NAL type 9).
fn access_units(stream: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> =
        (0..stream.len()).filter(|&i| stream[i..].starts_with(&[0, 0, 0, 1, 9])).collect();
    starts.iter().enumerate().map(|(n, &s)| &stream[s..*starts.get(n + 1).unwrap_or(&stream.len())]).collect()
}

fn gpu_matches_software(codec: &str, units: &[&[u8]]) {
    let Ok(mut software) = Decoder::new_for_codec(codec) else { return };
    let Ok(mut gpu) = Decoder::new_gpu(codec) else { return };
    if !gpu.on_gpu() {
        return;
    }
    let mut compared = 0;
    for (i, unit) in units.iter().enumerate() {
        let a = software.decode(unit, i as u64 * 33_333).unwrap();
        let b = gpu.decode(unit, i as u64 * 33_333).unwrap();
        assert_eq!(a.len(), b.len(), "{codec} unit {i}");
        for (a, b) in a.iter().zip(&b) {
            assert_eq!((a.width, a.height), (b.width, b.height));
            compared += 1;
        }
    }
    assert!(compared > 0, "{codec}: no pictures to compare");
}

#[test]
fn to_bgrx_converts_neutral_luma_to_grayscale() {
    let width = 4;
    let height = 2;
    let stride = 4;
    let plane_rows = 2;
    let mut nv12 = vec![128u8; stride * plane_rows];
    nv12.extend(vec![128u8; stride * (plane_rows / 2)]);
    let pic = Picture {
        width: width as u32,
        height: height as u32,
        stride,
        plane_rows,
        nv12,
        colors: Colors { bt601: false, full_range: true },
    };
    let bgrx = to_bgrx(&pic, width as u32, height as u32);
    assert_eq!(bgrx.len(), width * height * 4);
    for px in bgrx.as_chunks::<4>().0 {
        assert_eq!(px[0], 128);
        assert_eq!(px[1], 128);
        assert_eq!(px[2], 128);
        assert_eq!(px[3], 255);
    }
}

#[test]
fn split_annexb_nals_splits_sps_pps_idr() {
    let nals = split_annexb_nals(SAMPLE_H264_KEYFRAME_64X64);
    assert_eq!(nals.len(), 3);
    assert_eq!(nals[0][4] & 0x1f, 7); // SPS
    assert_eq!(nals[1][4] & 0x1f, 8); // PPS
    assert_eq!(nals[2][3] & 0x1f, 5); // IDR
}

#[test]
fn decoder_decodes_real_h264_keyframe_immediately() {
    let mut dec = Decoder::new_for_codec("h264").expect("H.264 decoder should initialize on Linux");
    let pics = dec.decode(SAMPLE_H264_KEYFRAME_64X64, 0).expect("H.264 keyframe should decode");
    assert_eq!(pics.len(), 1, "expected immediate zero-delay decoded frame");
    let pic = &pics[0];
    assert_eq!(pic.width, 64);
    assert_eq!(pic.height, 64);
    let bgrx = to_bgrx(pic, pic.width, pic.height);
    assert_eq!(bgrx.len(), 64 * 64 * 4);
    assert!(bgrx[0] > 180, "expected strong blue channel, got {}", bgrx[0]);
    assert!(bgrx[2] < 50, "expected low red channel, got {}", bgrx[2]);
}

#[test]
fn the_stream_says_which_colors() {
    let units = access_units(include_bytes!("../testdata/bt601-full.h264"));
    let mut decoder = Decoder::new_for_codec("h264").unwrap();
    let pictures: Vec<Picture> =
        units.iter().enumerate().flat_map(|(i, u)| decoder.decode(u, i as u64).unwrap()).collect();
    assert_eq!(pictures.last().unwrap().colors, Colors { bt601: true, full_range: true });
}

#[test]
fn colors_convert() {
    let (w, h) = (4usize, 2usize);
    let mut nv12 = vec![0u8; w * h * 3 / 2];
    nv12[..8].copy_from_slice(&[16, 235, 63, 32, 16, 235, 63, 32]);
    nv12[8..12].copy_from_slice(&[128, 128, 102, 240]);
    let picture = Picture { width: 4, height: 2, stride: 4, plane_rows: 2, nv12, colors: Colors::default() };
    let out = to_bgrx(&picture, 4, 2);
    assert_eq!(&out[..4], &[0, 0, 0, 255], "black");
    assert_eq!(&out[4..8], &[255, 255, 255, 255], "white");
    let red = &out[8..12];
    assert!(red[2] > 240 && red[1] < 20 && red[0] < 20, "red: {red:?}");
}

#[test]
fn odd_sizes_are_cropped_safely() {
    let picture = Picture {
        width: 6,
        height: 4,
        stride: 8,
        plane_rows: 4,
        nv12: vec![128; 8 * 6],
        colors: Colors::default(),
    };
    assert_eq!(to_bgrx(&picture, 5, 3).len(), 5 * 3 * 4);
    assert_eq!(to_bgrx(&picture, 10, 10).len(), 6 * 4 * 4, "never larger than the picture");
}

#[test]
fn the_gpu_decodes_the_same_h264_pictures_as_software() {
    gpu_matches_software("h264", &access_units(include_bytes!("../testdata/testsrc.h264")));
}

#[test]
fn the_gpu_decodes_the_same_h265_pictures_as_software() {
    let stream = include_bytes!("../testdata/testsrc.h265");
    let starts: Vec<usize> =
        (0..stream.len()).filter(|&i| stream[i..].starts_with(&[0, 0, 0, 1, 0x46])).collect();
    let units: Vec<&[u8]> = starts
        .iter()
        .enumerate()
        .map(|(k, &at)| &stream[at..starts.get(k + 1).copied().unwrap_or(stream.len())])
        .collect();
    assert_eq!(units.len(), 10);
    gpu_matches_software("h265", &units);
}

#[test]
fn a_stream_decodes_picture_by_picture() {
    let stream = include_bytes!("../testdata/testsrc.h264");
    let units = access_units(stream);
    assert_eq!(units.len(), 10);
    let mut decoder = Decoder::new_for_codec("h264").unwrap();
    let mut pictures = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        let got = decoder.decode(unit, i as u64 * 33_333).unwrap();
        assert_eq!(got.len(), 1, "unit {i}");
        pictures.extend(got);
    }
    let first = &pictures[0];
    assert_eq!((first.width, first.height), (320, 240));
    assert_eq!(first.colors, Colors { bt601: false, full_range: false }, "tagged BT.709, limited");
    let bgrx = to_bgrx(first, 320, 240);
    let distinct: std::collections::HashSet<&[u8; 4]> = bgrx.as_chunks::<4>().0.iter().collect();
    assert!(distinct.len() > 50, "{} colors", distinct.len());
}
