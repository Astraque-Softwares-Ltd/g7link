// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud the microphone is, for the bars in the recorder's window. It's
//! open only while they're shown, and nothing it hears is kept.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::Duration,
};

use super::{
    lock,
    sound::{Ears, Wanted},
};

const LOOK_EVERY: Duration = Duration::from_millis(60);

struct Listening {
    device: Option<String>,
    level: Arc<AtomicU32>,
    /// Dropped to end it.
    _stop: Sender<()>,
}

static NOW: Mutex<Option<Listening>> = Mutex::new(None);

/// Listens to `device`, or to the default microphone, until [`stop`].
pub(super) fn start(device: Option<String>) {
    let mut now = lock(&NOW);
    if now.as_ref().is_some_and(|listening| listening.device == device) {
        return;
    }
    let (stop, stopped) = channel();
    let level = Arc::new(AtomicU32::new(0));
    let hear = {
        let (level, device) = (Arc::clone(&level), device.clone());
        // Closing it waits for programs to end: not on the window's thread.
        move || hear(device, &level, &stopped)
    };
    match std::thread::Builder::new().name("recorder-level".into()).spawn(hear) {
        Ok(_) => *now = Some(Listening { device, level, _stop: stop }),
        Err(error) => tracing::debug!(%error, "can't show the microphone's level"),
    }
}

pub(super) fn stop() {
    lock(&NOW).take();
}

/// Another microphone was chosen.
pub(super) fn change(device: Option<String>) {
    if lock(&NOW).is_some() {
        start(device);
    }
}

/// From 0 to 1; 0 when nobody listens.
pub(super) fn level() -> f32 {
    lock(&NOW).as_ref().map_or(0.0, |listening| f32::from_bits(listening.level.load(Ordering::Relaxed)))
}

fn hear(device: Option<String>, level: &AtomicU32, stopped: &Receiver<()>) {
    let wanted = Wanted { microphone: true, only_level: true, device, ..Wanted::default() };
    let Some(ears) = Ears::open(wanted) else { return };
    while stopped.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Timeout) {
        level.store(ears.level().to_bits(), Ordering::Relaxed);
    }
}
