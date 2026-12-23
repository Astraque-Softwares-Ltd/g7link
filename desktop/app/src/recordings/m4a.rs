// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a phone's `.m4a` recording: its AAC packets out of the container, and
//! their PCM through the FFmpeg ABI adapter.

#[cfg(linux_ffmpeg_video)]
struct DemuxedM4a {
    sample_rate: u32,
    asc: [u8; 2],
    frames: Vec<Vec<u8>>,
}

#[cfg(linux_ffmpeg_video)]
fn default_aac_lc_asc(sample_rate: u32, channels: u8) -> [u8; 2] {
    let freq_idx: u8 = match sample_rate {
        96_000 => 0,
        88_200 => 1,
        64_000 => 2,
        48_000 => 3,
        44_100 => 4,
        32_000 => 5,
        24_000 => 6,
        22_050 => 7,
        16_000 => 8,
        12_000 => 9,
        11_025 => 10,
        8_000 => 11,
        7_350 => 12,
        _ => 3,
    };
    let ch = channels.clamp(1, 2);
    let b0 = (2u8 << 3) | ((freq_idx >> 1) & 0x07);
    let b1 = ((freq_idx & 0x01) << 7) | ((ch & 0x0F) << 3);
    [b0, b1]
}

#[cfg(linux_ffmpeg_video)]
fn demux_m4a_aac(bytes: &[u8]) -> Option<DemuxedM4a> {
    #[derive(Default)]
    struct TrackTables {
        sample_rate: u32,
        channels: u8,
        asc: Option<[u8; 2]>,
        sample_sizes: Vec<u32>,
        stsc: Vec<(u32, u32)>,
        chunk_offsets: Vec<u64>,
    }

    fn parse_esds_asc(esds_body: &[u8]) -> Option<[u8; 2]> {
        // Scan for DecoderSpecificInfo tag (0x05) inside esds body (after 4-byte FullBox header).
        let data = esds_body.get(4..)?;
        for i in 0..data.len() {
            if data[i] == 0x05 {
                let mut pos = i + 1;
                let mut len = 0usize;
                for _ in 0..4 {
                    let b = *data.get(pos)?;
                    pos += 1;
                    len = (len << 7) | usize::from(b & 0x7F);
                    if b & 0x80 == 0 {
                        break;
                    }
                }
                if (2..=16).contains(&len) && pos + 2 <= data.len() {
                    let b0 = data[pos];
                    let b1 = data[pos + 1];
                    let obj_type = (b0 >> 3) & 0x1F;
                    if (1..=5).contains(&obj_type) {
                        return Some([b0, b1]);
                    }
                }
            }
        }
        None
    }

    fn walk_boxes(data: &[u8], tables: &mut TrackTables) {
        let mut pos = 0usize;
        while pos + 8 <= data.len() {
            let size32 =
                u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
            let fourcc = &data[pos + 4..pos + 8];
            let (header_len, box_len) = if size32 == 1 {
                if pos + 16 > data.len() {
                    break;
                }
                let size64 = u64::from_be_bytes([
                    data[pos + 8],
                    data[pos + 9],
                    data[pos + 10],
                    data[pos + 11],
                    data[pos + 12],
                    data[pos + 13],
                    data[pos + 14],
                    data[pos + 15],
                ]) as usize;
                (16usize, size64)
            } else if size32 == 0 {
                (8usize, data.len() - pos)
            } else {
                (8usize, size32)
            };
            if box_len < header_len || pos + box_len > data.len() {
                break;
            }
            let body = &data[pos + header_len..pos + box_len];
            match fourcc {
                b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => walk_boxes(body, tables),
                b"stsd" if body.len() >= 8 => walk_boxes(&body[8..], tables),
                b"mp4a" if body.len() >= 28 => {
                    tables.channels = u16::from_be_bytes([body[16], body[17]]).clamp(1, 2) as u8;
                    let sr = u32::from_be_bytes([body[24], body[25], body[26], body[27]]) >> 16;
                    if sr > 0 {
                        tables.sample_rate = sr;
                    }
                    walk_boxes(&body[28..], tables);
                }
                b"esds" => {
                    if let Some(asc) = parse_esds_asc(body) {
                        tables.asc = Some(asc);
                    }
                }
                b"stsz" if body.len() >= 12 => {
                    let fixed_size = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                    let count = u32::from_be_bytes([body[8], body[9], body[10], body[11]]) as usize;
                    if fixed_size > 0 {
                        tables.sample_sizes = vec![fixed_size; count];
                    } else if body.len() >= 12 + count.saturating_mul(4) {
                        tables.sample_sizes = (0..count)
                            .map(|i| {
                                let o = 12 + i * 4;
                                u32::from_be_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]])
                            })
                            .collect();
                    }
                }
                b"stsc" if body.len() >= 8 => {
                    let count = u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize;
                    if body.len() >= 8 + count.saturating_mul(12) {
                        tables.stsc = (0..count)
                            .map(|i| {
                                let o = 8 + i * 12;
                                let first_chunk =
                                    u32::from_be_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]);
                                let spc =
                                    u32::from_be_bytes([body[o + 4], body[o + 5], body[o + 6], body[o + 7]]);
                                (first_chunk, spc)
                            })
                            .collect();
                    }
                }
                b"stco" if body.len() >= 8 => {
                    let count = u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize;
                    if body.len() >= 8 + count.saturating_mul(4) {
                        tables.chunk_offsets = (0..count)
                            .map(|i| {
                                let o = 8 + i * 4;
                                u64::from(u32::from_be_bytes([
                                    body[o],
                                    body[o + 1],
                                    body[o + 2],
                                    body[o + 3],
                                ]))
                            })
                            .collect();
                    }
                }
                b"co64" if body.len() >= 8 => {
                    let count = u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize;
                    if body.len() >= 8 + count.saturating_mul(8) {
                        tables.chunk_offsets = (0..count)
                            .map(|i| {
                                let o = 8 + i * 8;
                                u64::from_be_bytes([
                                    body[o],
                                    body[o + 1],
                                    body[o + 2],
                                    body[o + 3],
                                    body[o + 4],
                                    body[o + 5],
                                    body[o + 6],
                                    body[o + 7],
                                ])
                            })
                            .collect();
                    }
                }
                _ => {}
            }
            pos += box_len;
        }
    }

    let mut tables = TrackTables::default();
    walk_boxes(bytes, &mut tables);
    if tables.sample_sizes.is_empty() || tables.chunk_offsets.is_empty() {
        return None;
    }

    let sample_rate = if tables.sample_rate > 0 { tables.sample_rate } else { 48_000 };
    let channels = if tables.channels > 0 { tables.channels } else { 1 };
    let asc = tables.asc.unwrap_or_else(|| default_aac_lc_asc(sample_rate, channels));

    let mut frames = Vec::with_capacity(tables.sample_sizes.len());
    let mut sample_idx = 0usize;
    for (chunk_idx, &chunk_off) in tables.chunk_offsets.iter().enumerate() {
        if sample_idx >= tables.sample_sizes.len() {
            break;
        }
        let chunk_num = (chunk_idx + 1) as u32;
        let samples_in_chunk = tables
            .stsc
            .iter()
            .rev()
            .find(|&&(first, _)| first <= chunk_num)
            .map(|&(_, spc)| spc as usize)
            .unwrap_or(tables.sample_sizes.len());
        let mut off = chunk_off as usize;
        for _ in 0..samples_in_chunk {
            if sample_idx >= tables.sample_sizes.len() {
                break;
            }
            let sz = tables.sample_sizes[sample_idx] as usize;
            sample_idx += 1;
            let end = off.checked_add(sz)?;
            let slice = bytes.get(off..end)?;
            frames.push(slice.to_vec());
            off = end;
        }
    }

    if frames.is_empty() {
        return None;
    }
    Some(DemuxedM4a { sample_rate, asc, frames })
}

#[cfg(linux_ffmpeg_video)]
unsafe extern "C" {
    fn g7link_video_aac_decoder_create(
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> *mut std::ffi::c_void;
    fn g7link_video_aac_decoder_destroy(decoder: *mut std::ffi::c_void);
    fn g7link_video_aac_decoder_send(
        decoder: *mut std::ffi::c_void,
        bytes: *const u8,
        length: usize,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
    fn g7link_video_aac_decoder_receive(
        decoder: *mut std::ffi::c_void,
        pcm: *mut *const i16,
        frames: *mut usize,
        sample_rate: *mut std::ffi::c_int,
        channels: *mut std::ffi::c_int,
        error: *mut std::ffi::c_char,
        capacity: usize,
    ) -> std::ffi::c_int;
}

#[cfg(linux_ffmpeg_video)]
pub(super) fn decode_m4a_to_pcm_s16le(m4a_bytes: &[u8]) -> Option<(u32, u8, Vec<i16>)> {
    let demuxed = demux_m4a_aac(m4a_bytes)?;

    let obj_type = ((demuxed.asc[0] >> 3) & 0x1F).max(1);
    let profile = (obj_type - 1) & 0x03;
    let freq_idx = ((demuxed.asc[0] & 0x07) << 1) | ((demuxed.asc[1] >> 7) & 0x01);
    let chan_cfg = ((demuxed.asc[1] >> 3) & 0x0F).clamp(1, 2);

    unsafe {
        let mut error = [0 as std::ffi::c_char; 256];
        let dec = g7link_video_aac_decoder_create(error.as_mut_ptr(), error.len());
        if dec.is_null() {
            return None;
        }
        struct Guard(*mut std::ffi::c_void);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe { g7link_video_aac_decoder_destroy(self.0) };
            }
        }
        let guard = Guard(dec);

        let mut sample_rate = demuxed.sample_rate;
        let mut out_channels = chan_cfg;
        let mut pcm_samples = Vec::new();

        let drain_frames = |dec: *mut std::ffi::c_void,
                            sample_rate: &mut u32,
                            out_channels: &mut u8,
                            pcm_samples: &mut Vec<i16>| {
            let mut err = [0 as std::ffi::c_char; 256];
            loop {
                let mut pcm_ptr: *const i16 = std::ptr::null();
                let mut frames = 0usize;
                let mut sr = 0 as std::ffi::c_int;
                let mut ch = 0 as std::ffi::c_int;
                let status = g7link_video_aac_decoder_receive(
                    dec,
                    &mut pcm_ptr,
                    &mut frames,
                    &mut sr,
                    &mut ch,
                    err.as_mut_ptr(),
                    err.len(),
                );
                if status <= 0 {
                    break;
                }
                if sr >= 8_000 {
                    *sample_rate = sr as u32;
                }
                if (1..=2).contains(&ch) {
                    *out_channels = ch as u8;
                }
                if !pcm_ptr.is_null() && frames > 0 {
                    let count = frames * usize::from((*out_channels).clamp(1, 2));
                    pcm_samples.extend_from_slice(std::slice::from_raw_parts(pcm_ptr, count));
                }
            }
        };

        let mut adts_buf = Vec::new();
        for raw_frame in &demuxed.frames {
            let full_len = (7 + raw_frame.len()) as u32;
            let header: [u8; 7] = [
                0xFF,
                0xF1,
                (profile << 6) | ((freq_idx & 0x0F) << 2) | ((chan_cfg >> 2) & 0x01),
                ((chan_cfg & 0x03) << 6) | (((full_len >> 11) & 0x03) as u8),
                ((full_len >> 3) & 0xFF) as u8,
                (((full_len & 0x07) as u8) << 5) | 0x1F,
                0xFC,
            ];
            adts_buf.clear();
            adts_buf.extend_from_slice(&header);
            adts_buf.extend_from_slice(raw_frame);

            if g7link_video_aac_decoder_send(
                guard.0,
                adts_buf.as_ptr(),
                adts_buf.len(),
                error.as_mut_ptr(),
                error.len(),
            ) >= 0
            {
                drain_frames(guard.0, &mut sample_rate, &mut out_channels, &mut pcm_samples);
            }
        }
        let _ = g7link_video_aac_decoder_send(guard.0, std::ptr::null(), 0, error.as_mut_ptr(), error.len());
        drain_frames(guard.0, &mut sample_rate, &mut out_channels, &mut pcm_samples);

        if pcm_samples.is_empty() {
            return None;
        }
        Some((sample_rate, out_channels, pcm_samples))
    }
}

#[cfg(not(linux_ffmpeg_video))]
pub(super) fn decode_m4a_to_pcm_s16le(_m4a_bytes: &[u8]) -> Option<(u32, u8, Vec<i16>)> {
    None
}
