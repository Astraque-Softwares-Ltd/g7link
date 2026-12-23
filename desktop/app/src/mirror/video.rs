// SPDX-License-Identifier: GPL-3.0-or-later
//! A phone's video and sound as they arrive: the decoder thread of each stream, and
//! which pictures it shows.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, Instant},
};

use g7link_core::{DeviceId, MIRROR_SCREEN, MirrorAudioConfig, MirrorConfig, MirrorSink};

use super::{
    Phase, Window,
    capture::{
        ACTIVE_RECORDERS, LAST_AUDIO_CONFIG, LAST_CONFIG, LAST_SPS_PPS, RECORDERS, clear_window_buffers,
        show_picture, stop_recording,
    },
    phase,
    power::{muted, set_sound},
    quality::set_unproven,
    set_phase,
};
use crate::{
    bridge::native::ffi,
    core_host,
    i18n::tr,
    sys::{audio_out::Player, h264::Decoder, mp4::merge_sps_pps},
};

/// A short burst, rather than seconds of old frames behind the user's input.
const BACKLOG: usize = 8;
/// How often decode times are logged.
const STATS_EVERY: Duration = Duration::from_secs(10);
/// Even while it's behind, the decoder shows a picture at least this often:
/// skipping every one froze the window on its last picture (#125).
pub(super) const SHOW_AT_LEAST_EVERY: Duration = Duration::from_millis(200);

/// Where the core puts a phone's video (or the screen's sound, from a
/// stream of its own): only for mirrorings this PC asked for.
pub fn sink(device: &DeviceId, session: u32) -> Option<Arc<dyn MirrorSink>> {
    let window = Window { device: *device, session };
    matches!(phase(&window), Some(Phase::Asking | Phase::Showing))
        .then(|| Arc::new(Sink::new(window)) as Arc<dyn MirrorSink>)
        // No window: the phone's sound on its own, if it was asked for.
        .or_else(|| if session == MIRROR_SCREEN { crate::phone_sound::sink(device) } else { None })
}

pub(super) enum Item {
    Config(MirrorConfig),
    Packet { keyframe: bool, time_us: u64, data: Vec<u8>, sequence: usize, received: Instant },
    Ended,
}

/// Hands the core's packets to the decoder thread, or its sound to the
/// player; each starts with its stream's first packet (the format).
struct Sink {
    window: Window,
    video: OnceLock<Video>,
    sound: Mutex<Option<Player>>,
}

/// Asks the phone for a keyframe, at most every 500 ms per window: a
/// decoder that's behind would otherwise ask on every dropped frame.
fn ask_keyframe(window: Window) {
    static ASKED: Mutex<Option<HashMap<Window, std::time::Instant>>> = Mutex::new(None);
    {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        let asked = asked.get_or_insert_with(HashMap::new);
        if asked.get(&window).is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return;
        }
        asked.insert(window, std::time::Instant::now());
    }
    if let Some(node) = core_host::node() {
        core_host::spawn(async move { node.mirror_keyframe(window.device, window.session).await });
    }
}

/// Set when the app quits: decoder threads end instead of waiting for packets.
static STOPPING: AtomicBool = AtomicBool::new(false);
/// The decoder threads, so quitting can wait for them.
static DECODERS: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());
/// How often an idle decoder looks at [`STOPPING`].
const STOP_CHECK: Duration = Duration::from_millis(100);
/// How long quitting waits for a decoder in the middle of a picture.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// Ends every decoder thread and waits for it. Call before the core and Qt go
/// away: a decoder still running while the process exits used the GPU driver
/// after it was unloaded, and the app crashed on quit (Linux, an app window open).
pub fn stop_decoders() {
    STOPPING.store(true, Ordering::Release);
    let threads = std::mem::take(&mut *DECODERS.lock().unwrap_or_else(|e| e.into_inner()));
    let left = join_by(threads, Instant::now() + STOP_WAIT);
    if left > 0 {
        tracing::warn!(left, "mirror decoders still busy at quit");
    }
}

/// Joins the threads that finish before `deadline`; returns how many didn't.
pub(super) fn join_by(threads: Vec<std::thread::JoinHandle<()>>, deadline: Instant) -> usize {
    let mut left = 0;
    for thread in threads {
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if thread.is_finished() {
            let _ = thread.join();
        } else {
            left += 1;
        }
    }
    left
}

/// The next item for a decoder, or `None` once the stream ends or the app quits.
pub(super) fn next_item(items: &Receiver<Item>, stopping: &AtomicBool) -> Option<Item> {
    loop {
        if stopping.load(Ordering::Acquire) {
            return None;
        }
        match items.recv_timeout(STOP_CHECK) {
            Ok(item) => return Some(item),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// The decoder thread's end of a sink.
struct Video {
    queue: SyncSender<Item>,
    /// Packets waiting for the decoder.
    waiting: Arc<AtomicUsize>,
    sequence: AtomicUsize,
}

impl Sink {
    fn new(window: Window) -> Sink {
        Sink { window, video: OnceLock::new(), sound: Mutex::new(None) }
    }
}

impl Video {
    fn start(window: Window) -> Video {
        let (queue, items) = sync_channel(BACKLOG);
        let waiting = Arc::new(AtomicUsize::new(0));
        let counter = waiting.clone();
        if STOPPING.load(Ordering::Acquire) {
            return Video { queue, waiting, sequence: AtomicUsize::new(0) };
        }
        let started = std::thread::Builder::new()
            .name("mirror-decoder".into())
            .spawn(move || decode(window, &items, &counter));
        match started {
            Ok(thread) => {
                let mut threads = DECODERS.lock().unwrap_or_else(|e| e.into_inner());
                threads.retain(|t| !t.is_finished());
                threads.push(thread);
            }
            Err(e) => tracing::error!(error = %e, "can't start the video decoder"),
        }
        Video { queue, waiting, sequence: AtomicUsize::new(0) }
    }
}

impl Sink {
    fn keyframe_please(&self) {
        ask_keyframe(self.window);
    }
}

impl MirrorSink for Sink {
    fn config(&self, config: MirrorConfig) {
        // A picture is coming: this quality works on this phone.
        if self.window.session == MIRROR_SCREEN {
            set_unproven(self.window.device, false);
        }
        tracing::info!(
            width = config.width,
            height = config.height,
            session = self.window.session,
            "mirror stream size"
        );
        LAST_CONFIG
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(self.window, (config.width, config.height));
        if let Some(rec) =
            RECORDERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.get_mut(&self.window))
        {
            rec.on_config(config.width, config.height);
        }
        let video = self.video.get_or_init(|| Video::start(self.window));
        // The format matters: wait for room rather than drop it.
        let _ = video.queue.send(Item::Config(config));
    }

    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>) {
        if keyframe {
            let mut sps_map = LAST_SPS_PPS.lock().unwrap_or_else(|e| e.into_inner());
            let entry = sps_map.get_or_insert_with(HashMap::new).entry(self.window).or_default();
            merge_sps_pps(entry, &data);
        }
        if ACTIVE_RECORDERS.load(Ordering::Relaxed) > 0
            && let Some(rec) = RECORDERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .and_then(|m| m.get_mut(&self.window))
            && let Err(e) = rec.on_packet(keyframe, time_us, &data)
        {
            tracing::warn!(error = %e, "mirror recording packet failed");
        }
        let Some(video) = self.video.get() else { return };
        let sequence = video.sequence.fetch_add(1, Ordering::Relaxed);
        // Count before publishing: the decoder can receive immediately.
        video.waiting.fetch_add(1, Ordering::AcqRel);
        match video.queue.try_send(Item::Packet {
            keyframe,
            time_us,
            data,
            sequence,
            received: Instant::now(),
        }) {
            Ok(()) => {}
            Err(TrySendError::Disconnected(_)) => {
                video.waiting.fetch_sub(1, Ordering::AcqRel);
            }
            // The decoder is behind; it starts over at the next keyframe.
            Err(TrySendError::Full(_)) => {
                video.waiting.fetch_sub(1, Ordering::AcqRel);
                self.keyframe_please();
            }
        }
    }

    fn ended(&self) {
        stop_recording(self.window);
        if let Some(video) = self.video.get() {
            let _ = video.queue.send(Item::Ended);
        }
    }

    fn audio_config(&self, config: MirrorAudioConfig) {
        LAST_AUDIO_CONFIG
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(self.window.device, (config.rate, config.channels));
        if self.window.session == MIRROR_SCREEN
            && ACTIVE_RECORDERS.load(Ordering::Relaxed) > 0
            && let Some(rec) = RECORDERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .and_then(|m| m.get_mut(&self.window))
        {
            rec.on_audio_config(config.rate, config.channels);
        }
        let mut sound = self.sound.lock().unwrap_or_else(|e| e.into_inner());
        // A new format: a new player (the old one ends when dropped).
        *sound = match Player::start(config.rate, u16::from(config.channels)) {
            Ok(player) => Some(player),
            Err(e) => {
                tracing::warn!(error = %e, "can't play the phone's sound");
                None
            }
        };
        set_sound(self.window.device, sound.is_some());
    }

    fn audio(&self, time_us: u64, data: Vec<u8>) {
        if self.window.session == MIRROR_SCREEN
            && ACTIVE_RECORDERS.load(Ordering::Relaxed) > 0
            && let Some(rec) = RECORDERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_mut()
                .and_then(|m| m.get_mut(&self.window))
            && let Err(e) = rec.on_audio(time_us, &data)
        {
            tracing::debug!(error = %e, "mirror recording audio packet failed");
        }
        if muted() {
            return;
        }
        if let Some(player) = self.sound.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            player.push(data);
        }
    }

    fn audio_ended(&self) {
        self.sound.lock().unwrap_or_else(|e| e.into_inner()).take();
        set_sound(self.window.device, false);
    }
}

/// The decoder thread: decodes everything (later pictures depend on
/// earlier ones), shows the newest picture of each batch.
fn decode(window: Window, items: &Receiver<Item>, waiting: &AtomicUsize) {
    let stream = window.key();
    // On the GPU when the PC has one (falling back to software on its own),
    // so big phone screens and several app windows stay smooth.
    let mut decoder = match Decoder::new_gpu("h264") {
        Ok(decoder) => decoder,
        Err(e) => {
            tracing::error!(error = %e, "no H.264 decoder");
            set_phase(window, Phase::Ended(Some(tr!("Mirror", "This PC can't decode the phone's video."))));
            return;
        }
    };
    tracing::info!(gpu = decoder.on_gpu(), codec = decoder.codec(), "mirror decoder ready");
    let keyframe_please = || ask_keyframe(window);
    let mut size = (0, 0);
    // After a gap, pictures are garbage until the next keyframe.
    let mut gate = DecodeGate::new();
    let mut stats = Stats::new();
    let mut last_shown = Instant::now();
    while let Some(item) = next_item(items, &STOPPING) {
        match item {
            Item::Config(config) => {
                if decoder.codec() != config.codec {
                    match Decoder::new_gpu(&config.codec) {
                        Ok(next) => {
                            decoder = next;
                            tracing::info!(
                                gpu = decoder.on_gpu(),
                                codec = decoder.codec(),
                                "mirror decoder ready"
                            );
                        }
                        Err(e) => {
                            tracing::error!(error = %e, codec = %config.codec, "no decoder for codec");
                            set_phase(
                                window,
                                Phase::Ended(Some(format!(
                                    "This PC can't decode {} video.",
                                    config.codec.to_uppercase()
                                ))),
                            );
                            return;
                        }
                    }
                } else if size != (0, 0) && size != (config.width, config.height) {
                    decoder.flush();
                }
                size = (config.width, config.height);
                gate.reset();
            }
            Item::Packet { keyframe, time_us, data, sequence, received } => {
                waiting.fetch_sub(1, Ordering::AcqRel);
                let age = received.elapsed();
                stats.queue_age(age);
                let (accept, reset) = gate.packet(sequence, keyframe);
                if reset {
                    decoder.flush();
                    keyframe_please();
                }
                if !accept {
                    keyframe_please();
                    stats.skipped();
                    continue;
                }
                let started = Instant::now();
                let mut pictures = match decoder.decode(&data, time_us) {
                    Ok(pictures) => pictures,
                    Err(e) => {
                        tracing::debug!(error = %e, "a video packet didn't decode");
                        decoder.flush();
                        gate.reset();
                        keyframe_please();
                        continue;
                    }
                };
                let decoded = started.elapsed();
                // Decode every contiguous packet to preserve references. Only
                // show the newest available picture, unless none has been
                // shown for a while. Always show the last queued picture even
                // if it is old: a static screen may not send another one.
                // Recheck after decoding: more packets may have arrived.
                let show = should_show_frame(waiting.load(Ordering::Acquire), last_shown.elapsed());
                if let (Some(picture), true) = (pictures.pop(), show) {
                    last_shown = Instant::now();
                    let handed = Instant::now();
                    // The size the phone said, within what was decoded.
                    let (w, h) = if size.0 > 0 { size } else { (picture.width, picture.height) };
                    let (w, h) = (w.min(picture.width), h.min(picture.height));
                    show_picture(&stream, window, picture, w, h);
                    stats.shown(decoded, handed.elapsed());
                } else {
                    stats.skipped();
                }
            }
            Item::Ended => break,
        }
    }
    clear_window_buffers(&window);
    ffi::video_clear(&stream);
}

pub(super) fn should_show_frame(queued: usize, since_shown: Duration) -> bool {
    queued == 0 || since_shown >= SHOW_AT_LEAST_EVERY
}

/// A lost packet breaks the reference chain; age alone does not. Resume at
/// a keyframe after a sequence gap, but keep decoding contiguous old packets
/// so that skipping their conversion can catch us up.
pub(super) struct DecodeGate {
    next: Option<usize>,
    needs_keyframe: bool,
}

impl DecodeGate {
    pub(super) fn new() -> Self {
        Self { next: None, needs_keyframe: true }
    }

    pub(super) fn reset(&mut self) {
        self.next = None;
        self.needs_keyframe = true;
    }

    pub(super) fn packet(&mut self, sequence: usize, keyframe: bool) -> (bool, bool) {
        let gap = self.next.is_some_and(|next| next != sequence);
        self.next = Some(sequence.wrapping_add(1));
        let reset = gap && !self.needs_keyframe;
        self.needs_keyframe |= gap;
        if self.needs_keyframe && !keyframe {
            return (false, reset);
        }
        self.needs_keyframe = false;
        (true, reset)
    }
}

/// Decode and hand-over times, logged now and then.
struct Stats {
    since: Instant,
    shown: u32,
    skipped: u32,
    decode: Duration,
    /// Giving the picture to the window (a copy).
    show: Duration,
    queue_max: Duration,
}

impl Stats {
    fn new() -> Stats {
        Stats {
            since: Instant::now(),
            shown: 0,
            skipped: 0,
            decode: Duration::ZERO,
            show: Duration::ZERO,
            queue_max: Duration::ZERO,
        }
    }

    fn queue_age(&mut self, age: Duration) {
        self.queue_max = self.queue_max.max(age);
    }

    fn shown(&mut self, decode: Duration, show: Duration) {
        self.shown += 1;
        self.decode += decode;
        self.show += show;
        self.maybe_log();
    }

    fn skipped(&mut self) {
        self.skipped += 1;
        self.maybe_log();
    }

    fn maybe_log(&mut self) {
        let elapsed = self.since.elapsed();
        if elapsed < STATS_EVERY {
            return;
        }
        if self.shown == 0 {
            // Decoding but showing nothing: say so rather than go quiet.
            if self.skipped > 0 {
                tracing::warn!(skipped = self.skipped, "mirroring: no picture shown");
            }
            *self = Stats::new();
            return;
        }
        tracing::info!(
            fps = format!("{:.1}", f64::from(self.shown) / elapsed.as_secs_f64()),
            skipped = self.skipped,
            decode_ms = format!("{:.1}", self.decode.as_secs_f64() * 1000.0 / f64::from(self.shown)),
            show_ms = format!("{:.1}", self.show.as_secs_f64() * 1000.0 / f64::from(self.shown)),
            queue_max_ms = self.queue_max.as_millis(),
            "mirroring"
        );
        *self = Stats::new();
    }
}
