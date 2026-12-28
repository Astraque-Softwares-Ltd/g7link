// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut recording is made with on this computer.

use crate::{
    recorder::{
        quality::{Codec, Recipe, Shape},
        take::{Encode, SOUND_BITRATE, open_screen_encoder},
    },
    sys::{
        fmp4::{AudioTrack, VIDEO_TIMESCALE, VideoCodec, read::Reader},
        h264::{Decoder, Picture},
        mp4::LiveAac,
    },
};

use super::save::{Decode, Tools};

pub(crate) const HERE: Tools<'static> =
    Tools { decoder: &decoder, encoder: &encoder, fps: &fps, silence: &silence };

/// Decodes with the graphics card, or without it where that fails.
pub(crate) struct Pictures {
    decoder: Decoder,
    /// It has given a picture.
    works: bool,
}

/// Graphics cards and decoders tried for the first picture.
const MOST_TRIES: usize = 8;

impl Pictures {
    pub(crate) fn new(codec: VideoCodec) -> Result<Self, String> {
        let codec = if codec == VideoCodec::H264 { "h264" } else { "h265" };
        let decoder = Decoder::new_gpu(codec).map_err(|error| error.to_string())?;
        Ok(Self { decoder, works: false })
    }

    pub(crate) fn decode(&mut self, annexb: &[u8]) -> Result<Vec<Picture>, String> {
        let mut tries = 1;
        loop {
            match self.decoder.decode(annexb, 0) {
                Ok(pictures) => {
                    self.works |= !pictures.is_empty();
                    return Ok(pictures);
                }
                // The next one it has gets the keyframe again.
                Err(_) if !self.works && tries < MOST_TRIES => tries += 1,
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    /// What comes next doesn't follow from what came before.
    pub(crate) fn jump(&mut self) {
        self.decoder.flush();
    }
}

impl Decode for Pictures {
    fn decode(&mut self, annexb: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        Ok(Pictures::decode(self, annexb)?.into_iter().map(tight).collect())
    }
}

/// The picture without padding.
fn tight(picture: Picture) -> Vec<u8> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    if picture.stride == width && picture.plane_rows == height {
        return picture.nv12;
    }
    let mut nv12 = Vec::with_capacity(width * height * 3 / 2);
    let rows = (0..height).chain(picture.plane_rows..picture.plane_rows + height / 2);
    for row in rows {
        nv12.extend_from_slice(&picture.nv12[row * picture.stride..][..width]);
    }
    nv12
}

fn decoder(codec: VideoCodec) -> Result<Box<dyn Decode>, String> {
    Ok(Box::new(Pictures::new(codec)?))
}

/// How a recording was encoded. One that doesn't say is looked at.
fn recipe(reader: &Reader) -> Recipe {
    let track = reader.pictures.track;
    let told = Recipe::from_bytes(&reader.pictures.about, track.width, track.height);
    told.unwrap_or_else(|| {
        let samples = &reader.pictures.samples;
        let secs = (samples.end() as f64 / f64::from(VIDEO_TIMESCALE)).max(0.1);
        let bytes: u64 = samples.iter().map(|sample| u64::from(sample.size)).sum();
        let fps = if samples.len() as f64 / secs > 35.0 { 60 } else { 30 };
        let codec = if track.codec == VideoCodec::H264 { Codec::H264 } else { Codec::Hevc };
        Recipe {
            shape: Shape { codec, ..Shape::new(track.width, track.height, fps) },
            // Half as much again: the screen may have stood still for most of it.
            bitrate: (bytes as f64 * 12.0 / secs).clamp(2e6, 1e8) as u32,
        }
    })
}

fn encoder(reader: &Reader) -> Result<Box<dyn Encode>, String> {
    open_screen_encoder(recipe(reader))
}

fn fps(reader: &Reader) -> u32 {
    recipe(reader).shape.fps
}

fn silence(track: AudioTrack) -> Result<Vec<u8>, String> {
    if track.channels != 2 {
        return Err("only stereo sound can be made here".into());
    }
    let mut encoder = LiveAac::new(track.sample_rate, SOUND_BITRATE)?;
    let mut silence = Vec::new();
    encoder.encode(&[0; 2 * 1024 * 4], |frame| silence = frame.to_vec())?;
    encoder.encode(&[], |frame| silence = frame.to_vec())?;
    if silence.is_empty() { Err("the sound encoder gave nothing".into()) } else { Ok(silence) }
}
