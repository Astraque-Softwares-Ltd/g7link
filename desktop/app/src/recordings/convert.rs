// SPDX-License-Identifier: GPL-3.0-or-later
//! Converting a recording to MP3, WAV or FLAC: in-process first, with `ffmpeg` as
//! the fallback.

use std::{fs, path::Path};

use super::m4a::decode_m4a_to_pcm_s16le;
use crate::settings::RecordingFormat;

/// ffmpeg arguments that convert `src` into `dest` in `format`. The paths
/// are arguments of their own (never parsed by a shell), and a relative path
/// starting with `-` gets `./` so ffmpeg can't take it for an option.
pub(crate) fn ffmpeg_args(src: &Path, dest: &Path, format: RecordingFormat) -> Vec<std::ffi::OsString> {
    fn not_an_option(path: &Path) -> std::ffi::OsString {
        if path.to_string_lossy().starts_with('-') { Path::new(".").join(path).into() } else { path.into() }
    }
    let codec: &[&str] = match format {
        RecordingFormat::M4a => &["-c", "copy"],
        RecordingFormat::Mp3 => &["-c:a", "libmp3lame", "-q:a", "2"],
        RecordingFormat::Wav => &["-c:a", "pcm_s16le"],
        RecordingFormat::Flac => &["-c:a", "flac"],
    };
    let mut args: Vec<std::ffi::OsString> =
        ["-nostdin", "-v", "error", "-y", "-i"].into_iter().map(Into::into).collect();
    args.push(not_an_option(src));
    args.extend(codec.iter().map(Into::into));
    args.push(not_an_option(dest));
    args
}

/// Converts `src` (`.m4a`) to `dest` in `format` on Linux, using in-process
/// `libavcodec` + pure-Rust WAV/FLAC + `libmp3lame` first and falling back to
/// the `ffmpeg` CLI only if needed.
pub fn convert_audio(src: &Path, dest: &Path, format: RecordingFormat) -> std::io::Result<()> {
    if matches!(format, RecordingFormat::M4a) {
        fs::copy(src, dest)?;
        return Ok(());
    }
    if convert_audio_in_process(src, dest, format).is_some() {
        return Ok(());
    }
    let status = std::process::Command::new("ffmpeg")
        .args(ffmpeg_args(src, dest, format))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                std::io::Error::other("converting recordings needs libavcodec or ffmpeg")
            } else {
                e
            }
        })?;
    if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("ffmpeg exited with {status}"))) }
}

fn encode_wav_s16le(sample_rate: u32, channels: u8, samples: &[i16]) -> Vec<u8> {
    let ch = u16::from(channels.clamp(1, 2));
    let block_align = ch * 2;
    let byte_rate = sample_rate * u32::from(block_align);
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&36u32.saturating_add(data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&ch.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn encode_flac_verbatim(sample_rate: u32, channels: u8, samples: &[i16]) -> Vec<u8> {
    fn crc8_flac(data: &[u8]) -> u8 {
        let mut crc = 0u8;
        for &b in data {
            crc ^= b;
            for _ in 0..8 {
                crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
            }
        }
        crc
    }

    fn crc16_flac(data: &[u8]) -> u16 {
        let mut crc = 0u16;
        for &b in data {
            crc ^= u16::from(b) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
            }
        }
        crc
    }

    fn write_utf8_u32(val: u32, out: &mut Vec<u8>) {
        if val < 0x80 {
            out.push(val as u8);
        } else if val < 0x800 {
            out.push(0xC0 | ((val >> 6) as u8));
            out.push(0x80 | ((val & 0x3F) as u8));
        } else if val < 0x10000 {
            out.push(0xE0 | ((val >> 12) as u8));
            out.push(0x80 | (((val >> 6) & 0x3F) as u8));
            out.push(0x80 | ((val & 0x3F) as u8));
        } else {
            out.push(0xF0 | ((val >> 18) as u8));
            out.push(0x80 | (((val >> 12) & 0x3F) as u8));
            out.push(0x80 | (((val >> 6) & 0x3F) as u8));
            out.push(0x80 | ((val & 0x3F) as u8));
        }
    }

    let ch = usize::from(channels.clamp(1, 2));
    let total_frames = samples.len() / ch;
    let block_size = 4096usize;
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");

    // Metadata block header: last-metadata-block = 1 (0x80) | STREAMINFO (0), length = 34.
    out.extend_from_slice(&[0x80, 0x00, 0x00, 34]);
    out.extend_from_slice(&(block_size as u16).to_be_bytes()); // min block size
    out.extend_from_slice(&(block_size as u16).to_be_bytes()); // max block size
    out.extend_from_slice(&[0u8; 6]); // min/max frame size (0 = unknown)
    // 20 bits sample rate, 3 bits (channels - 1), 5 bits (bits_per_sample - 1 = 15), 36 bits total samples.
    let sr = sample_rate.clamp(1, 655_350);
    let ch_minus_1 = ((ch - 1) as u8) & 0x07;
    let bps_minus_1 = 15u8; // 16-bit
    let total_u64 = (total_frames as u64) & 0x0F_FFFF_FFFF;
    let packed: u64 =
        (u64::from(sr) << 44) | (u64::from(ch_minus_1) << 41) | (u64::from(bps_minus_1) << 36) | total_u64;
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0u8; 16]); // MD5 signature (0 = unset per RFC 9639)

    let mut frame_buf = Vec::new();
    let mut frame_number = 0u32;
    let mut offset_frames = 0usize;
    while offset_frames < total_frames {
        let n = (total_frames - offset_frames).min(block_size);
        frame_buf.clear();
        // Sync code (14 bits: 0x3FFE) + reserved(0) + blocking_strategy(0 = fixed) -> 0xFF, 0xF8
        frame_buf.push(0xFF);
        frame_buf.push(0xF8);
        // Block size: 0b0111 (16-bit (n-1) at end of header); Sample rate: 0b1100 (16-bit Hz at end of header)
        frame_buf.push(0x7C);
        // Channel assignment: (ch - 1) << 4 | sample size 16-bit (0b100 << 1) | reserved(0)
        frame_buf.push((ch_minus_1 << 4) | 0x08);
        write_utf8_u32(frame_number, &mut frame_buf);
        frame_buf.extend_from_slice(&((n - 1) as u16).to_be_bytes());
        frame_buf.extend_from_slice(&(sr.min(65535) as u16).to_be_bytes());
        let hdr_crc = crc8_flac(&frame_buf);
        frame_buf.push(hdr_crc);

        for c in 0..ch {
            // Subframe header: 0 (pad) | 000001 (VERBATIM) | 0 (no wasted bits) = 0x02
            frame_buf.push(0x02);
            for i in 0..n {
                let s = samples[(offset_frames + i) * ch + c];
                frame_buf.extend_from_slice(&s.to_be_bytes());
            }
        }
        let ftr_crc = crc16_flac(&frame_buf);
        frame_buf.extend_from_slice(&ftr_crc.to_be_bytes());
        out.extend_from_slice(&frame_buf);

        offset_frames += n;
        frame_number += 1;
    }

    out
}

struct LameApi {
    lame_init: unsafe extern "C" fn() -> *mut std::ffi::c_void,
    lame_set_in_samplerate: unsafe extern "C" fn(*mut std::ffi::c_void, std::ffi::c_int) -> std::ffi::c_int,
    lame_set_num_channels: unsafe extern "C" fn(*mut std::ffi::c_void, std::ffi::c_int) -> std::ffi::c_int,
    lame_set_vbr: unsafe extern "C" fn(*mut std::ffi::c_void, std::ffi::c_int) -> std::ffi::c_int,
    lame_set_vbr_q: unsafe extern "C" fn(*mut std::ffi::c_void, std::ffi::c_int) -> std::ffi::c_int,
    lame_init_params: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
    lame_encode_buffer: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *const i16,
        *const i16,
        std::ffi::c_int,
        *mut u8,
        std::ffi::c_int,
    ) -> std::ffi::c_int,
    lame_encode_buffer_interleaved: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *const i16,
        std::ffi::c_int,
        *mut u8,
        std::ffi::c_int,
    ) -> std::ffi::c_int,
    lame_encode_flush:
        unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, std::ffi::c_int) -> std::ffi::c_int,
    lame_close: unsafe extern "C" fn(*mut std::ffi::c_void) -> std::ffi::c_int,
}

fn lame_api() -> Option<&'static LameApi> {
    static API: std::sync::OnceLock<Option<LameApi>> = std::sync::OnceLock::new();
    API.get_or_init(|| unsafe {
        unsafe fn sym<T: Copy>(handle: *mut std::ffi::c_void, name: &std::ffi::CStr) -> Option<T> {
            let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
            if p.is_null() { None } else { Some(unsafe { std::mem::transmute_copy(&p) }) }
        }
        let mut handle = std::ptr::null_mut();
        for name in [c"libmp3lame.so.0", c"libmp3lame.so"] {
            handle = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !handle.is_null() {
                break;
            }
        }
        if handle.is_null() {
            return None;
        }
        Some(LameApi {
            lame_init: sym(handle, c"lame_init")?,
            lame_set_in_samplerate: sym(handle, c"lame_set_in_samplerate")?,
            lame_set_num_channels: sym(handle, c"lame_set_num_channels")?,
            lame_set_vbr: sym(handle, c"lame_set_VBR")?,
            lame_set_vbr_q: sym(handle, c"lame_set_VBR_q")?,
            lame_init_params: sym(handle, c"lame_init_params")?,
            lame_encode_buffer: sym(handle, c"lame_encode_buffer")?,
            lame_encode_buffer_interleaved: sym(handle, c"lame_encode_buffer_interleaved")?,
            lame_encode_flush: sym(handle, c"lame_encode_flush")?,
            lame_close: sym(handle, c"lame_close")?,
        })
    })
    .as_ref()
}

fn encode_mp3_with_lame(sample_rate: u32, channels: u8, samples: &[i16]) -> Option<Vec<u8>> {
    let api = lame_api()?;
    let ch = channels.clamp(1, 2) as usize;
    let num_frames = samples.len() / ch;
    if num_frames == 0 {
        return None;
    }

    unsafe {
        let gfp = (api.lame_init)();
        if gfp.is_null() {
            return None;
        }
        struct Guard {
            api: &'static LameApi,
            gfp: *mut std::ffi::c_void,
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe {
                    let _ = (self.api.lame_close)(self.gfp);
                }
            }
        }
        let g = Guard { api, gfp };
        let _ = (api.lame_set_in_samplerate)(g.gfp, sample_rate as std::ffi::c_int);
        let _ = (api.lame_set_num_channels)(g.gfp, ch as std::ffi::c_int);
        let _ = (api.lame_set_vbr)(g.gfp, 4); // vbr_default
        let _ = (api.lame_set_vbr_q)(g.gfp, 2); // -q:a 2
        if (api.lame_init_params)(g.gfp) < 0 {
            return None;
        }

        let mp3_cap = (num_frames * 5 / 4) + 7200;
        let mut mp3_buf = vec![0u8; mp3_cap];
        let written = if ch == 1 {
            (api.lame_encode_buffer)(
                g.gfp,
                samples.as_ptr(),
                std::ptr::null(),
                num_frames as std::ffi::c_int,
                mp3_buf.as_mut_ptr(),
                mp3_cap as std::ffi::c_int,
            )
        } else {
            (api.lame_encode_buffer_interleaved)(
                g.gfp,
                samples.as_ptr(),
                num_frames as std::ffi::c_int,
                mp3_buf.as_mut_ptr(),
                mp3_cap as std::ffi::c_int,
            )
        };
        if written < 0 {
            return None;
        }
        let mut total = written as usize;
        let flushed = (api.lame_encode_flush)(
            g.gfp,
            mp3_buf[total..].as_mut_ptr(),
            (mp3_cap - total) as std::ffi::c_int,
        );
        if flushed > 0 {
            total += flushed as usize;
        }
        mp3_buf.truncate(total);
        if mp3_buf.is_empty() { None } else { Some(mp3_buf) }
    }
}

pub(super) fn convert_audio_in_process(src: &Path, dest: &Path, format: RecordingFormat) -> Option<()> {
    let m4a_bytes = fs::read(src).ok()?;
    let (sample_rate, channels, samples) = decode_m4a_to_pcm_s16le(&m4a_bytes)?;
    let out_bytes = match format {
        RecordingFormat::M4a => m4a_bytes,
        RecordingFormat::Wav => encode_wav_s16le(sample_rate, channels, &samples),
        RecordingFormat::Flac => encode_flac_verbatim(sample_rate, channels, &samples),
        RecordingFormat::Mp3 => encode_mp3_with_lame(sample_rate, channels, &samples)?,
    };
    fs::write(dest, out_bytes).ok()
}
