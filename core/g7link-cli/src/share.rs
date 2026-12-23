// SPDX-License-Identifier: GPL-3.0-or-later
//! As a phone: its screen, apps, camera and microphone, streamed to a PC.

use std::time::Duration;

use crate::args::{Cli, Command};
use crate::events::watch;
use crate::pictures::sample_icon;
use crate::sound::{read_wav, stream_sound};
use crate::targets::{resolve, wait_until_online};
use crate::{node_power, with_base_caps};
use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, Node, Notification, NotificationAction};

/// PCs that asked for the microphone.
pub(super) static MIC_ASKS: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<DeviceId>> =
    std::sync::OnceLock::new();

/// PCs that asked for the screen or an app (whether they want the sound,
/// and the session), for `screen`.
pub(super) static SCREEN_ASKS: std::sync::OnceLock<
    tokio::sync::mpsc::UnboundedSender<(DeviceId, bool, u32)>,
> = std::sync::OnceLock::new();
/// Whether `screen` offers apps in windows.
pub(super) static SCREEN_APPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Active `screen` sessions: (session, pending resize (width, height), stream).
pub(super) type ScreenSession =
    (u32, std::sync::Arc<std::sync::Mutex<Option<(u32, u32)>>>, std::sync::Arc<g7link_core::MirrorStream>);
pub(super) static SCREEN_SESSIONS: std::sync::Mutex<Vec<ScreenSession>> = std::sync::Mutex::new(Vec::new());
pub(super) static WEBCAM_ASKS: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<(DeviceId, String)>> =
    std::sync::OnceLock::new();
pub(super) static WEBCAM_SESSIONS: std::sync::Mutex<
    Vec<(DeviceId, std::sync::Arc<g7link_core::MirrorStream>)>,
> = std::sync::Mutex::new(Vec::new());

pub(super) async fn run_share(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Mic { device, seconds, wav, wait } => {
            if !cli.as_phone {
                bail!("phones lend their microphone: add --as-phone");
            }
            // The WAV's samples, or silence made 10 ms at a time.
            let samples = match wav {
                Some(path) => {
                    let bytes = std::fs::read(path).context("can't read the WAV")?;
                    match read_wav(&bytes) {
                        Some((48_000, 1, samples)) => Some(samples.to_vec()),
                        _ => bail!("the WAV must be 16-bit mono at 48 kHz"),
                    }
                }
                None => None,
            };
            let (asked, mut asks) = tokio::sync::mpsc::unbounded_channel();
            let _ = MIC_ASKS.set(asked);
            let mut caps = cli.offers.clone();
            caps.push(g7link_core::MIC_STREAM.into());
            node.update_power(node_power(cli), with_base_caps(caps)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            println!("Waiting for the PC to ask for the microphone.");
            let asked_by = tokio::time::timeout(std::time::Duration::from_secs(*wait), asks.recv())
                .await
                .ok()
                .flatten()
                .context("the PC didn't ask")?;
            if asked_by != id {
                bail!("another PC asked");
            }
            let stream = node.mic_open(id).await.context("can't open the microphone stream")?;
            let seconds = *seconds as usize;
            // Sending waits for room, so it runs off the async threads.
            let sent = tokio::task::spawn_blocking(move || {
                let config = g7link_core::MirrorAudioConfig {
                    codec: g7link_core::MIRROR_PCM.into(),
                    rate: 48_000,
                    channels: 1,
                };
                stream.send(g7link_core::PacketKind::Config, 0, config.to_cbor());
                let started = std::time::Instant::now();
                let mut sent = 0usize;
                // 10 ms at a time, in real time.
                let silence = [0u8; 960];
                let chunks: Box<dyn Iterator<Item = &[u8]>> = match &samples {
                    Some(samples) => Box::new(samples.chunks(960)),
                    None => Box::new(std::iter::repeat(&silence[..])),
                };
                for (i, chunk) in chunks.take(seconds.saturating_mul(100)).enumerate() {
                    let due = std::time::Duration::from_millis(i as u64 * 10);
                    if let Some(wait) = due.checked_sub(started.elapsed()) {
                        std::thread::sleep(wait);
                    }
                    if stream.send(g7link_core::PacketKind::Frame, i as u64 * 10_000, chunk.to_vec())
                        == g7link_core::MirrorSend::Closed
                    {
                        println!("The PC stopped listening.");
                        break;
                    }
                    sent += chunk.len();
                }
                stream.close();
                sent
            })
            .await?;
            node.mic_stop(id).await;
            println!("Sent {} ms of sound.", sent / 96);
        }
        Command::Screen { video, width, height, fps, sound, apps } => {
            if !cli.as_phone {
                bail!("screens are shared by phones: add --as-phone");
            }
            let stream = std::fs::read(video).context("can't read the video")?;
            let units = access_units(&stream);
            if units.is_empty() {
                bail!("no access unit delimiters in the video");
            }
            let sound = sound.as_deref().map(std::fs::read).transpose().context("can't read the sound")?;
            let sound = match &sound {
                Some(bytes) => {
                    let (rate, channels, samples) = read_wav(bytes).context("not a 16-bit PCM WAV file")?;
                    Some((rate, channels, std::sync::Arc::new(samples.to_vec())))
                }
                None => None,
            };
            let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
            let _ = SCREEN_ASKS.set(asks);
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::MIRROR_CAPTURE.into());
            if sound.is_some() {
                offers.push(g7link_core::MIRROR_AUDIO_PLAYBACK.into());
            }
            if *apps {
                SCREEN_APPS.store(true, std::sync::atomic::Ordering::Relaxed);
                offers.push(g7link_core::MIRROR_VIRTUAL_DISPLAY.into());
                offers.push("notify.mirror".into());
            }
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            if *apps {
                if let Ok(paired) = node.paired_devices()
                    && let Some(first) = paired.first()
                {
                    let _ =
                        tokio::time::timeout(Duration::from_secs(3), wait_until_online(node, first.id)).await;
                }
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64);
                node.notification_posted(Notification {
                    key: "cli|screen|chat".into(),
                    app: "com.example.chat".into(),
                    app_name: "Chat".into(),
                    title: Some("Alice".into()),
                    text: Some("Tap to open Chat in an app window".into()),
                    sub: None,
                    when: now_ms,
                    actions: vec![NotificationAction {
                        id: "read".into(),
                        title: "Mark as read".into(),
                        reply: false,
                    }],
                    silent: true,
                    ongoing: false,
                    icon: Some(sample_icon(2)),
                    image: None,
                    live: None,
                    conversation: None,
                })
                .await;
            }
            println!("Sharing a {width}x{height} screen ({} frames) with PCs that ask.", units.len());
            let streamer = node.clone();
            let (width, height, fps) = (*width, *height, *fps);
            tokio::spawn(async move {
                while let Some((pc, wants_sound, session)) = asked.recv().await {
                    let mirror = match streamer.mirror_open(pc).await {
                        Ok(mirror) => std::sync::Arc::new(mirror),
                        Err(e) => {
                            println!("Couldn't open the stream: {e}");
                            continue;
                        }
                    };
                    let pending = std::sync::Arc::new(std::sync::Mutex::new(None));
                    {
                        let mut sessions = SCREEN_SESSIONS.lock().unwrap();
                        sessions.retain(|(s, _, old)| {
                            if *s == session {
                                old.close();
                                false
                            } else {
                                true
                            }
                        });
                        sessions.push((session, pending.clone(), mirror.clone()));
                    }
                    let units = units.clone();
                    std::thread::spawn(move || {
                        stream_screen(&mirror, &units, width, height, fps, session, &pending)
                    });
                    if let (true, Some((rate, channels, samples))) = (wants_sound, sound.clone()) {
                        match streamer.mirror_open_audio(pc).await {
                            Ok(stream) => {
                                std::thread::spawn(move || stream_sound(&stream, rate, channels, &samples));
                            }
                            Err(e) => println!("Couldn't open the sound stream: {e}"),
                        }
                    }
                }
            });
            watch(node, false).await?;
        }
        Command::Webcam { video, width, height, fps, camera, to } => {
            if !cli.as_phone {
                bail!("webcams are shared by phones: add --as-phone");
            }
            let stream = std::fs::read(video).context("can't read the video")?;
            let units = std::sync::Arc::new(access_units(&stream));
            if units.is_empty() {
                bail!("no access unit delimiters in the video");
            }
            let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
            let _ = WEBCAM_ASKS.set(asks.clone());
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::WEBCAM_STREAM.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            println!("Sharing a {width}x{height} webcam ({} frames) with PCs.", units.len());
            if let Some(target) = to {
                let pc = resolve(node, target)?;
                wait_until_online(node, pc).await?;
                let _ = asks.send((pc, camera.clone()));
            }
            let streamer = node.clone();
            let (width, height, fps) = (*width, *height, *fps);
            tokio::spawn(async move {
                while let Some((pc, cam)) = asked.recv().await {
                    let webcam = match streamer.webcam_open(pc).await {
                        Ok(s) => std::sync::Arc::new(s),
                        Err(e) => {
                            println!("Couldn't open the webcam stream: {e}");
                            continue;
                        }
                    };
                    {
                        let mut sessions = WEBCAM_SESSIONS.lock().unwrap();
                        sessions.retain(|(p, old)| {
                            if *p == pc {
                                old.close();
                                false
                            } else {
                                true
                            }
                        });
                        sessions.push((pc, webcam.clone()));
                    }
                    let units = units.clone();
                    std::thread::spawn(move || stream_webcam(&webcam, &units, width, height, fps, &cam));
                }
            });
            watch(node, false).await?;
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}

/// Splits an Annex B stream at its access unit delimiters (a 4-byte start
/// code, then NAL type 9).
fn access_units(stream: &[u8]) -> Vec<Vec<u8>> {
    let starts: Vec<usize> =
        (0..stream.len()).filter(|&i| stream[i..].starts_with(&[0, 0, 0, 1, 9])).collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &s)| stream[s..*starts.get(n + 1).unwrap_or(&stream.len())].to_vec())
        .collect()
}

/// Whether an access unit holds an IDR picture (NAL type 5).
fn is_keyframe(unit: &[u8]) -> bool {
    unit.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
}

/// Streams `units` in a loop at `fps` until the PC stops watching.
fn stream_screen(
    mirror: &g7link_core::MirrorStream,
    units: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: u32,
    session: u32,
    pending: &std::sync::Mutex<Option<(u32, u32)>>,
) {
    use g7link_core::{MirrorSend, PacketKind};
    let config = g7link_core::MirrorConfig { codec: "h264".into(), width, height, session }.to_cbor();
    if mirror.send(PacketKind::Config, 0, config) == MirrorSend::Closed {
        return;
    }
    let keyframe = units.iter().find(|u| is_keyframe(u));
    let frame = std::time::Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
    let started = std::time::Instant::now();
    let mut dropped = 0u32;
    for (n, unit) in units.iter().cycle().enumerate() {
        let due = started + frame * n as u32;
        if let Some(wait) = due.checked_duration_since(std::time::Instant::now()) {
            std::thread::sleep(wait);
        }
        let time = started.elapsed().as_micros() as u64;
        if let Some((w, h)) = pending.lock().unwrap().take() {
            let cfg =
                g7link_core::MirrorConfig { codec: "h264".into(), width: w, height: h, session }.to_cbor();
            if mirror.send(PacketKind::Config, time, cfg) == MirrorSend::Closed {
                break;
            }
            if let Some(kf) = keyframe
                && mirror.send(PacketKind::Keyframe, time, kf.clone()) == MirrorSend::Closed
            {
                break;
            }
        }
        let kind = if is_keyframe(unit) { PacketKind::Keyframe } else { PacketKind::Frame };
        match mirror.send(kind, time, unit.clone()) {
            MirrorSend::Queued => {}
            MirrorSend::NeedKeyframe | MirrorSend::Dropped => dropped += 1,
            MirrorSend::Closed => break,
        }
    }
    println!("Stopped sharing the screen ({dropped} frames dropped to keep up).");
}

fn stream_webcam(
    webcam: &g7link_core::MirrorStream,
    units: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: u32,
    camera: &str,
) {
    use g7link_core::{MirrorSend, PacketKind};
    let config = g7link_core::WebcamConfig {
        codec: g7link_core::WEBCAM_H264.into(),
        width,
        height,
        camera: camera.into(),
        fps,
        max_height: 2160,
    }
    .to_cbor();
    if webcam.send(PacketKind::Config, 0, config) == MirrorSend::Closed {
        return;
    }
    let frame = std::time::Duration::from_secs_f64(1.0 / f64::from(fps.max(1)));
    let started = std::time::Instant::now();
    let mut dropped = 0u32;
    for (n, unit) in units.iter().cycle().enumerate() {
        let due = started + frame * n as u32;
        if let Some(wait) = due.checked_duration_since(std::time::Instant::now()) {
            std::thread::sleep(wait);
        }
        let time = started.elapsed().as_micros() as u64;
        let kind = if is_keyframe(unit) { PacketKind::Keyframe } else { PacketKind::Frame };
        match webcam.send(kind, time, unit.clone()) {
            MirrorSend::Queued => {}
            MirrorSend::NeedKeyframe | MirrorSend::Dropped => dropped += 1,
            MirrorSend::Closed => break,
        }
    }
    println!("Stopped sharing the webcam ({dropped} frames dropped to keep up).");
}
