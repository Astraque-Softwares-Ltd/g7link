// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn merge_sps_pps_updates_each_parameter_set_in_place() {
    let mut buf = Vec::new();
    let sps1 = [0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1F];
    let pps1 = [0x00, 0x00, 0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80];
    merge_sps_pps(&mut buf, &sps1);
    assert_eq!(buf, sps1);

    merge_sps_pps(&mut buf, &pps1);
    let mut expected = Vec::new();
    expected.extend_from_slice(&sps1);
    expected.extend_from_slice(&pps1);
    assert_eq!(buf, expected);

    // Updating PPS alone preserves existing SPS and replaces PPS.
    let pps2 = [0x00, 0x00, 0x01, 0x68, 0xDE, 0xAD, 0xBE];
    merge_sps_pps(&mut buf, &pps2);
    let mut expected2 = Vec::new();
    expected2.extend_from_slice(&sps1);
    expected2.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x68, 0xDE, 0xAD, 0xBE]);
    assert_eq!(buf, expected2);

    // Slice NAL without SPS/PPS leaves `buf` untouched.
    let idr = [0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84];
    merge_sps_pps(&mut buf, &idr);
    assert_eq!(buf, expected2);
}

#[test]
fn has_idr_slice_detects_keyframe_nal() {
    let idr = [0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84];
    let non_idr = [0x00, 0x00, 0x00, 0x01, 0x41, 0x9A, 0x22];
    assert!(has_idr_slice(&idr));
    assert!(!has_idr_slice(&non_idr));
}

#[test]
fn is_parameter_only_ignores_slice_packets() {
    let params =
        [0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1F, 0x00, 0x00, 0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80];
    let with_slice =
        [0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1F, 0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84];
    assert!(is_parameter_only(&params));
    assert!(!is_parameter_only(&with_slice));
    assert!(!is_parameter_only(&[]));
}

#[test]
fn local_timestamp_filename_has_expected_shape() {
    let name = local_timestamp_filename("Recording", "mp4");
    assert!(name.starts_with("Recording "), "unexpected filename: {name}");
    assert!(name.ends_with(".mp4"), "unexpected filename: {name}");
    // "Recording YYYY-MM-DD HH.MM.SS.mp4" -> length 33
    assert_eq!(name.len(), "Recording 2026-10-16 19.40.00.mp4".len());
}

#[test]
fn recorder_writes_playable_mp4_from_synthetic_h264() {
    let dir = tempfile::tempdir().unwrap();
    let mp4_path = dir.path().join("synthetic.mp4");

    let mut rec = MirrorRecorder::new(mp4_path.clone(), 320, 240, 30, None);
    let sps_pps = [
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0x01, 0x40, 0x16, 0xEC, 0x04, 0x40, 0x00, 0x00,
        0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80,
    ];
    rec.on_packet(false, 0, &sps_pps).unwrap();

    // Pre-keyframe P-slice is ignored until first keyframe arrives.
    let p_slice = [0x00, 0x00, 0x00, 0x01, 0x41, 0x9A, 0x24, 0x6C, 0x88];
    rec.on_packet(false, 10_000, &p_slice).unwrap();

    let mut idr = vec![0x00, 0x00, 0x00, 0x01, 0x65];
    idr.extend_from_slice(&[0x88u8; 64]);
    rec.on_packet(true, 33_333, &idr).unwrap();
    rec.on_packet(false, 66_666, &p_slice).unwrap();
    rec.on_packet(false, 100_000, &p_slice).unwrap();

    let saved = rec.finish().unwrap();
    assert_eq!(saved, mp4_path);
    let bytes = fs::read(&saved).unwrap();
    assert!(bytes.len() > 256, "unexpectedly small MP4: {} B", bytes.len());
    assert_eq!(&bytes[4..8], b"ftyp");
    assert!(contains_subslice(&bytes, b"moov"), "missing moov box");
    assert!(contains_subslice(&bytes, b"mdat"), "missing mdat box");
    assert!(contains_subslice(&bytes, b"avc1"), "missing avc1 sample entry");
    assert!(contains_subslice(&bytes, b"avcC"), "missing avcC config box");
}

#[cfg(linux_ffmpeg_video)]
#[test]
fn recorder_muxes_aac_audio_track_without_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    let mp4_path = dir.path().join("synthetic_with_audio.mp4");

    // 0.25 seconds of 48 kHz stereo s16le 440 Hz sine wave (12,000 stereo frames = 48,000 bytes).
    let mut pcm_bytes = Vec::with_capacity(12_000 * 4);
    for i in 0..12_000 {
        let t = i as f32 / 48_000.0;
        let s = ((t * 440.0 * std::f32::consts::TAU).sin() * 12_000.0) as i16;
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }

    let encoded = encode_pcm_to_aac(48_000, 2, &pcm_bytes[..])
        .expect("in-process libavcodec AAC encoder should encode PCM");
    assert_eq!(encoded.sample_rate, 48_000);
    assert_eq!(encoded.channels, 2);
    assert!(!encoded.frame_sizes.is_empty());
    assert!(!encoded.payload.is_empty());

    let mut rec = MirrorRecorder::new(mp4_path.clone(), 320, 240, 30, Some((48_000, 2)));
    let sps_pps = [
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0x01, 0x40, 0x16, 0xEC, 0x04, 0x40, 0x00, 0x00,
        0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80,
    ];
    rec.on_packet(false, 0, &sps_pps).unwrap();
    let mut idr = vec![0x00, 0x00, 0x00, 0x01, 0x65];
    idr.extend_from_slice(&[0x88u8; 64]);
    rec.on_packet(true, 33_333, &idr).unwrap();
    rec.on_audio(0, &pcm_bytes).unwrap();

    let saved = rec.finish().unwrap();
    let bytes = fs::read(&saved).unwrap();
    assert!(contains_subslice(&bytes, b"avc1"), "missing video avc1 sample entry");
    assert!(contains_subslice(&bytes, b"mp4a"), "missing audio mp4a sample entry");
    assert!(contains_subslice(&bytes, b"esds"), "missing audio esds descriptor box");
    assert!(contains_subslice(&bytes, b"soun"), "missing soun handler box");
}

#[test]
fn recorder_keeps_sound_on_disk_in_order_and_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut silent = MirrorRecorder::new(dir.path().join("silent.mp4"), 320, 240, 30, None);
    silent.on_audio(0, &[1, 2, 3, 4]).unwrap();
    assert!(!silent.audio_tmp_path.exists(), "sound kept for a recording without sound");

    let mut rec = MirrorRecorder::new(dir.path().join("sound.mp4"), 320, 240, 30, Some((48_000, 2)));
    let pcm: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    // Packet sizes that split samples and frames.
    for chunk in pcm.chunks(997) {
        rec.on_audio(0, chunk).unwrap();
    }
    assert_eq!(rec.audio_bytes, pcm.len() as u64);
    assert_eq!(fs::read(&rec.audio_tmp_path).unwrap(), pcm);
    let tmp = rec.audio_tmp_path.clone();
    drop(rec);
    assert!(!tmp.exists(), "the temporary sound file outlived the recorder");
}

#[cfg(linux_ffmpeg_video)]
#[test]
fn recorder_encodes_sound_that_arrived_in_many_packets() {
    let dir = tempfile::tempdir().unwrap();
    let mp4_path = dir.path().join("many_packets.mp4");

    // One second of 48 kHz stereo: several encoder slices.
    let mut pcm_bytes = Vec::with_capacity(48_000 * 4);
    for i in 0..48_000 {
        let t = i as f32 / 48_000.0;
        let s = ((t * 440.0 * std::f32::consts::TAU).sin() * 12_000.0) as i16;
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    let whole = encode_pcm_to_aac(48_000, 2, &pcm_bytes[..]).expect("AAC from the whole PCM");

    let mut rec = MirrorRecorder::new(mp4_path, 320, 240, 30, Some((48_000, 2)));
    let sps_pps = [
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0x01, 0x40, 0x16, 0xEC, 0x04, 0x40, 0x00, 0x00,
        0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80,
    ];
    rec.on_packet(false, 0, &sps_pps).unwrap();
    let mut idr = vec![0x00, 0x00, 0x00, 0x01, 0x65];
    idr.extend_from_slice(&[0x88u8; 64]);
    rec.on_packet(true, 33_333, &idr).unwrap();
    let tmp = rec.audio_tmp_path.clone();
    for chunk in pcm_bytes.chunks(1_001) {
        rec.on_audio(0, chunk).unwrap();
    }

    let saved = rec.finish().unwrap();
    let bytes = fs::read(&saved).unwrap();
    assert!(contains_subslice(&bytes, &whole.payload), "the sound differs from encoding it in one go");
    assert!(!tmp.exists(), "the temporary sound file outlived the recording");
}
