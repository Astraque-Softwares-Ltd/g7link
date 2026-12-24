// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn fuzz_all_message_bodies_cbor_and_json_10k() {
    fn next_u64(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut buf = Vec::with_capacity(256);
    for i in 0..10_000usize {
        let len = (next_u64(&mut seed) as usize) % 192;
        buf.clear();
        for _ in 0..len {
            buf.push((next_u64(&mut seed) & 0xFF) as u8);
        }
        // Also mix in structured CBOR map prefixes so deeper serde paths run.
        if i % 2 == 1 && !buf.is_empty() {
            buf[0] = 0xA0 | ((buf[0] & 0x0F).min(8));
        }

        if let Ok(env) = Envelope::from_cbor(&buf) {
            let _ = format!("{env:?}");
            let _ = env.body::<Hello>().map(|m| format!("{m:?}"));
            let _ = env.body::<HelloUpdate>().map(|m| format!("{m:?}"));
            let _ = env.body::<DeviceInfo>().map(|m| m.sanitized());
            let _ = env.body::<ScreenShape>().map(|m| m.sanitized());
            let _ = env.body::<Battery>().map(|m| m.sanitized());
            let _ = env.body::<Notification>().map(|m| m.sanitized());
            let _ = env.body::<NotificationLive>().map(|m| m.sanitized());
            let _ = env.body::<ClipSet>().map(|m| (m.is_valid(), format!("{m:?}")));
            let _ = env.body::<MirrorInput>().map(|m| (m.is_valid(), format!("{m:?}")));
            let _ = env.body::<TaskNotify>().map(|m| (m.is_valid(), m.sanitized()));
        }

        // Directly fuzz CBOR deserialization across message body types.
        macro_rules! try_decode {
            ($($ty:ty),+ $(,)?) => {{
                $(
                    if let Ok(v) = ciborium::from_reader::<$ty, _>(buf.as_slice()) {
                        let _ = format!("{v:?}");
                    }
                )+
            }};
        }

        match i % 6 {
            0 => try_decode!(Hello, HelloUpdate, DeviceInfo, ScreenShape, Ping, Battery, Ring, ErrorBody),
            1 => try_decode!(StreamHeader, PairRequest, PairAccept, PairCommit, PairNonce, PairReveal),
            2 => {
                try_decode!(Notification, NotificationLive, NotifySnapshot, NotifyKey, NotifyAction, ClipSet)
            }
            3 => try_decode!(
                MediaPlayer,
                MediaState,
                MediaCommand,
                PcPower,
                PcWakeInfo,
                DeviceReach,
                LinkReport,
                LinkBye
            ),
            4 => try_decode!(
                MirrorStart,
                MirrorPower,
                MirrorSession,
                MirrorResize,
                PhoneApp,
                PhoneApps,
                MirrorInput
            ),
            _ => try_decode!(
                MirrorConfig,
                MirrorAudioConfig,
                WebcamStart,
                WebcamConfig,
                CallState,
                CallAction,
                CallLog,
                CallDial,
                CallSims,
                SmsThreads,
                SmsMessages,
                SmsSend,
                ContactsListGet,
                ContactsList,
                PhotoNew,
                PhotoAlbumsList,
                PhotoListGet,
                PhotoItems,
                PhotoThumbsGet,
                PhotoThumbsList,
                PhotoGet,
                LinkOpen,
                TaskNotify,
                CameraCaptureRequest,
                CameraCaptureOk,
                CameraCaptureCancel,
                CameraCaptureResultMeta,
            ),
        }
    }
}

#[test]
fn fuzz_screen_shape_decode_and_sanitize_10k() {
    fn next_u64(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }
    fn next_f32(seed: &mut u64) -> f32 {
        let r = next_u64(seed);
        match r % 10 {
            0 => f32::from_bits(r as u32), // includes NaN, Inf, subnormals
            1 => 0.0,
            2 => -0.0,
            3 => 1.0,
            4 => -1.0,
            5 => ((r >> 8) as f32) / ((u64::MAX >> 8) as f32), // 0.0..=1.0
            6 => (((r >> 8) as f32) / ((u64::MAX >> 8) as f32)) * 6.0 - 0.5, // -0.5..=5.5
            _ => f32::from_bits((r >> 32) as u32),
        }
    }

    let mut seed = 0xD1B5_4A32_D192_ED03u64;
    for i in 0..10_000usize {
        let v = if i % 5 == 0 { (next_u64(&mut seed) % 4) as u32 } else { screen_limits::VERSION };
        let aspect = next_f32(&mut seed);
        let corners = (next_u64(&mut seed) & 1 == 0).then(|| ScreenCorners {
            tl: next_f32(&mut seed),
            tr: next_f32(&mut seed),
            br: next_f32(&mut seed),
            bl: next_f32(&mut seed),
        });
        let cutout_count = (next_u64(&mut seed) % 8) as usize;
        let mut cutouts = Vec::with_capacity(cutout_count);
        for _ in 0..cutout_count {
            cutouts.push(ScreenRect {
                x: next_f32(&mut seed),
                y: next_f32(&mut seed),
                w: next_f32(&mut seed),
                h: next_f32(&mut seed),
            });
        }
        let cutout_path = match i % 4 {
            0 => None,
            1 => Some("M 0.45 0.01 L 0.55 0.01 Z".to_owned()),
            2 => Some(format!("M {} {} L <script>", next_f32(&mut seed), next_f32(&mut seed))),
            _ => {
                let len = (next_u64(&mut seed) as usize) % 600;
                let s: String = (0..len)
                    .map(|_| {
                        let b = (next_u64(&mut seed) & 0x7F) as u8;
                        b as char
                    })
                    .collect();
                Some(s)
            }
        };

        let shape = ScreenShape { v, aspect, corners, cutouts, cutout_path };
        if let Some(clean) = shape.sanitized() {
            assert_eq!(clean.v, screen_limits::VERSION);
            assert!(clean.aspect.is_finite());
            assert!((screen_limits::MIN_ASPECT..=screen_limits::MAX_ASPECT).contains(&clean.aspect));
            if let Some(c) = clean.corners {
                for r in [c.tl, c.tr, c.br, c.bl] {
                    assert!(r.is_finite() && (0.0..=screen_limits::MAX_CORNER_RADIUS).contains(&r));
                }
            }
            assert!(clean.cutouts.len() <= screen_limits::MAX_CUTOUTS);
            for rect in &clean.cutouts {
                assert!(rect.x.is_finite() && (0.0..=1.0).contains(&rect.x));
                assert!(rect.y.is_finite() && (0.0..=1.0).contains(&rect.y));
                assert!(rect.w.is_finite() && rect.w > 0.0 && rect.x + rect.w <= 1.0002);
                assert!(rect.h.is_finite() && rect.h > 0.0 && rect.y + rect.h <= 1.0002);
            }
            if let Some(ref path) = clean.cutout_path {
                assert!(!path.is_empty() && path.len() <= screen_limits::MAX_CUTOUT_PATH_BYTES);
            }
            // Idempotence and CBOR round-trip of sanitized ScreenShape.
            let again = clean.clone().sanitized().expect("sanitized shape stays valid");
            assert_eq!(clean, again);
            let mut cbor = Vec::new();
            ciborium::into_writer(&clean, &mut cbor).unwrap();
            let from_cbor: ScreenShape = ciborium::from_reader(cbor.as_slice()).unwrap();
            assert_eq!(from_cbor.sanitized().unwrap(), clean);
        }
    }
}
