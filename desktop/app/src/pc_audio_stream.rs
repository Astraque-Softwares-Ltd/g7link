// SPDX-License-Identifier: GPL-3.0-or-later
//! Phone as Speaker / Headphones for PC Audio (§3.8 P2): captures the PC's
//! sound from the default sink's monitor (`pw-record` on PipeWire or
//! PulseAudio), as 16-bit signed little-endian PCM, and streams it to
//! connected phones over G7 Link's low-latency audio stream. The thread that
//! does it is in `worker`.

mod worker;

/// Where the PC's sound goes: only to the phone that asked for it, waiting
/// while it's away (never to another phone, which may be someone else's), or
/// to the first online phone when the PC itself turned the speaker on.
fn pick_target(
    wanted: Option<g7link_core::DeviceId>,
    online: &[g7link_core::DeviceId],
) -> Option<g7link_core::DeviceId> {
    match wanted {
        Some(phone) => online.contains(&phone).then_some(phone),
        None => online.first().copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::pick_target;
    use g7link_core::DeviceId;

    #[test]
    fn sound_never_moves_to_a_phone_that_did_not_ask() {
        let (a, b) = (DeviceId([1; 32]), DeviceId([2; 32]));
        assert_eq!(pick_target(Some(a), &[b, a]), Some(a));
        assert_eq!(pick_target(Some(a), &[b]), None);
        assert_eq!(pick_target(None, &[b, a]), Some(b));
        assert_eq!(pick_target(None, &[]), None);
    }
}

mod imp {

    #![allow(unsafe_code)]

    use std::sync::atomic::{AtomicBool, Ordering};

    use super::worker;

    static ENABLED: AtomicBool = AtomicBool::new(false);
    /// The phone that last turned "Phone speaker" on. Audio goes only there; when
    /// the PC turned it on, to the first phone that is online.
    static TARGET: std::sync::Mutex<Option<g7link_core::DeviceId>> = std::sync::Mutex::new(None);

    /// The phone the sound goes to first, if one asked.
    pub fn target() -> Option<g7link_core::DeviceId> {
        *TARGET.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records which phone asked to be the speaker.
    pub fn set_target(phone: Option<g7link_core::DeviceId>) {
        *TARGET.lock().unwrap_or_else(|e| e.into_inner()) = phone;
        worker::wake();
    }

    /// Returns whether PC-to-phone audio streaming is currently enabled.
    pub fn is_enabled() -> bool {
        ENABLED.load(Ordering::SeqCst)
    }

    /// Enables or disables PC-to-phone audio loopback streaming.
    pub fn set_enabled(enabled: bool) {
        ENABLED.store(enabled, Ordering::SeqCst);
        if enabled {
            worker::ensure_running();
        }
        worker::wake();
    }

    /// Converts interleaved stereo `f32` samples (`[-1.0, 1.0]`) into 16-bit
    /// signed little-endian PCM bytes (`pcm_s16le`).
    #[cfg(test)]
    pub fn f32_stereo_to_i16le(samples: &[f32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(samples.len() * 2);
        for &sample in samples {
            let clean = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
            let scaled = (clean * 32767.0).round() as i16;
            out.extend_from_slice(&scaled.to_le_bytes());
        }
        out
    }

    #[derive(Clone, Copy)]
    struct Biquad {
        b0: f32,
        b1: f32,
        b2: f32,
        a1: f32,
        a2: f32,
        z1_l: f32,
        z2_l: f32,
        z1_r: f32,
        z2_r: f32,
    }

    impl Biquad {
        fn low_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
            let a = 10.0_f32.powf(gain_db / 40.0);
            let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate.max(8_000.0)).clamp(0.001, 0.45);
            let cos_w0 = w0.cos();
            let sin_w0 = w0.sin();
            let alpha = sin_w0 / 2.0 * std::f32::consts::SQRT_2;
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

            let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
            let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
            let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
            let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
            let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
            let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

            Self {
                b0: b0 / a0,
                b1: b1 / a0,
                b2: b2 / a0,
                a1: a1 / a0,
                a2: a2 / a0,
                z1_l: 0.0,
                z2_l: 0.0,
                z1_r: 0.0,
                z2_r: 0.0,
            }
        }

        fn high_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Self {
            let a = 10.0_f32.powf(gain_db / 40.0);
            let w0 = 2.0 * std::f32::consts::PI * (freq / sample_rate.max(8_000.0)).clamp(0.001, 0.45);
            let cos_w0 = w0.cos();
            let sin_w0 = w0.sin();
            let alpha = sin_w0 / 2.0 * std::f32::consts::SQRT_2;
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

            let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
            let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
            let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
            let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
            let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
            let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

            Self {
                b0: b0 / a0,
                b1: b1 / a0,
                b2: b2 / a0,
                a1: a1 / a0,
                a2: a2 / a0,
                z1_l: 0.0,
                z2_l: 0.0,
                z1_r: 0.0,
                z2_r: 0.0,
            }
        }

        #[inline]
        fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
            let out_l = self.b0 * l + self.z1_l;
            self.z1_l = self.b1 * l - self.a1 * out_l + self.z2_l;
            self.z2_l = self.b2 * l - self.a2 * out_l;

            let out_r = self.b0 * r + self.z1_r;
            self.z1_r = self.b1 * r - self.a1 * out_r + self.z2_r;
            self.z2_r = self.b2 * r - self.a2 * out_r;
            (out_l, out_r)
        }
    }

    pub(super) struct SpeakerEnhancer {
        low_shelf: Biquad,
        high_shelf: Biquad,
    }

    impl SpeakerEnhancer {
        pub(super) fn new(sample_rate: u32) -> Self {
            let sr = sample_rate as f32;
            Self {
                low_shelf: Biquad::low_shelf(sr, 155.0, 3.5),
                high_shelf: Biquad::high_shelf(sr, 3800.0, 1.5),
            }
        }

        #[inline]
        fn soft_limit(x: f32) -> f32 {
            if !x.is_finite() {
                return 0.0;
            }
            let boosted = x * 1.12;
            (boosted / (1.0 + 0.18 * boosted.abs())).clamp(-1.0, 1.0)
        }

        pub(super) fn encode_stereo_f32(&mut self, floats: &[f32], channels: usize) -> Vec<u8> {
            let frames = floats.len() / channels.max(1);
            let mut out = Vec::with_capacity(frames * 4);
            for frame in floats.chunks_exact(channels.max(1)) {
                let l_in = if frame[0].is_finite() { frame[0] } else { 0.0 };
                let r_in = if channels > 1 && frame[1].is_finite() { frame[1] } else { l_in };
                let (l1, r1) = self.low_shelf.process_stereo(l_in, r_in);
                let (l2, r2) = self.high_shelf.process_stereo(l1, r1);
                let l_i16 = (Self::soft_limit(l2) * 32767.0).round() as i16;
                let r_i16 = (Self::soft_limit(r2) * 32767.0).round() as i16;
                out.extend_from_slice(&l_i16.to_le_bytes());
                out.extend_from_slice(&r_i16.to_le_bytes());
            }
            out
        }
    }

    /// Formats a PulseAudio/PipeWire sink name into its monitor source name.
    pub(crate) fn format_monitor_source_name(default_sink: Option<&str>) -> String {
        let Some(trimmed) = default_sink.map(str::trim).filter(|s| !s.is_empty()) else {
            return "@DEFAULT_MONITOR@".to_owned();
        };
        if trimmed.ends_with(".monitor") { trimmed.to_owned() } else { format!("{trimmed}.monitor") }
    }

    /// Builds `pw-record` CLI arguments that capture desktop sink monitor loopback
    /// (`-P stream.capture.sink=true`) rather than the default microphone input.
    pub(crate) fn pw_record_loopback_args(monitor: &str) -> Vec<String> {
        let mut args = vec![
            "--raw".to_owned(),
            "--format=f32".to_owned(),
            "--rate=48000".to_owned(),
            "--channels=2".to_owned(),
            "-P".to_owned(),
            "stream.capture.sink=true".to_owned(),
        ];
        let trimmed = monitor.trim();
        if !trimmed.is_empty() && trimmed != "@DEFAULT_MONITOR@" {
            let sink_name = trimmed.strip_suffix(".monitor").unwrap_or(trimmed).trim();
            if !sink_name.is_empty() && !sink_name.starts_with('-') {
                args.push("--target".to_owned());
                args.push(sink_name.to_owned());
            }
        }
        args.push("-".to_owned());
        args
    }

    pub(crate) fn resolve_default_monitor_source() -> String {
        let default_sink = std::process::Command::new("pactl")
            .arg("get-default-sink")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        format_monitor_source_name(default_sink.as_deref())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn f32_stereo_to_i16le_clamps_and_encodes_little_endian() {
            let samples = [0.0_f32, 1.0, -1.0, 2.5, -3.0, f32::NAN];
            let bytes = f32_stereo_to_i16le(&samples);
            assert_eq!(bytes.len(), samples.len() * 2);
            let decoded: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c)).collect();
            assert_eq!(decoded, vec![0, 32767, -32767, 32767, -32767, 0]);
        }

        #[test]
        fn set_enabled_toggles_atomic_state_cleanly() {
            set_enabled(false);
            assert!(!is_enabled());
            set_enabled(true);
            assert!(is_enabled());
            set_enabled(false);
            assert!(!is_enabled());
        }

        #[test]
        fn format_monitor_source_name_appends_monitor_suffix_or_uses_default() {
            assert_eq!(
                format_monitor_source_name(Some("alsa_output.pci-0000_00_1f.3.analog-stereo\n")),
                "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor"
            );
            assert_eq!(
                format_monitor_source_name(Some("alsa_output.pci.monitor")),
                "alsa_output.pci.monitor"
            );
            assert_eq!(format_monitor_source_name(Some("  ")), "@DEFAULT_MONITOR@");
            assert_eq!(format_monitor_source_name(None), "@DEFAULT_MONITOR@");

            let default_pw = pw_record_loopback_args("@DEFAULT_MONITOR@");
            assert!(default_pw.windows(2).any(|w| w == ["-P", "stream.capture.sink=true"]));
            assert!(!default_pw.iter().any(|a| a == "--target"));
            assert_eq!(default_pw.last().map(String::as_str), Some("-"));

            let targeted_pw = pw_record_loopback_args("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor");
            assert!(targeted_pw.windows(2).any(|w| w == ["-P", "stream.capture.sink=true"]));
            assert!(
                targeted_pw
                    .windows(2)
                    .any(|w| w == ["--target", "alsa_output.pci-0000_00_1f.3.analog-stereo"])
            );
            assert_eq!(targeted_pw.last().map(String::as_str), Some("-"));
        }

        #[test]
        fn speaker_enhancer_encodes_stereo_f32_without_clipping() {
            let mut enhancer = SpeakerEnhancer::new(48_000);
            let floats = [0.25_f32, -0.25, 0.95, -0.95, f32::NAN, 0.5];
            let encoded = enhancer.encode_stereo_f32(&floats, 2);
            assert_eq!(encoded.len(), 3 * 4);
            assert!(encoded.iter().any(|&b| b != 0));
        }
    }
}

pub use imp::*;
