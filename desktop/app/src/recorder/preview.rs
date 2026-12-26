// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera in the recorder's window, as it will be in the video. It's on
//! only while the window shows it.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::sys::picture::Still;

use super::{
    camera::{Wish, look, mirror},
    lock,
    options::Options,
};

const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Shows a picture of the camera, or that there's none.
pub(crate) type Show = fn(Option<&Still>);

struct Now {
    wish: Wish,
    stop: Arc<AtomicBool>,
}

struct Preview {
    /// Where it's shown, while it's to be.
    show: Option<Show>,
    now: Option<Now>,
}

static PREVIEW: Mutex<Preview> = Mutex::new(Preview { show: None, now: None });

/// The window shows the camera from now on, or no longer.
pub(super) fn set(show: Option<Show>, options: &Options) {
    lock(&PREVIEW).show = show;
    update(options);
}

/// The choices changed.
pub(super) fn update(options: &Options) {
    mirror(options.mirrored);
    let preview = &mut *lock(&PREVIEW);
    let wish = preview.show.and_then(|_| options.wish());
    if preview.now.as_ref().map(|now| &now.wish) == wish.as_ref() {
        return;
    }
    if let Some(before) = preview.now.take() {
        before.stop.store(true, Ordering::Relaxed);
    }
    let (Some(show), Some(wish)) = (preview.show, wish) else { return };
    let stop = Arc::new(AtomicBool::new(false));
    let run = {
        let (wish, stop, mirrored) = (wish.clone(), Arc::clone(&stop), options.mirrored);
        move || run(&wish, mirrored, &stop, show)
    };
    match std::thread::Builder::new().name("recorder-preview".into()).spawn(run) {
        Ok(_) => preview.now = Some(Now { wish, stop }),
        Err(error) => tracing::warn!(%error, "can't show the camera"),
    }
}

fn run(wish: &Wish, mirrored: bool, stop: &AtomicBool, show: Show) {
    let on = look(wish, mirrored);
    let mut seen = 0;
    while !stop.load(Ordering::Relaxed) {
        let (number, picture) = on.eye().next(seen, LOOK_EVERY);
        if number != seen {
            seen = number;
            show(picture.as_deref());
        }
    }
    // Another one may be shown by now.
    if lock(&PREVIEW).now.is_none() {
        show(None);
    }
}
