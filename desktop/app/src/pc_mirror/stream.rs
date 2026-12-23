// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture loop: the screen, or one window, encoded and sent to the phone at the
//! rate the link carries.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use g7link_core::{CapturePrompt, DeviceId, MirrorConfig, MirrorSend, MirrorStart, PacketKind};

use super::encoder::{ScreenEncoder, new_pc_encoder_with_fallback};
use super::pacing::{FrameGate, FrameSlot, Next, Pacing, Stats, monotonic_us};
use super::pixels::bgra_to_nv12_padded;
use super::screencast::{screen_dimensions, screencast_slot, stop_wayland_screencast, uses_screencast};
use super::size::{MAX_BITRATE, MIN_BITRATE, SOFTWARE_MAX_EDGE, StreamSize, bitrate_floor, stream_bitrate};
use super::sound::SoundToPhone;
use super::x11::capture_screen;
use super::{ACTIVE, cleanup_session};
use crate::{core_host, sys};

/// How long Play on phone looks for the player's window before streaming
/// the screen instead.
const FIND_WINDOW: Duration = Duration::from_secs(5);
/// A measure of the link over fewer bytes than this says how late they
/// were, not what the link carries (a quiet screen, the phone's radio
/// asleep for a moment): the bitrate stays. Larger than a keyframe, so
/// one late keyframe isn't taken for a slow link.
const MIN_MEASURED_BYTES: u64 = 256 * 1024;
/// How long the link must have carried everything before the bitrate
/// steps back up, and how often it then does, a quarter at a time. From
/// the lowest bitrate to 4 Mbit/s that is about half a minute; it used to
/// be over a minute and a half.
const RAISE_AFTER_CLEAN: Duration = Duration::from_secs(4);
const RAISE_EVERY: Duration = Duration::from_secs(3);

/// How long the loop waits for a new picture before it looks again at
/// what else may have changed (a keyframe asked for, the stop, the stats).
const IDLE_WAIT: Duration = Duration::from_millis(50);
/// How often a held stream is looked at again.
const HOLD_POLL: Duration = Duration::from_millis(5);
/// A keyframe at least this often, also of a still screen: a phone that
/// lost its place without noticing finds it again.
const SAFETY_KEYFRAME: Duration = Duration::from_secs(30);
/// How often the stats line is logged.
const STATS_EVERY: Duration = Duration::from_secs(10);
/// A keyframe the running encoder can't make comes from a new one, at most this often.
const REBUILD_FOR_KEYFRAME_EVERY: Duration = Duration::from_millis(1400);
/// A screencast that stopped this soon after it opened isn't opened again.
const RECAST_AFTER: Duration = Duration::from_secs(10);
/// `mirror.notice` codes for the phone (docs/protocol/mirror.md §2): the
/// portal asks someone at this PC first; the player's window is gone.
const NOTICE_PROMPT: &str = "prompt";
const NOTICE_NO_WINDOW: &str = "no_window";

/// Tells the phone something about the screen it's shown (`mirror.notice`).
fn tell_phone(peer: DeviceId, code: &'static str) {
    if let Some(node) = core_host::node() {
        core_host::spawn(async move {
            if let Err(error) = node.mirror_notice(peer, g7link_core::MIRROR_SCREEN, code).await {
                tracing::debug!(%error, code, "couldn't tell the phone");
            }
        });
    }
}

pub(super) fn run_capture_loop(
    peer: DeviceId,
    options: MirrorStart,
    stop: Arc<AtomicBool>,
    force_keyframe: Arc<AtomicBool>,
) {
    let Some(node) = core_host::node() else {
        cleanup_session(&stop);
        return;
    };
    let runtime = &core_host::host().runtime;
    let Ok(sender) = runtime.block_on(node.mirror_open(peer)) else {
        tracing::warn!(%peer, "couldn't open PC mirror stream to phone");
        cleanup_session(&stop);
        return;
    };

    let fps = options.fps.clamp(10, 60);
    let asked = options.bitrate.clamp(MIN_BITRATE, MAX_BITRATE);
    let floor = bitrate_floor(asked);
    // The most this stream is given, from its size once that's known.
    let mut ceiling = asked;
    // Lowered when the link can't keep up (frames dropped to hold the delay down),
    // raised back once it has been clean for a while.
    let mut bitrate = asked;
    let frame_interval = Duration::from_micros(1_000_000 / u64::from(fps));
    let dur_hns = (10_000_000 / u64::from(fps)) as i64;

    let mut codec = if node.mirror_codecs(peer).is_ok_and(|codecs| codecs.iter().any(|c| c == "h265")) {
        "h265".to_owned()
    } else {
        "h264".to_owned()
    };

    let mut bgra = Vec::new();
    // The last picture encoded, to tell one that didn't change.
    let mut last_bgra = Vec::new();
    let mut nv12 = Vec::new();
    let mut stream_size: Option<StreamSize> = None;
    let mut encoded_size: Option<StreamSize> = None;
    // The longest side asked for; lower when encoding falls to software.
    let mut max_size = options.max_size;
    let mut encoder: Option<ScreenEncoder> = None;
    let mut encoder_name = String::new();
    let started = Instant::now();
    let mut last_reinit = Instant::now() - Duration::from_secs(5);
    let mut rebuild_for_keyframe = false;
    let mut last_drop: Option<Instant> = None;
    let mut last_rate_change = Instant::now();
    let mut link_measured = false;
    // Busy measures of the link in a row: one alone may be a moment's doze.
    let mut busy_in_row = 0u32;
    let mut stats = Stats::default();
    let mut stats_since = Instant::now();
    // The pictures: which was sent last, when it reached the app, and
    // where the next comes from.
    let mut gate = FrameGate::default();
    let mut slot: Option<Arc<FrameSlot>> = None;
    let mut timer_frames = 0u64;
    let mut last_at_us = 0u64;
    let mut last_pts_us = 0u64;
    let mut keyframe_due = false;
    let mut last_keyframe = Instant::now();
    let mut cast_opened: Option<Instant> = None;
    let prompt: CapturePrompt = Arc::new(move || tell_phone(peer, NOTICE_PROMPT));
    // Play on phone: the player's picture instead of the screen, and the
    // PC's sound to that phone while it watches. The picture's place comes
    // in physical pixels; so does this thread's capture.
    if options.watch.is_some() {
        sys::browser::use_physical_pixels();
    }
    let watched = options.watch.as_deref().map(crate::play_on_phone::Watched::follow);
    let mut window_capture: Option<sys::window_capture::WindowCapture> = None;
    let _sound = watched.is_some().then(|| SoundToPhone::start(peer));
    if watched.is_some() {
        tracing::info!(%peer, fps, bitrate, "streaming a player to the phone");
    } else {
        tracing::info!(%peer, fps, bitrate, "sharing this PC's screen");
    }

    while !stop.load(Ordering::Relaxed) {
        if stats_since.elapsed() >= STATS_EVERY {
            let pace = sender.take_stats();
            let pace = Pacing {
                holds: pace.holds,
                held: pace.held,
                shortest_trip: pace.shortest_trip,
                p95_trip: pace.p95_trip,
            };
            let size = encoded_size.map_or((0, 0), |s| s.encoded);
            stats.log(&peer, size, &encoder_name, bitrate, &pace, stats_since.elapsed());
            stats = Stats::default();
            stats_since = Instant::now();
        }

        let place = watched.as_ref().and_then(crate::play_on_phone::Watched::place);
        if watched.is_some() && place.is_none() && started.elapsed() < FIND_WINDOW {
            // Not found yet: nothing to show.
            std::thread::sleep(frame_interval);
            continue;
        }
        if watched.is_some() && place.is_none() {
            // The player's window can't be found. Not the screen instead:
            // that would show the phone whatever else is on it.
            tracing::info!(%peer, "can't find the player's window; stopping");
            tell_phone(peer, NOTICE_NO_WINDOW);
            crate::bridge::app::show_message(crate::i18n::tr!(
                "PcMirror",
                "Can't find the player's window. Play the video on this PC again, then turn on Play on phone."
            ));
            break;
        }
        if let Some(place) = place {
            let r = place.on_screen;
            let size = StreamSize::new(
                u32::try_from(r.right - r.left).unwrap_or(0),
                u32::try_from(r.bottom - r.top).unwrap_or(0),
                max_size,
            );
            if stream_size != Some(size) {
                // A new size (the window moved to full screen, say): a new stream config.
                stream_size = Some(size);
                encoder = None;
            }
            // The window's own pixels, whatever is in front of it; the
            // screen there when the window can't be captured.
            if window_capture.as_ref().is_none_or(|c| c.window() != place.window()) {
                window_capture = sys::window_capture::WindowCapture::new(place.window())
                    .inspect_err(
                        |e| tracing::info!(error = %e, "can't capture the window; capturing the screen"),
                    )
                    .ok();
            }
        }

        let size = match stream_size {
            Some(size) => size,
            None => {
                let Some((src_w, src_h)) = screen_dimensions(max_size, Some(prompt.clone())) else {
                    tracing::info!(%peer, "can't read this PC's screen; stopping");
                    break;
                };
                let size = StreamSize::new(src_w, src_h, max_size);
                stream_size = Some(size);
                size
            }
        };
        let (dst_w, dst_h) = size.encoded;
        let (pic_w, pic_h) = size.picture;
        if encoded_size != Some(size) {
            // Pictures of another size: none to send again.
            encoded_size = Some(size);
            gate.restart();
        }

        // A keyframe on request comes from the running encoder. Rebuilding it (a new
        // stream config plus a full keyframe) is the fallback for encoders that can't.
        let mut requested_kf = force_keyframe.swap(false, Ordering::SeqCst);
        if !keyframe_due && encoder.is_some() && last_keyframe.elapsed() >= SAFETY_KEYFRAME {
            requested_kf = true;
        }
        if requested_kf {
            if encoder.as_ref().is_some_and(ScreenEncoder::request_keyframe) {
                keyframe_due = true;
            } else {
                rebuild_for_keyframe = true;
            }
        }
        let need_reinit = encoder.is_none()
            || (rebuild_for_keyframe && last_reinit.elapsed() >= REBUILD_FOR_KEYFRAME_EVERY);

        if need_reinit {
            // What this size needs, up to what the phone asked for. A backed-off
            // rate stays backed off; one at the old ceiling moves to the new.
            let sized = stream_bitrate(asked, dst_w, dst_h, fps).max(floor);
            bitrate = if bitrate >= ceiling { sized } else { bitrate.clamp(floor, sized) };
            if sized != ceiling {
                tracing::info!(%peer, size = format!("{dst_w}x{dst_h}"), bitrate = sized, "screen stream size");
            }
            ceiling = sized;
            match new_pc_encoder_with_fallback(&mut codec, dst_w, dst_h, fps, bitrate) {
                Ok(enc) if enc.is_software() && dst_w.max(dst_h) > SOFTWARE_MAX_EDGE => {
                    tracing::info!(%peer, "encoding in software: the stream goes at most {SOFTWARE_MAX_EDGE} wide");
                    max_size = max_size.min(SOFTWARE_MAX_EDGE);
                    stream_size = None;
                    continue;
                }
                Ok(enc) => {
                    let cfg = MirrorConfig {
                        codec: codec.clone(),
                        width: dst_w,
                        height: dst_h,
                        session: g7link_core::MIRROR_SCREEN,
                    };
                    if matches!(sender.send(PacketKind::Config, 0, cfg.to_cbor()), MirrorSend::Closed) {
                        break;
                    }
                    encoder_name = enc.name();
                    encoder = Some(enc);
                    last_reinit = Instant::now();
                    rebuild_for_keyframe = false;
                    // A new encoder starts with one; of the picture there is, if nothing newer comes.
                    keyframe_due = true;
                    stats.rebuilds += 1;
                }
                Err(e) => {
                    tracing::warn!(error = %e, codec, "PC mirror encoder init failed");
                    break;
                }
            }
        }
        sender.set_rate(bitrate);

        // The link is held: the phone hasn't said it got what was sent. A picture made
        // now would only wait, and one asked for above stays asked for: the newest
        // picture goes the moment the hold ends.
        if sender.is_held() || sender.is_backed_up() {
            last_drop = Some(Instant::now());
            std::thread::sleep(HOLD_POLL);
            continue;
        }

        // The next picture: on Wayland, the moment the screen changed; on X11, and of
        // Play on phone's window, on a timer. Never one already sent.
        let now = Instant::now();
        let picture = if place.is_none() && uses_screencast() {
            let Some(current) = screencast_slot(pic_w, pic_h) else {
                // The screencast stopped: open it again (the choice is kept), unless
                // it keeps stopping.
                if cast_opened.is_some_and(|at| at.elapsed() < RECAST_AFTER) {
                    tracing::info!(%peer, "the screencast keeps stopping; stopping");
                    break;
                }
                cast_opened = Some(Instant::now());
                stream_size = None;
                continue;
            };
            if !slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, &current)) {
                // A new pipeline: its pictures are numbered afresh.
                gate.restart();
                slot = Some(Arc::clone(&current));
            }
            match gate.next(current.newest(), keyframe_due, frame_interval, now) {
                Next::New(_) => current.copy_newest(&mut bgra).map(|(number, at_us)| (number, at_us, true)),
                Next::Again => gate.sent().map(|number| (number, last_at_us, false)),
                Next::Pace(wait) => {
                    std::thread::sleep(wait);
                    None
                }
                Next::Idle => {
                    current.wait_newer(gate.sent().unwrap_or(0), IDLE_WAIT);
                    None
                }
            }
        } else {
            match gate.next(timer_frames + 1, keyframe_due, frame_interval, now) {
                Next::Pace(wait) => {
                    std::thread::sleep(wait);
                    None
                }
                _ => {
                    let captured = match (place, window_capture.as_mut()) {
                        (Some(place), Some(capture)) => {
                            capture.capture(place.in_window, pic_w, pic_h, &mut bgra)
                        }
                        (Some(place), None) => {
                            capture_screen(Some(place.on_screen), pic_w, pic_h, &mut bgra).is_some()
                        }
                        (None, _) => capture_screen(None, pic_w, pic_h, &mut bgra).is_some(),
                    };
                    if captured {
                        timer_frames += 1;
                        Some((timer_frames, monotonic_us(), true))
                    } else {
                        std::thread::sleep(frame_interval);
                        None
                    }
                }
            }
        };
        let Some((number, at_us, fresh)) = picture else { continue };
        let Some(enc) = encoder.as_mut() else { continue };

        if fresh {
            if bgra == last_bgra {
                stats.unchanged += 1;
            }
            let converting = Instant::now();
            bgra_to_nv12_padded(
                &bgra,
                pic_w as usize,
                pic_h as usize,
                dst_w as usize,
                dst_h as usize,
                &mut nv12,
            );
            stats.convert.push(converting.elapsed());
            std::mem::swap(&mut bgra, &mut last_bgra);
        }
        // Taken, also if it can't be sent: a picture is tried once.
        gate.encoded(number, Instant::now());
        if nv12.is_empty() {
            continue;
        }
        last_at_us = at_us;
        // The encoder's own clock only goes forward, also for a picture sent again.
        let pts_us = at_us.max(last_pts_us + 1);
        last_pts_us = pts_us;
        let hns = i64::try_from(pts_us.saturating_mul(10)).unwrap_or(i64::MAX);
        let encoding = Instant::now();
        match enc.encode(&nv12, hns, dur_hns, &stop) {
            Ok(packets) => {
                stats.encode.push(encoding.elapsed());
                let mut send_failed = false;
                for (is_keyframe, bytes) in packets {
                    let kind = if is_keyframe { PacketKind::Keyframe } else { PacketKind::Frame };
                    let len = bytes.len();
                    // Stamped with when the picture reached this app, on the clock the
                    // phone times (`mirror.clock`).
                    match sender.send(kind, at_us, bytes) {
                        MirrorSend::Queued => {
                            stats.frames += 1;
                            stats.bytes += len as u64;
                            if is_keyframe {
                                stats.keyframes += 1;
                                keyframe_due = false;
                                last_keyframe = Instant::now();
                            }
                        }
                        MirrorSend::Dropped => stats.dropped += 1,
                        MirrorSend::NeedKeyframe => {
                            stats.dropped += 1;
                            last_drop = Some(Instant::now());
                            force_keyframe.store(true, Ordering::SeqCst);
                            // The link is slower than the stream: ask for less, at most every
                            // 2 s. A phone that reports what it gets lets this be measured instead.
                            if !link_measured && last_rate_change.elapsed() >= Duration::from_secs(2) {
                                let lower = (bitrate / 4 * 3).max(floor);
                                if lower < bitrate && enc.set_bitrate(lower) {
                                    bitrate = lower;
                                    last_rate_change = Instant::now();
                                }
                            }
                        }
                        MirrorSend::Closed => {
                            send_failed = true;
                            break;
                        }
                    }
                }
                if send_failed {
                    break;
                }
                // Video got ahead of the link, which says how much it carries. Leave
                // room for sound and keyframes, and at most halve it: one bad moment
                // on Wi-Fi shouldn't leave the picture blurry for a minute. Only a
                // second busy measure in a row counts: one alone may be a doze.
                if let Some((rate, bytes)) = sender.link_measure() {
                    link_measured = true;
                    last_drop = Some(Instant::now());
                    busy_in_row = if bytes >= MIN_MEASURED_BYTES { busy_in_row + 1 } else { 0 };
                    if busy_in_row >= 2 && last_rate_change.elapsed() >= Duration::from_secs(1) {
                        let room = u32::try_from(rate / 10 * 7).unwrap_or(u32::MAX);
                        let lower = room.max(bitrate / 2).max(floor);
                        if lower < bitrate && enc.set_bitrate(lower) {
                            bitrate = lower;
                            last_rate_change = Instant::now();
                            busy_in_row = 0;
                        }
                    }
                }
                // Clean for a while: step the bitrate back up toward what the phone asked for.
                let clean = last_drop.is_none_or(|t| t.elapsed() >= RAISE_AFTER_CLEAN);
                if clean && bitrate < ceiling && last_rate_change.elapsed() >= RAISE_EVERY {
                    let higher = (bitrate / 4 * 5).min(ceiling);
                    if enc.set_bitrate(higher) {
                        bitrate = higher;
                        last_rate_change = Instant::now();
                    }
                }
            }
            Err(e) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                #[cfg(linux_ffmpeg_video)]
                if enc.next_encoder(&codec, dst_w, dst_h, fps, bitrate) {
                    tracing::warn!(error = %e, codec, "Video encoding failed; trying another encoder");
                    stats.rebuilds += 1;
                    encoder_name = enc.name();
                    // The next encoder starts with a keyframe, of this picture again.
                    keyframe_due = true;
                    if enc.is_software() && dst_w.max(dst_h) > SOFTWARE_MAX_EDGE {
                        max_size = max_size.min(SOFTWARE_MAX_EDGE);
                        stream_size = None;
                        encoder = None;
                    }
                    continue;
                }
                if codec == "h265" {
                    tracing::warn!(error = %e, "HEVC screen encoding failed; using H.264");
                    codec = "h264".into();
                } else {
                    tracing::warn!(error = %e, "PC mirror frame encode error; rebuilding the encoder");
                }
                encoder = None;
            }
        }
    }

    // Only when no newer session took over and nothing records the screen:
    // the screencast is shared.
    let newest =
        ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|s| Arc::ptr_eq(&s.stop, &stop));
    if newest && !crate::pc_capture::is_recording() {
        stop_wayland_screencast();
    }
    tracing::info!(%peer, "stopped sharing this PC's screen");
    crate::input_share::leave_remote();
    sender.close();
    cleanup_session(&stop);
}
