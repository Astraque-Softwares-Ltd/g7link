// SPDX-License-Identifier: GPL-3.0-or-later
//! A stream from another device, saved to a file: a phone's screen or app, or what a PC plays.

use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, Node, NodeEvent};
use tokio::sync::broadcast::error::RecvError;

use crate::args::{Cli, Command};
use crate::sound::write_wav;
use crate::targets::{resolve, wait_until_online};
use crate::{node_power, with_base_caps};

/// Where `mirror` saves the video, and what arrived.
pub(super) static RECORDING: std::sync::OnceLock<std::sync::Arc<Recording>> = std::sync::OnceLock::new();

#[derive(Debug, Default)]
pub(super) struct Recording {
    file: std::sync::Mutex<Option<std::fs::File>>,
    stats: std::sync::Mutex<RecordingStats>,
    /// The sound's format and samples, when asked for.
    sound: std::sync::Mutex<(Option<g7link_core::MirrorAudioConfig>, Vec<u8>)>,
}

#[derive(Debug, Default, Clone, Copy)]
struct RecordingStats {
    frames: u32,
    keyframes: u32,
    bytes: u64,
    size: Option<(u32, u32)>,
}

impl g7link_core::MirrorSink for Recording {
    fn config(&self, config: g7link_core::MirrorConfig) {
        println!("The phone streams {}x{} {}.", config.width, config.height, config.codec);
        self.stats.lock().unwrap().size = Some((config.width, config.height));
    }
    fn packet(&self, keyframe: bool, _time_us: u64, data: Vec<u8>) {
        use std::io::Write;
        let mut stats = self.stats.lock().unwrap();
        stats.frames += 1;
        stats.keyframes += u32::from(keyframe);
        stats.bytes += data.len() as u64;
        let mut file = self.file.lock().unwrap();
        if let Some(Err(e)) = file.as_mut().map(|f| f.write_all(&data)) {
            eprintln!("Can't write the recording ({e}); it stops here.");
            *file = None;
        }
    }
    fn ended(&self) {
        println!("The stream ended.");
    }
    fn audio_config(&self, config: g7link_core::MirrorAudioConfig) {
        println!("The phone streams its sound: {} Hz, {} channels.", config.rate, config.channels);
        self.sound.lock().unwrap().0 = Some(config);
    }
    fn audio(&self, _time_us: u64, data: Vec<u8>) {
        self.sound.lock().unwrap().1.extend_from_slice(&data);
    }
    fn audio_ended(&self) {
        println!("The sound ended.");
    }
}

/// A Play on phone offer from a PC: (PC, player, title, a file to play itself).
pub(super) type WatchOffer = (DeviceId, String, Option<String>, Option<g7link_core::WatchFile>);
/// Play on phone offers from PCs.
pub(super) static WATCH_OFFERS: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<WatchOffer>> =
    std::sync::OnceLock::new();

pub(super) async fn run_mirror(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Apps { device, at } => {
            let id = resolve(node, device)?;
            if !at.is_empty() {
                node.add_known_addrs(id, at);
            }
            wait_until_online(node, id).await?;
            for app in node.mirror_apps(id).await.context("no apps")? {
                println!(
                    "{:<40} {}{}",
                    app.pkg,
                    app.label,
                    app.icon.map(|i| format!(" ({} B icon)", i.len())).unwrap_or_default()
                );
            }
        }
        Command::Mirror { device, out, seconds, at, sound, app, tap, resize } => {
            let recording = std::sync::Arc::new(Recording::default());
            *recording.file.lock().unwrap() =
                Some(std::fs::File::create(out).context("can't create the file")?);
            let _ = RECORDING.set(recording.clone());
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::MIRROR_VIEW.into());
            if sound.is_some() {
                offers.push(g7link_core::MIRROR_LISTEN.into());
            }
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            if !at.is_empty() {
                node.add_known_addrs(id, at);
            }
            wait_until_online(node, id).await?;
            // An app window is a session of its own.
            let session = u32::from(app.is_some());
            let options = g7link_core::MirrorStart {
                max_size: 1920,
                fps: 60,
                bitrate: 8_000_000,
                audio: sound.is_some() && app.is_none(),
                session,
                app: app.clone(),
                stay_awake: false,
                screen_off: false,
                watch: None,
                sound_only: false,
                apps_only: false,
                agent: None,
            };
            node.mirror_start(id, options).await.context("the phone didn't ask its user")?;
            println!(
                "Asked the phone; accept on the phone. Recording for {seconds} s after the first frame."
            );
            let mut events = node.events();
            loop {
                if let Ok(NodeEvent::Mirroring { on: true, .. }) = events.recv().await {
                    break;
                }
            }
            let started = std::time::Instant::now();
            if let Some(dim) = resize {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let (w, h) = dim.split_once('x').context("--resize takes WxH")?;
                let (w, h): (u32, u32) = (w.trim().parse()?, h.trim().parse()?);
                node.mirror_resize(id, session, w, h).await.context("resize not sent")?;
                println!("Resized to {w}x{h}.");
            }
            for at in tap {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let (x, y) = at.split_once(',').context("--tap takes x,y")?;
                let (x, y): (f32, f32) = (x.trim().parse()?, y.trim().parse()?);
                use g7link_core::{MirrorInput, TouchAction};
                for action in [TouchAction::Down, TouchAction::Up] {
                    node.mirror_input(id, session, MirrorInput::Touch { action, x, y })
                        .await
                        .context("not sent")?;
                }
                println!("Tapped {x},{y}.");
            }
            let left = std::time::Duration::from_secs(*seconds).saturating_sub(started.elapsed());
            let _ = tokio::time::timeout(left, async {
                loop {
                    if let Ok(NodeEvent::Mirroring { session: s, on: false, .. }) = events.recv().await
                        && s == session
                    {
                        break;
                    }
                }
            })
            .await;
            node.mirror_stop(id, session).await;
            let RecordingStats { frames, keyframes, bytes, size } = *recording.stats.lock().unwrap();
            let secs = started.elapsed().as_secs_f64();
            println!(
                "{frames} frames ({keyframes} keyframes) in {secs:.1} s: {:.1} fps, {:.1} Mbit/s{}",
                f64::from(frames) / secs,
                bytes as f64 * 8.0 / secs / 1e6,
                size.map(|(w, h)| format!(", {w}x{h}")).unwrap_or_default()
            );
            if let Some(path) = sound {
                let (config, samples) = std::mem::take(&mut *recording.sound.lock().unwrap());
                match config {
                    Some(config) => {
                        let peak = samples
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|s| i16::from_le_bytes(*s).unsigned_abs())
                            .max()
                            .unwrap_or(0);
                        let ms = samples.len() as u64 * 1000
                            / (u64::from(config.rate) * config.frame_bytes() as u64);
                        write_wav(path, config.rate, config.channels, &samples)
                            .context("can't save the sound")?;
                        println!("Sound: {ms} ms, peak {peak} of 32767.");
                    }
                    None => println!("No sound came."),
                }
            }
        }
        Command::Watch { device, out, seconds, sound, wait } => {
            if !cli.as_phone {
                bail!("phones watch what a PC plays: add --as-phone");
            }
            let recording = std::sync::Arc::new(Recording::default());
            *recording.file.lock().unwrap() =
                Some(std::fs::File::create(out).context("can't create the file")?);
            let _ = RECORDING.set(recording.clone());
            let (offered, mut offers) = tokio::sync::mpsc::unbounded_channel();
            let _ = WATCH_OFFERS.set(offered);
            let mut caps = cli.offers.clone();
            caps.push(g7link_core::MEDIA_WATCH.into());
            caps.push(g7link_core::MIRROR_VIEW.into());
            node.update_power(node_power(cli), with_base_caps(caps)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            println!("Waiting for the PC to offer something to watch (Play on phone on its media card).");
            let (player, file) = tokio::time::timeout(std::time::Duration::from_secs(*wait), async {
                while let Some((from, player, _, file)) = offers.recv().await {
                    if from == id {
                        return Some((player, file));
                    }
                }
                None
            })
            .await
            .ok()
            .flatten()
            .context("no offer came")?;
            // A video file: read it all from the PC, as the phone's player would.
            if let Some(file) = file {
                use std::io::Write;
                drop(recording.file.lock().unwrap().take());
                let mut saved = std::fs::File::create(out).context("can't create the file")?;
                let started = std::time::Instant::now();
                let mut offset = 0u64;
                while offset < file.size {
                    let (size, bytes) = node
                        .watch_file_read(id, offset, g7link_core::MEDIA_WATCH_MAX_READ)
                        .await
                        .context("the PC didn't send the file")?;
                    if bytes.is_empty() || size != file.size || offset + bytes.len() as u64 > file.size {
                        bail!("the PC sent {} bytes at {offset} of {size}", bytes.len());
                    }
                    saved.write_all(&bytes)?;
                    offset += bytes.len() as u64;
                }
                let secs = started.elapsed().as_secs_f64().max(0.001);
                println!(
                    "Read {} ({offset} bytes) in {secs:.1} s, {:.1} MB/s; it plays from {} ms.",
                    file.name,
                    offset as f64 / secs / 1e6,
                    file.position
                );
                return Ok(());
            }
            let mut events = node.events();
            let options = g7link_core::MirrorStart {
                max_size: 1920,
                fps: 30,
                bitrate: 8_000_000,
                audio: true,
                session: g7link_core::MIRROR_SCREEN,
                app: None,
                stay_awake: false,
                screen_off: false,
                watch: Some(player.clone()),
                sound_only: false,
                apps_only: false,
                agent: None,
            };
            node.mirror_start(id, options).await.context("the PC didn't stream it")?;
            println!("Watching {player}; recording for {seconds} s after the first frame.");
            loop {
                if let Ok(NodeEvent::Mirroring { on: true, .. }) = events.recv().await {
                    break;
                }
            }
            let started = std::time::Instant::now();
            let mut sound_bytes: Vec<u8> = Vec::new();
            let mut sound_format = None;
            let _ = tokio::time::timeout(std::time::Duration::from_secs(*seconds), async {
                loop {
                    match events.recv().await {
                        Ok(NodeEvent::PcAudioFrame { device, sample_rate, channels, pcm, .. })
                            if device == id =>
                        {
                            sound_format = Some((sample_rate, channels));
                            sound_bytes.extend_from_slice(&pcm);
                        }
                        Ok(NodeEvent::Mirroring { on: false, .. }) => break,
                        Err(RecvError::Closed) => break,
                        _ => {}
                    }
                }
            })
            .await;
            node.mirror_stop(id, g7link_core::MIRROR_SCREEN).await;
            let RecordingStats { frames, keyframes, bytes, size } = *recording.stats.lock().unwrap();
            let secs = started.elapsed().as_secs_f64();
            println!(
                "{frames} frames ({keyframes} keyframes) in {secs:.1} s: {:.1} fps, {:.1} Mbit/s{}",
                f64::from(frames) / secs,
                bytes as f64 * 8.0 / secs / 1e6,
                size.map(|(w, h)| format!(", {w}x{h}")).unwrap_or_default()
            );
            match sound_format {
                Some((rate, channels)) => {
                    let ms = sound_bytes.len() as u64 * 1000 / (u64::from(rate) * u64::from(channels) * 2);
                    println!("Sound: {ms} ms at {rate} Hz, {channels} channels.");
                    if let Some(path) = sound {
                        write_wav(path, rate, channels, &sound_bytes).context("can't save the sound")?;
                    }
                }
                None => println!("No sound came."),
            }
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}
