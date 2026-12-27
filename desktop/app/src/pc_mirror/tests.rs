// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use super::encoder::{Codec, has_h264_idr, has_h265_irap, has_h265_parameters, new_pc_encoder};
use super::openh264::OpenH264Encoder;
use super::pacing::{FrameGate, FrameSlot, Next, monotonic_us, p50_p95, percentile_ms};
use super::pixels::{bgra_to_nv12_padded, scale_bgra};
use super::portal::{
    caps_size, create_options, is_gone, probe_args, read_restore_token, save_restore_token, select_options,
};
use super::screencast::{phone_ask, pipeline_args};
use super::size::{
    MAX_BITRATE, MAX_EDGE, MIN_BITRATE, SAVER_BITRATE, SHARP_MAX_BITRATE, StreamSize, bitrate_floor,
    bitrate_for, stream_bitrate,
};
use super::*;

#[test]
fn the_screen_choice_survives_a_restart_privately() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("token");
    assert_eq!(read_restore_token(&path), None);
    save_restore_token(&path, "first").unwrap();
    assert_eq!(read_restore_token(&path).as_deref(), Some("first"));
    save_restore_token(&path, "second").unwrap();
    assert_eq!(read_restore_token(&path).as_deref(), Some("second"));
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::write(&path, "  ").unwrap();
    assert_eq!(read_restore_token(&path), None);
}

#[test]
fn the_phone_features_ask_the_portal_for_what_they_always_did() {
    use zbus::zvariant::Value;
    let pid = std::process::id();
    let ask = phone_ask(2, "/nowhere/token".into());
    let created = create_options(&ask);
    assert_eq!(created.len(), 2);
    assert_eq!(created["handle_token"], Value::from(format!("g7link_sc_req1_{pid}")));
    assert_eq!(created["session_handle_token"], Value::from(format!("g7link_sc_sess_{pid}")));
    let selected = select_options(&ask, Some("earlier"));
    assert_eq!(selected.len(), 6);
    assert_eq!(selected["handle_token"], Value::from(format!("g7link_sc_req2_{pid}")));
    assert_eq!(selected["types"], Value::from(1u32));
    assert_eq!(selected["multiple"], Value::from(false));
    assert_eq!(selected["cursor_mode"], Value::from(2u32));
    assert_eq!(selected["persist_mode"], Value::from(2u32));
    assert_eq!(selected["restore_token"], Value::from("earlier"));
    assert!(!select_options(&ask, None).contains_key("restore_token"));
    assert_eq!(ask.names.requests[2], format!("g7link_sc_req3_{pid}"));
}

#[test]
fn a_session_is_gone_only_when_the_bus_says_so() {
    assert!(is_gone("org.freedesktop.DBus.Error.UnknownObject"));
    assert!(is_gone("org.freedesktop.DBus.Error.UnknownMethod"));
    assert!(!is_gone("org.freedesktop.DBus.Error.NoReply"));
    assert!(!is_gone("org.freedesktop.DBus.Error.AccessDenied"));
}

#[test]
fn recordings_take_the_screen_at_any_size() {
    // One row: red, then blue.
    let src = [0, 0, 255, 255, 255, 0, 0, 255];
    let mut dst = Vec::new();
    assert!(scale_bgra(&src, 2, 1, 4, 2, &mut dst));
    assert_eq!(dst.len(), 4 * 2 * 4);
    assert_eq!(dst[..8], [0, 0, 255, 255, 0, 0, 255, 255], "red, twice");
    assert_eq!(dst[24..], [255, 0, 0, 255, 255, 0, 0, 255], "blue, twice, a row down");
    assert!(scale_bgra(&src, 2, 1, 2, 1, &mut dst));
    assert_eq!(dst, src);
    assert!(!scale_bgra(&src, 3, 1, 2, 1, &mut dst), "too short for its size");
    assert!(!scale_bgra(&src, 2, 1, 0, 1, &mut dst));
}

#[test]
fn wayland_capture_reads_the_stream_through_the_portal_connection() {
    let args = pipeline_args(57, 1280, 720);
    assert_eq!(args[1], "pipewiresrc");
    assert!(args.contains(&"fd=3".to_owned()), "the portal's PipeWire connection, as fd 3");
    assert!(args.contains(&"path=57".to_owned()));
    assert!(args.contains(&"video/x-raw,format=BGRx,width=1280,height=720".to_owned()));
    assert_eq!(args.last().map(String::as_str), Some("fd=1"));
}

#[test]
fn computes_target_dimensions_and_nv12() {
    let (w, h) = target_dimensions(1920, 1080, 1280);
    assert_eq!((w % 2, h % 2), (0, 0));
    let bgra = vec![128u8; (w as usize) * (h as usize) * 4];
    let mut nv12 = Vec::new();
    bgra_to_nv12(&bgra, w as usize, h as usize, &mut nv12);
    assert_eq!(nv12.len(), (w as usize) * (h as usize) * 3 / 2);
}

#[test]
fn the_screen_goes_at_its_own_size() {
    // Not rounded to a block size, as it was (1360 x 768): every pixel resampled.
    assert_eq!(target_dimensions(1366, 768, MAX_EDGE), (1366, 768));
    assert_eq!(target_dimensions(1920, 1080, MAX_EDGE), (1920, 1080));
    assert_eq!(target_dimensions(2560, 1440, MAX_EDGE), (2560, 1440));
    assert_eq!(target_dimensions(2560, 1600, MAX_EDGE), (2560, 1600));
    assert_eq!(target_dimensions(1440, 2560, MAX_EDGE), (1440, 2560), "a monitor on its side");
    assert_eq!(target_dimensions(800, 600, MAX_EDGE), (800, 600), "never scaled up");
    assert_eq!(target_dimensions(1365, 767, MAX_EDGE), (1366, 768), "odd sides round up to even");
}

#[test]
fn larger_screens_scale_down_to_the_longest_side() {
    assert_eq!(target_dimensions(3840, 2160, MAX_EDGE), (2560, 1440));
    assert_eq!(target_dimensions(3840, 2160, 8192), (2560, 1440), "a phone can't ask for more");
    assert_eq!(target_dimensions(5120, 2160, MAX_EDGE), (2560, 1080));
    // The data saver's 1280.
    assert_eq!(target_dimensions(1920, 1080, 1280), (1280, 720));
    assert_eq!(target_dimensions(2560, 1440, 1280), (1280, 720));
    let (w, h) = target_dimensions(1366, 768, 1280);
    assert_eq!(w, 1280);
    assert!((718..=720).contains(&h) && h % 2 == 0, "{h}");
}

#[test]
fn an_odd_screen_is_captured_whole_and_padded() {
    let size = StreamSize::new(1365, 767, MAX_EDGE);
    assert_eq!(size.encoded, (1366, 768));
    assert_eq!(size.picture, (1365, 767), "captured at its own size, not stretched");
    let scaled = StreamSize::new(3840, 2160, MAX_EDGE);
    assert_eq!(scaled.picture, scaled.encoded);

    // A 3 x 1 picture (red, green, blue) in a 4 x 2 frame.
    let src = [0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255];
    let mut nv12 = Vec::new();
    bgra_to_nv12_padded(&src, 3, 1, 4, 2, &mut nv12);
    assert_eq!(nv12.len(), 4 * 2 * 3 / 2);
    assert_eq!(nv12[..4], [63, 172, 32, 32], "red, green, blue, and blue repeated");
    assert_eq!(nv12[4..8], nv12[..4], "the last row repeats too");
    bgra_to_nv12_padded(&src[..8], 3, 1, 4, 2, &mut nv12);
    assert!(nv12.is_empty(), "a picture shorter than its size says is refused");
    bgra_to_nv12_padded(&src, 3, 1, 3, 2, &mut nv12);
    assert!(nv12.is_empty(), "an odd frame is refused");
}

#[test]
fn the_bitrate_follows_the_size() {
    assert_eq!(bitrate_for(1920, 1080, 30), 8_000_000);
    let qhd = bitrate_for(2560, 1440, 30);
    assert!((12_000_000..=16_000_000).contains(&qhd), "{qhd}");
    assert!(bitrate_for(2560, 1600, 30) <= SHARP_MAX_BITRATE);
    assert!(bitrate_for(1920, 1080, 60) > bitrate_for(1920, 1080, 30), "more frames, more bits");
    assert_eq!(bitrate_for(1366, 768, 30), 4_047_407, "the owner's 1366 x 768 panel");
    assert_eq!(bitrate_for(640, 480, 30), SAVER_BITRATE, "small screens still get enough for text");
    // Sharp asks for up to the most; the size decides.
    assert_eq!(stream_bitrate(SHARP_MAX_BITRATE, 1920, 1080, 30), 8_000_000);
    assert_eq!(stream_bitrate(MAX_BITRATE, 3840, 2160, 30), SHARP_MAX_BITRATE);
}

#[test]
fn the_data_saver_keeps_the_old_rate_and_floor() {
    // The phone's data saver asks for 1280 at 4 Mbit/s, as its 720p setting did.
    let (w, h) = target_dimensions(1920, 1080, 1280);
    assert_eq!(stream_bitrate(4_000_000, w, h, 30), 4_000_000);
    assert_eq!(bitrate_floor(4_000_000), MIN_BITRATE);
    // A sharp picture isn't backed off under 2 Mbit/s.
    assert_eq!(bitrate_floor(16_000_000), 2_000_000);
    assert_eq!(bitrate_floor(8_000_000), 2_000_000, "an older phone's 1080p setting");
}

#[test]
fn reads_the_stream_size_from_gstreamer() {
    let line = "/GstPipeline:pipeline0/GstPipeWireSrc:pipewiresrc0.GstPad:src: caps = video/x-raw, \
                format=(string)BGRx, width=(int)2560, height=(int)1600, framerate=(fraction)0/1";
    assert_eq!(caps_size(line), Some((2560, 1600)));
    let dmabuf = "/GstPipeline:pipeline0/GstPipeWireSrc:pipewiresrc0.GstPad:src: caps = \
                  video/x-raw(memory:DMABuf), format=(string)DMA_DRM, \
                  drm-format=(string)XR24:0x0100000000000002, width=(int)1366, height=(int)768";
    assert_eq!(caps_size(dmabuf), Some((1366, 768)));
    assert_eq!(caps_size("Setting pipeline to PAUSED ..."), None);
    assert_eq!(caps_size("caps = video/x-raw, format=(string)BGRx, width=(int)0, height=(int)768"), None);
    assert_eq!(caps_size("caps = audio/x-raw, width=(int)16, height=(int)16"), None);

    let args = probe_args(57);
    assert_eq!(args[0], "-v", "the caps are what's read: not quiet");
    assert!(args.contains(&"fd=3".to_owned()));
    assert!(args.contains(&"path=57".to_owned()));
    assert!(args.contains(&"num-buffers=1".to_owned()), "it ends by itself");
    assert!(!args.iter().any(|a| a.contains("width=")), "not scaled");
}

/// The SPS's `level_idc` in an Annex-B H.264 stream.
fn h264_level(data: &[u8]) -> Option<u8> {
    data.windows(7).find(|w| w[..3] == [0, 0, 1] && (w[3] & 0x1f) == 7).map(|w| w[6])
}

/// Whether H.264 `level` (times ten) covers `width` x `height` at `fps`
/// (Table A-1: frame size and macroblock rate).
fn level_covers(level: u8, width: u32, height: u32, fps: u32) -> bool {
    let (max_fs, max_mbps) = match level {
        30 => (1_620, 40_500),
        31 => (3_600, 108_000),
        32 => (5_120, 216_000),
        40 | 41 => (8_192, 245_760),
        42 => (8_704, 522_240),
        50 => (22_080, 589_824),
        51 => (36_864, 983_040),
        52 => (36_864, 2_073_600),
        60..=62 => (139_264, 4_177_920),
        _ => return false,
    };
    let mbs = width.div_ceil(16) * height.div_ceil(16);
    mbs <= max_fs && mbs * fps <= max_mbps
}

#[test]
fn large_screens_encode_at_a_level_that_covers_them() {
    assert!(level_covers(51, 2560, 1440, 60), "level 5.1: 1440p at 60");
    assert!(level_covers(51, 2560, 1600, 60));
    assert!(!level_covers(40, 2560, 1440, 30));
    let level_of = |enc: &mut ScreenEncoder, w: u32, h: u32| {
        let nv12 = vec![128u8; (w as usize) * (h as usize) * 3 / 2];
        let stop = AtomicBool::new(false);
        let first = enc.encode(&nv12, 0, 333_333, &stop).expect("encode");
        first.iter().find_map(|(_, data)| h264_level(data)).expect("a keyframe with its SPS")
    };
    // Software goes up to SOFTWARE_MAX_EDGE.
    for (w, h) in [(1920, 1200), (1366, 768)] {
        let rate = bitrate_for(w, h, 30);
        let mut enc =
            ScreenEncoder::from(Codec::OpenH264(OpenH264Encoder::new(w, h, 30, rate).expect("OpenH264")));
        let level = level_of(&mut enc, w, h);
        assert!(level_covers(level, w, h, 30), "OpenH264 picked level {level} for {w}x{h}");
    }
    // Hardware, where this machine has it, the whole way.
    let (w, h) = (2560, 1600);
    match new_pc_encoder("h264", w, h, 30, bitrate_for(w, h, 30)) {
        Ok(mut enc) if !enc.is_software() => {
            let level = level_of(&mut enc, w, h);
            assert!(level_covers(level, w, h, 30), "the hardware encoder picked level {level} for {w}x{h}");
        }
        _ => eprintln!("no hardware H.264 encoder here"),
    }
}

#[test]
fn recognizes_hevc_random_access_frames_and_parameter_sets() {
    let headers = [
        0, 0, 0, 1, 0x40, 1, // VPS
        0, 0, 1, 0x42, 1, // SPS
        0, 0, 0, 1, 0x44, 1, // PPS
    ];
    let idr = [0, 0, 1, 0x26, 1]; // IDR_W_RADL, type 19
    assert!(has_h265_parameters(&headers));
    assert!(!has_h265_irap(&headers));
    assert!(has_h265_irap(&idr));
    assert!(!has_h265_parameters(&idr));
}

#[test]
fn hevc_encoder_round_trips_when_available() {
    let (w, h) = target_dimensions(1280, 720, 1280);
    let mut enc = match ScreenEncoder::new_for_codec("h265", w, h, 30, 2_000_000) {
        Ok(encoder) => encoder,
        Err(error) => {
            eprintln!("HEVC encoder unavailable: {error}");
            return;
        }
    };
    let mut dec = match crate::sys::h264::Decoder::new_for_codec("h265") {
        Ok(decoder) => decoder,
        Err(error) => {
            eprintln!("HEVC decoder unavailable: {error}");
            return;
        }
    };
    let nv12 = vec![128u8; (w as usize) * (h as usize) * 3 / 2];
    let mut produced_packets = 0usize;
    let mut decoded_picture = false;
    let stop = AtomicBool::new(false);
    for i in 0..8 {
        for (keyframe, data) in enc
            .encode(&nv12, i * 333_333, 333_333, &stop)
            .unwrap_or_else(|error| panic!("encode HEVC frame {i}: {error}"))
        {
            produced_packets += 1;
            if keyframe {
                assert!(has_h265_irap(&data), "keyframes must contain an HEVC IRAP NAL");
                assert!(has_h265_parameters(&data), "keyframes must carry VPS, SPS and PPS");
            }
            decoded_picture |= !dec.decode(&data, i as u64 * 33_333).expect("decode packet").is_empty();
        }
    }
    assert!(produced_packets > 0, "encoder must emit H.265 access units");
    assert!(decoded_picture, "decoder must reconstruct an H.265 picture");
}

#[test]
fn encodes_nv12_frames_and_decodes_back() {
    // The owner's 1366 x 768 panel: neither side a multiple of 16. The
    // encoder pads to whole blocks and crops, so it decodes at that size.
    let (w, h) = target_dimensions(1366, 768, MAX_EDGE);
    assert_eq!((w, h), (1366, 768));

    let mut enc = new_pc_encoder("h264", w, h, 30, 4_000_000).expect("ScreenEncoder");
    let mut dec = crate::sys::h264::Decoder::new_for_codec("h264").expect("H264 Decoder");

    let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
    for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px[0] = (i % 255) as u8;
        px[1] = ((i / 7) % 255) as u8;
        px[2] = ((i / 13) % 255) as u8;
        px[3] = 255;
    }
    let mut nv12 = Vec::new();
    bgra_to_nv12(&bgra, w as usize, h as usize, &mut nv12);

    let mut decoded_any = false;
    let mut produced_packets = 0usize;
    let stop = AtomicBool::new(false);
    for i in 0..8 {
        let packets = enc.encode(&nv12, i * 333_333, 333_333, &stop).expect("encode frame");
        for (_keyframe, data) in packets {
            produced_packets += 1;
            let pics = dec.decode(&data, (i as u64) * 33_333).expect("decode packet");
            if let Some(pic) = pics.first() {
                assert_eq!(pic.width, w);
                assert_eq!(pic.height, h);
                decoded_any = true;
            }
        }
    }
    assert!(produced_packets > 0, "encoder must emit H.264 access units");
    assert!(decoded_any, "decoder must reconstruct at least one frame from ScreenEncoder");
}

#[test]
fn keyframes_come_on_request_without_rebuilding_the_encoder() {
    let (w, h) = target_dimensions(1280, 720, 1280);
    let mut enc =
        ScreenEncoder::from(Codec::OpenH264(OpenH264Encoder::new(w, h, 30, 2_000_000).expect("OpenH264")));
    let mut nv12 = Vec::new();
    bgra_to_nv12(&vec![128u8; (w as usize) * (h as usize) * 4], w as usize, h as usize, &mut nv12);
    let stop = AtomicBool::new(false);

    let keyframes_after = |enc: &mut ScreenEncoder, start: i64, count: i64| {
        (start..start + count)
            .flat_map(|i| enc.encode(&nv12, i * 333_333, 333_333, &stop).expect("encode frame"))
            .filter(|(keyframe, data)| *keyframe && has_h264_idr(data))
            .count()
    };
    // The first frame is a keyframe; the next few (well inside the 30 s GOP) are not.
    assert_eq!(keyframes_after(&mut enc, 0, 1), 1, "the stream starts with a keyframe");
    assert_eq!(keyframes_after(&mut enc, 1, 5), 0, "no keyframes mid-GOP unprompted");
    assert!(enc.request_keyframe(), "the H.264 encoder takes keyframe requests");
    assert_eq!(keyframes_after(&mut enc, 6, 2), 1, "a requested keyframe arrives promptly");
    assert!(enc.set_bitrate(1_000_000), "the bitrate changes in place");
}

/// Which of `count` pictures of a bar moving across a `w` x `h` screen
/// came out as keyframes (each picture differs from the last).
fn keyframes_of_a_moving_bar(enc: &mut ScreenEncoder, w: u32, h: u32, count: i64) -> Vec<i64> {
    let stop = AtomicBool::new(false);
    let mut keyframes = Vec::new();
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let mut nv12 = Vec::new();
    for i in 0..count {
        for (px, chunk) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (px % w as usize) as i64;
            *chunk = if (x - i * 4).rem_euclid(i64::from(w)) < 40 { [255; 4] } else { [40, 40, 40, 255] };
        }
        bgra_to_nv12(&bgra, w as usize, h as usize, &mut nv12);
        for (keyframe, _) in enc.encode(&nv12, i * 333_333, 333_333, &stop).expect("encode") {
            if keyframe {
                keyframes.push(i);
            }
        }
    }
    keyframes
}

#[test]
fn the_stream_has_no_periodic_keyframes() {
    // Two seconds of a changing screen used to bring a keyframe; now none comes unasked.
    let mut enc = new_pc_encoder("h264", 640, 360, 30, 2_000_000).expect("an H.264 encoder");
    let keyframes = keyframes_of_a_moving_bar(&mut enc, 640, 360, 90);
    assert_eq!(keyframes.len(), 1, "three seconds of changes, one keyframe: the first ({keyframes:?})");
    assert!(keyframes[0] <= 1, "{keyframes:?}");
}

#[test]
fn recordings_keep_a_keyframe_every_two_seconds() {
    // To seek in: the same encoder, made for a recording.
    let mut enc = ScreenEncoder::new_for_codec("h264", 640, 360, 30, 2_000_000).expect("an H.264 encoder");
    let keyframes = keyframes_of_a_moving_bar(&mut enc, 640, 360, 90);
    assert_eq!(keyframes.len(), 2, "{keyframes:?}");
    assert!(keyframes[0] <= 1 && (60..=62).contains(&keyframes[1]), "{keyframes:?}");
}

const FPS30: Duration = Duration::from_micros(33_333);

#[test]
fn the_same_picture_is_never_encoded_twice() {
    let t = Instant::now();
    let mut gate = FrameGate::default();
    assert_eq!(gate.next(0, false, FPS30, t), Next::Idle, "nothing yet");
    assert_eq!(gate.next(0, true, FPS30, t), Next::Idle, "no picture to make a keyframe of");
    assert_eq!(gate.next(1, false, FPS30, t), Next::New(1), "the first, at once");
    gate.encoded(1, t);
    let later = t + Duration::from_millis(100);
    assert_eq!(gate.next(1, false, FPS30, later), Next::Idle, "a still screen: nothing to send");
    assert_eq!(gate.next(4, false, FPS30, later), Next::New(4), "the newest, skipping what it replaced");
    gate.encoded(4, later);
    assert_eq!(gate.next(4, false, FPS30, later + FPS30), Next::Idle);
    assert_eq!(gate.next(3, false, FPS30, later + FPS30), Next::Idle, "never an older one");
    // A run of numbers, one at a time, each sent once.
    let mut sent = Vec::new();
    let mut now = later;
    for newest in [5, 5, 6, 6, 6, 7, 9, 9] {
        now += FPS30;
        if let Next::New(n) = gate.next(newest, false, FPS30, now) {
            gate.encoded(n, now);
            sent.push(n);
        }
    }
    assert_eq!(sent, [5, 6, 7, 9]);
}

#[test]
fn pictures_go_at_most_fps_a_second() {
    let t = Instant::now();
    let mut gate = FrameGate::default();
    gate.encoded(1, t);
    let soon = t + Duration::from_millis(10);
    assert_eq!(gate.next(2, false, FPS30, soon), Next::Pace(FPS30 - Duration::from_millis(10)));
    assert_eq!(gate.next(2, true, FPS30, soon), Next::Pace(FPS30 - Duration::from_millis(10)));
    assert_eq!(gate.next(2, false, FPS30, t + FPS30), Next::New(2), "the moment it may");
}

#[test]
fn a_keyframe_asked_for_comes_of_an_unchanged_picture() {
    let t = Instant::now();
    let mut gate = FrameGate::default();
    gate.encoded(7, t);
    let later = t + Duration::from_secs(1);
    assert_eq!(gate.next(7, true, FPS30, later), Next::Again, "the still screen, as a keyframe");
    assert_eq!(gate.next(8, true, FPS30, later), Next::New(8), "or the newer picture, when there is one");
    // A restarted capture numbers afresh: its pictures aren't the ones sent.
    gate.restart();
    assert_eq!(gate.sent(), None);
    assert_eq!(gate.next(0, true, FPS30, later), Next::Idle, "nothing to send again");
    assert_eq!(gate.next(1, false, FPS30, later), Next::New(1), "a low number from the new capture");
}

#[test]
fn pictures_wake_the_loop_numbered_and_stamped() {
    let slot = Arc::new(FrameSlot::default());
    assert_eq!(slot.newest(), 0);
    let mut out = Vec::new();
    assert_eq!(slot.copy_newest(&mut out), None);
    assert_eq!(slot.wait_newer(0, Duration::from_millis(5)), 0, "nothing came");

    let writer = Arc::clone(&slot);
    let reader = std::thread::spawn(move || {
        let mut buf = vec![1u8; 8];
        std::thread::sleep(Duration::from_millis(20));
        writer.put(&mut buf, 1_000);
        buf
    });
    let woke = Instant::now();
    assert_eq!(slot.wait_newer(0, Duration::from_secs(5)), 1, "woken by the picture");
    assert!(woke.elapsed() < Duration::from_secs(4));
    let mut buf = reader.join().unwrap();
    assert_eq!(slot.copy_newest(&mut out), Some((1, 1_000)));
    assert_eq!(out, [1u8; 8]);
    // The next goes in the buffer the reader got back; the slot keeps the newest.
    buf.fill(2);
    slot.put(&mut buf, 2_000);
    assert_eq!(slot.copy_newest(&mut out), Some((2, 2_000)));
    assert_eq!(out, [2u8; 8]);
    assert_eq!(buf, [1u8; 8], "the one it replaced, to be read over");
    assert_eq!(slot.wait_newer(2, Duration::from_millis(5)), 2, "nothing newer than the newest");
}

#[test]
fn the_clock_is_the_monotonic_one_in_microseconds() {
    let first = monotonic_us();
    std::thread::sleep(Duration::from_millis(3));
    let second = monotonic_us();
    assert!(first > 0 && second >= first + 3_000, "{first} {second}");
}

#[test]
fn the_stats_line_gives_medians_and_tails() {
    let mut samples: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
    samples.reverse();
    assert_eq!(percentile_ms(&mut samples, 50), Some(50.0));
    assert_eq!(percentile_ms(&mut samples, 95), Some(95.0));
    assert_eq!(p50_p95(&mut samples), "50.0/95.0");
    assert_eq!(p50_p95(&mut []), "-");
    assert_eq!(percentile_ms(&mut [Duration::from_micros(1500)], 95), Some(1.5));
}

/// The core asks this as it starts, and without X11 nothing else answers first.
#[tokio::test]
async fn the_portal_is_looked_for_on_the_runtime() {
    super::screencast::has_portal();
}
