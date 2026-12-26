// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera for the video. It's on while somebody looks at it, the
//! recorder's window or a recording, and one look is enough for both: the
//! light goes out when the last one lets go. One that's busy or unplugged is
//! tried again until then.

use std::{
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::sys::{
    camera::{self, Camera, Device, Trouble},
    picture::Still,
};

use super::{camera_changed, sound::lock, source::Slot};

/// The thread notices this fast that nobody looks any more.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// One that was just let go, by us or by another app, may take a moment.
const BUSY: Duration = Duration::from_millis(1500);
/// A camera that's on and sends nothing for this long won't.
const SILENT: Duration = Duration::from_secs(6);
/// What was found out about this PC's cameras is asked again after this.
const KNOWN: Duration = Duration::from_secs(3);
/// So long after it failed it's tried again.
const AGAIN: Duration = Duration::from_millis(1500);

/// This PC's cameras.
pub(crate) fn cameras() -> Vec<Device> {
    static FOUND: Mutex<Option<(Instant, Vec<Device>)>> = Mutex::new(None);
    let mut found = lock(&FOUND);
    match &*found {
        Some((when, devices)) if when.elapsed() < KNOWN => devices.clone(),
        _ => found.insert((Instant::now(), camera::devices())).1.clone(),
    }
}

#[derive(Default)]
struct Now {
    /// Counts the pictures.
    number: u64,
    picture: Option<Arc<Still>>,
    trouble: Option<Trouble>,
    /// Recordings that want to know of each picture.
    told: Vec<Weak<Slot>>,
}

/// The newest picture of a camera.
#[derive(Default)]
pub(crate) struct Eye {
    now: Mutex<Now>,
    came: Condvar,
    /// Nobody looks any more.
    stop: AtomicBool,
    mirrored: AtomicBool,
}

impl Eye {
    /// The newest picture and its number.
    pub(crate) fn newest(&self) -> Option<(u64, Arc<Still>)> {
        let now = lock(&self.now);
        now.picture.clone().map(|picture| (now.number, picture))
    }

    /// When the newest picture was taken, if it's newer than number `seen`.
    pub(crate) fn newer_than(&self, seen: u64) -> Option<u64> {
        let now = lock(&self.now);
        now.picture.as_ref().filter(|_| now.number != seen).map(|picture| picture.at_us)
    }

    /// Waits up to `wait` for another picture than number `seen`, or for the
    /// end of them.
    pub(crate) fn next(&self, seen: u64, wait: Duration) -> (u64, Option<Arc<Still>>) {
        let now = lock(&self.now);
        let (now, _) =
            self.came.wait_timeout_while(now, wait, |n| n.number == seen).unwrap_or_else(|e| e.into_inner());
        (now.number, now.picture.clone().filter(|_| now.number != seen))
    }

    /// Why nothing more comes.
    pub(crate) fn trouble(&self) -> Option<Trouble> {
        lock(&self.now).trouble.clone()
    }

    /// Wakes whoever waits at `slot` with each picture from now on.
    pub(crate) fn tell(&self, slot: &Arc<Slot>) {
        let (told, slot) = (&mut lock(&self.now).told, Arc::downgrade(slot));
        told.retain(|other| other.strong_count() > 0 && !other.ptr_eq(&slot));
        told.push(slot);
    }

    fn change(&self, change: impl FnOnce(&mut Now)) {
        let told: Vec<_> = {
            let mut now = lock(&self.now);
            change(&mut now);
            now.told.iter().filter_map(Weak::upgrade).collect()
        };
        self.came.notify_all();
        told.iter().for_each(|slot| slot.nudge());
    }

    fn show(&self, picture: Arc<Still>) {
        let mut better = false;
        self.change(|now| {
            now.number += 1;
            now.picture = Some(picture);
            better = now.trouble.take().is_some();
        });
        if better {
            camera_changed();
        }
    }

    /// Nothing comes for now, and the last picture doesn't stay.
    fn end(&self, trouble: Trouble) {
        self.change(|now| {
            now.number += 1;
            now.picture = None;
            now.trouble = Some(trouble);
        });
    }
}

#[cfg(test)]
impl Eye {
    pub(crate) fn for_tests() -> Arc<Self> {
        Arc::default()
    }

    pub(crate) fn show_for_tests(&self, picture: Still) {
        self.show(Arc::new(picture));
    }

    pub(crate) fn end_for_tests(&self) {
        self.end(Trouble::Gone);
    }
}

#[cfg(test)]
impl On {
    pub(crate) fn for_tests() -> Arc<Self> {
        Arc::new(Self(Eye::for_tests()))
    }

    /// Whether nobody needs it any more.
    pub(crate) fn is_off(eye: &Eye) -> bool {
        eye.stop.load(Ordering::Relaxed)
    }
}

/// A camera that's on for as long as somebody has this.
pub(crate) struct On(Arc<Eye>);

impl On {
    pub(crate) fn eye(&self) -> &Arc<Eye> {
        &self.0
    }
}

impl Drop for On {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

/// Which camera, or the first there is, and how high its picture is to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) id: Option<String>,
    pub(crate) height: u32,
}

pub(crate) fn chosen<'a>(devices: &'a [Device], wish: &Wish) -> Option<&'a Device> {
    wish.id.as_ref().and_then(|id| camera::find(devices, id)).or(devices.first())
}

/// The camera that was switched on last.
static LAST: Mutex<Option<(Wish, Weak<On>)>> = Mutex::new(None);

/// Switches a camera on, or looks along if it's on already. It takes a moment
/// until its first picture.
pub(crate) fn look(wish: &Wish, mirrored: bool) -> Arc<On> {
    let mut last = lock(&LAST);
    let known = last.as_ref().filter(|(known, _)| known == wish).and_then(|(_, on)| on.upgrade());
    if let Some(on) = known {
        return on;
    }
    let eye = Arc::new(Eye { mirrored: mirrored.into(), ..Eye::default() });
    let on = Arc::new(On(Arc::clone(&eye)));
    let watch = {
        let wish = wish.clone();
        move || keep_watching(&eye, || watch(&eye, &wish))
    };
    if let Err(error) = std::thread::Builder::new().name("recorder-camera".into()).spawn(watch) {
        on.0.end(Trouble::Failed(error.to_string()));
    }
    *last = Some((wish.clone(), Arc::downgrade(&on)));
    on
}

/// Whoever looks sees it as in a mirror from now on, or no longer.
pub(crate) fn mirror(on: bool) {
    if let Some(looking) = lock(&LAST).as_ref().and_then(|(_, on)| on.upgrade()) {
        looking.0.mirrored.store(on, Ordering::Relaxed);
    }
}

/// Why the camera somebody looks at shows nothing.
pub(crate) fn trouble() -> Option<Trouble> {
    lock(&LAST).as_ref().and_then(|(_, on)| on.upgrade())?.0.trouble()
}

/// Goes on with `watch` after each trouble, until nobody looks any more.
fn keep_watching(eye: &Eye, mut watch: impl FnMut() -> Trouble) {
    loop {
        let trouble = watch();
        if eye.stop.load(Ordering::Relaxed) {
            return;
        }
        if eye.trouble().as_ref() != Some(&trouble) {
            tracing::info!(?trouble, "nothing comes from the camera");
            eye.end(trouble);
            camera_changed();
        }
        let failed = Instant::now();
        while failed.elapsed() < AGAIN {
            std::thread::sleep(LOOK_EVERY);
            if eye.stop.load(Ordering::Relaxed) {
                return;
            }
        }
    }
}

/// Opens the camera, and tries again for a moment while it's busy.
fn open(eye: &Eye, wish: &Wish) -> Result<Camera, Trouble> {
    let began = Instant::now();
    loop {
        let devices = cameras();
        let device = chosen(&devices, wish).ok_or(Trouble::Gone)?;
        let mode = device.mode(wish.height).ok_or(Trouble::Gone)?;
        match Camera::open(device, mode) {
            Err(Trouble::Busy)
                if began.elapsed() < BUSY && eye.trouble().is_none() && !eye.stop.load(Ordering::Relaxed) =>
            {
                std::thread::sleep(LOOK_EVERY);
            }
            opened => return opened,
        }
    }
}

fn watch(eye: &Eye, wish: &Wish) -> Trouble {
    let mut camera = match open(eye, wish) {
        Ok(camera) => camera,
        Err(trouble) => return trouble,
    };
    let mode = camera.mode;
    tracing::info!(format = ?mode.format, width = mode.width, height = mode.height, fps = mode.fps, "the camera is on");
    deliver(eye, |still| {
        let mirrored = eye.mirrored.load(Ordering::Relaxed);
        let mut whole = false;
        camera.next(LOOK_EVERY, |raw| whole = raw.draw(mirrored, still))?;
        Ok(whole)
    })
}

/// Shows what `next` draws until nobody looks any more, or it fails. Pictures
/// nobody has any more are drawn on again.
fn deliver(eye: &Eye, mut next: impl FnMut(&mut Still) -> Result<bool, Trouble>) -> Trouble {
    let mut used: Vec<Arc<Still>> = Vec::new();
    let mut heard = Instant::now();
    while !eye.stop.load(Ordering::Relaxed) {
        let free = used.iter_mut().position(|still| Arc::get_mut(still).is_some());
        let mut still = free.map_or_else(Arc::default, |i| used.swap_remove(i));
        let Some(picture) = Arc::get_mut(&mut still) else { continue };
        match next(picture) {
            Ok(true) => {
                heard = Instant::now();
                eye.show(Arc::clone(&still));
            }
            Ok(false) if heard.elapsed() > SILENT => return Trouble::Failed("it sends no pictures".into()),
            Ok(false) => {}
            Err(trouble) => return trouble,
        }
        used.push(still);
    }
    Trouble::Gone
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{recorder::source::Taken, sys::picture::Order};

    #[test]
    fn whoever_waits_hears_of_each_picture() {
        let (eye, slot) = (Eye::default(), Arc::new(Slot::default()));
        eye.tell(&slot);
        assert!(eye.newest().is_none() && eye.newer_than(0).is_none());
        assert!(eye.next(0, Duration::ZERO).1.is_none());
        let mut still = Still::default();
        still.renew(2, 2, Order::Bgrx, 41);
        eye.show_for_tests(still);
        let began = Instant::now();
        assert!(matches!(slot.take(Duration::from_secs(9)), Taken::Nothing));
        assert!(began.elapsed() < Duration::from_secs(5), "woken, not waited for");
        assert!(matches!(slot.take(Duration::ZERO), Taken::Nothing));
        assert_eq!(eye.newer_than(0), Some(41));
        assert_eq!(eye.newer_than(1), None);
        let (number, picture) = eye.next(0, Duration::from_secs(9));
        assert_eq!((number, picture.map(|p| p.at_us)), (1, Some(41)));

        eye.end_for_tests();
        assert_eq!(eye.trouble(), Some(Trouble::Gone));
        let (number, picture) = eye.next(1, Duration::from_secs(9));
        assert!(number == 2 && picture.is_none() && eye.newest().is_none(), "at once");
    }

    #[test]
    fn pictures_go_round() {
        let eye = Eye::default();
        let mut kept = Vec::new();
        let mut made = std::collections::HashSet::new();
        let mut n = 0;
        let trouble = deliver(&eye, |still| {
            n += 1;
            if n == 5 {
                // Somebody still draws this one.
                kept.push(eye.newest().expect("four came").1);
            }
            made.insert(still.renew(4, 4, Order::Bgrx, n).as_ptr() as usize);
            if n > 50 { Err(Trouble::Gone) } else { Ok(n % 7 != 0) }
        });
        assert_eq!(trouble, Trouble::Gone);
        assert_eq!(kept[0].at_us, 4, "nobody drew on it");
        assert!(made.len() <= 4, "{}", made.len());
        assert_eq!(eye.newest().map(|(n, _)| n), Some(43));
    }

    #[test]
    fn it_stops_when_nobody_looks() {
        let eye = Arc::new(Eye::default());
        let on = On(Arc::clone(&eye));
        assert!(!eye.stop.load(Ordering::Relaxed));
        drop(on);
        let mut asked = 0;
        deliver(&eye, |_| {
            asked += 1;
            Ok(false)
        });
        assert_eq!(asked, 0);
    }
}
