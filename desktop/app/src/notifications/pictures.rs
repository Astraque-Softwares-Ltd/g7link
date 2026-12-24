// SPDX-License-Identifier: GPL-3.0-or-later
//! Notifications' pictures and apps' icons as files, written on a thread of their own and
//! cleared up after a while.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::SystemTime,
};

use g7link_core::{DeviceId, NodeEvent, Notification};

use crate::{core_host, icons};

/// Pictures from notifications, kept for a couple of days (history lasts one).
const KEEP_IMAGES: std::time::Duration = std::time::Duration::from_secs(2 * 24 * 3600);
/// At most this many notification pictures and thumbnails are kept, and at
/// most this many bytes of them, newest first: a phone posting a new picture
/// every few seconds would otherwise fill the disk well within two days.
const MAX_IMAGE_FILES: usize = 1000;
const MAX_IMAGE_BYTES: u64 = 200 * 1024 * 1024;
/// How many new pictures are written between checks of those caps.
const CAP_CHECK_EVERY: u32 = 50;

pub(crate) fn images_dir() -> std::path::PathBuf {
    core_host::host().data_dir.join("cache").join("images")
}

/// A notification, by phone and key.
type NotificationKey = (DeviceId, String);

/// A notification's picture still to be written.
pub(super) struct Picture {
    pub(super) key: NotificationKey,
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

/// At most this many pictures wait for the files thread: a burst of posts
/// can't keep more of them in memory than this.
pub(super) const MAX_WAITING_PICTURES: usize = 200;

/// The picture file a notification shows once it's written, and the picture
/// itself until the files thread takes it to write.
pub(super) struct Wanted {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
}

/// The picture each notification shows once it's written, so a picture
/// written after its notification changed again isn't shown, and whether a
/// job to write those waiting is on the files thread already.
#[derive(Default)]
pub(super) struct Pictures {
    pub(super) wanted: HashMap<NotificationKey, Wanted>,
    pub(super) queued: bool,
}

impl Pictures {
    /// Keeps `picture` to write, in place of one its notification had waiting;
    /// `false`, keeping nothing, when too many others wait.
    pub(super) fn want(&mut self, picture: Picture) -> bool {
        let replaces = self.wanted.get(&picture.key).is_some_and(|w| w.bytes.is_some());
        if !replaces && self.waiting() >= MAX_WAITING_PICTURES {
            return false;
        }
        self.wanted.insert(picture.key, Wanted { path: picture.path, bytes: Some(picture.bytes) });
        true
    }

    pub(super) fn waiting(&self) -> usize {
        self.wanted.values().filter(|w| w.bytes.is_some()).count()
    }

    /// The waiting pictures, taken to write now.
    pub(super) fn take(&mut self) -> Vec<Picture> {
        self.queued = false;
        self.wanted
            .iter_mut()
            .filter_map(|(key, w)| {
                let bytes = w.bytes.take()?;
                Some(Picture { key: key.clone(), path: w.path.clone(), bytes })
            })
            .collect()
    }

    /// Whether `key` still shows the picture at `path` once it's written.
    pub(super) fn shows(&self, key: &NotificationKey, path: &std::path::Path) -> bool {
        self.wanted.get(key).is_some_and(|w| w.path.as_path() == path)
    }
}

static WANTED_PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);

pub(super) fn wanted_pictures<T>(f: impl FnOnce(&mut Pictures) -> T) -> T {
    f(WANTED_PICTURES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Pictures::default))
}

/// An event's notifications without a picture (`None`, for the hub), and
/// the pictures of the others, to write first. A picture is named after the
/// notification and the picture: an update with a new picture gets a new
/// file (the UI caches by name).
pub(super) fn pictures_of(event: &NodeEvent) -> (Vec<(NotificationKey, Option<PathBuf>)>, Vec<Picture>) {
    let (device, items): (DeviceId, Vec<&Notification>) = match event {
        NodeEvent::NotificationsReset { device, items } => (*device, items.iter().collect()),
        NodeEvent::NotificationPosted { device, notification } => (*device, vec![notification]),
        _ => return (Vec::new(), Vec::new()),
    };
    let dir = images_dir();
    let mut without = Vec::new();
    let mut pictures = Vec::new();
    for n in items {
        let key = (device, n.key.clone());
        match &n.image {
            None => without.push((key, None)),
            Some(image) => {
                let name = format!(
                    "{:016x}.jpg",
                    fnv(&[device.to_string().as_bytes(), n.key.as_bytes(), image].concat())
                );
                pictures.push(Picture { key, path: dir.join(name), bytes: image.clone() });
            }
        }
    }
    (without, pictures)
}

/// The square version of a notification's picture, for the desktop's
/// notification, which draws a picture in a square: cut from the middle,
/// never squeezed.
pub(crate) fn thumb_path(picture: &std::path::Path) -> PathBuf {
    picture.with_extension("thumb.png")
}

/// Side of [`thumb_path`]'s square, in pixels.
const THUMB_SIDE: u32 = 192;

fn write_thumb(picture: &std::path::Path, bytes: &[u8]) {
    let thumb = thumb_path(picture);
    if thumb.exists() {
        return;
    }
    use crate::sys::image;
    let made = image::decode_small(bytes, THUMB_SIDE)
        .map_err(|e| e.to_string())
        .and_then(|bitmap| {
            let square = image::scale_to(&image::crop_square(&bitmap), THUMB_SIDE);
            image::encode_png(&square).map_err(|e| e.to_string())
        })
        .and_then(|png| std::fs::write(&thumb, png).map_err(|e| e.to_string()));
    if let Err(error) = made {
        tracing::debug!(%error, "can't make a notification picture's thumbnail");
    }
}

/// Writes the waiting pictures on the files thread; each shows on its
/// notification once it's there.
pub(super) fn write_pictures() {
    static WRITTEN_SINCE_CAP: AtomicU32 = AtomicU32::new(0);
    let dir = images_dir();
    let mut written = 0;
    for Picture { key, path, bytes } in wanted_pictures(Pictures::take) {
        // A newer post replaced it, or took its picture away, while it waited.
        if !wanted_pictures(|pictures| pictures.shows(&key, &path)) {
            continue;
        }
        let saved = std::fs::create_dir_all(&dir).and_then(|()| {
            if path.exists() {
                return Ok(());
            }
            written += 1;
            std::fs::write(&path, &bytes)
        });
        if let Err(e) = &saved {
            tracing::debug!(error = %e, "can't save a notification picture");
        } else {
            write_thumb(&path, &bytes);
        }
        wanted_pictures(|pictures| {
            if !pictures.shows(&key, &path) {
                return;
            }
            pictures.wanted.remove(&key);
            if saved.is_ok() {
                core_host::host().hub.update(|s| s.set_notification_image(key, path));
            }
        });
    }
    // Only ever called on the files thread, so the count can't race.
    let since_cap = WRITTEN_SINCE_CAP.load(Ordering::Relaxed).saturating_add(written);
    if since_cap >= CAP_CHECK_EVERY {
        cap_images();
        WRITTEN_SINCE_CAP.store(0, Ordering::Relaxed);
    } else {
        WRITTEN_SINCE_CAP.store(since_cap, Ordering::Relaxed);
    }
}

/// Deletes pictures older than [`KEEP_IMAGES`].
pub fn prune_images() {
    let Ok(entries) = std::fs::read_dir(images_dir()) else { return };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| now.duration_since(t).unwrap_or_default() > KEEP_IMAGES);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    cap_images();
}

/// Deletes the oldest notification pictures and thumbnails beyond
/// [`MAX_IMAGE_FILES`] or [`MAX_IMAGE_BYTES`].
fn cap_images() {
    let Ok(entries) = std::fs::read_dir(images_dir()) else { return };
    let files = entries
        .flatten()
        .filter_map(|e| {
            if !is_notification_image_file(e.file_name().to_str()?) {
                return None;
            }
            let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((e.path(), meta.modified().ok()?, meta.len()))
        })
        .collect();
    for path in over_cap(files, MAX_IMAGE_FILES, MAX_IMAGE_BYTES) {
        let _ = std::fs::remove_file(path);
    }
}

/// Of `files` (path, modified, length), those to delete so the newest fit
/// within `max_files` and `max_bytes`.
pub(super) fn over_cap(
    mut files: Vec<(PathBuf, SystemTime, u64)>,
    max_files: usize,
    max_bytes: u64,
) -> Vec<PathBuf> {
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    let mut bytes = 0u64;
    files
        .into_iter()
        .enumerate()
        .filter_map(|(i, (path, _, len))| {
            bytes = bytes.saturating_add(len);
            (i >= max_files || bytes > max_bytes).then_some(path)
        })
        .collect()
}

fn is_notification_image_file(name: &str) -> bool {
    !name.starts_with("sms-")
        && !name.starts_with("mms-")
        && !name.starts_with("chat-")
        && !name.starts_with("photo-")
}

/// Immediately removes cached notification images from `cache/images/`.
pub fn clear_cached_images() {
    let Ok(entries) = std::fs::read_dir(images_dir()) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_notif = path.file_name().and_then(|n| n.to_str()).is_some_and(is_notification_image_file);
        if is_notif {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Total byte size of cached notification images on disk.
pub fn cached_image_bytes() -> u64 {
    let Ok(entries) = std::fs::read_dir(images_dir()) else { return 0 };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name_str = name.to_str()?;
            if !is_notification_image_file(name_str) {
                return None;
            }
            let meta = e.metadata().ok()?;
            meta.is_file().then_some(meta.len())
        })
        .sum()
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// An app's icon still to be written: the package and its PNG.
type NewIcon = (String, Vec<u8>);

/// The app icons an event carries: where those saved already are, and the
/// others, to write first.
pub(super) fn icons_of(event: &NodeEvent) -> (Vec<(String, PathBuf)>, Vec<NewIcon>) {
    let items: Vec<&Notification> = match event {
        NodeEvent::NotificationsReset { items, .. } => items.iter().collect(),
        NodeEvent::NotificationPosted { notification, .. } => vec![notification],
        _ => return (Vec::new(), Vec::new()),
    };
    let data_dir = &core_host::host().data_dir;
    let mut apps = HashSet::new();
    let mut saved = Vec::new();
    let mut new = Vec::new();
    for n in items {
        let Some(icon) = n.icon.as_ref() else { continue };
        if !apps.insert(n.app.as_str()) {
            continue;
        }
        match icons::already_saved(data_dir, &n.app, icon) {
            Some(path) => saved.push((n.app.clone(), path)),
            None => new.push((n.app.clone(), icon.clone())),
        }
    }
    (saved, new)
}

/// Writes app icons on the files thread, and records where they went.
pub(super) fn write_icons(new: Vec<NewIcon>) {
    let host = core_host::host();
    for (app, png) in new {
        match icons::save(&host.data_dir, &app, &png) {
            Ok(path) => host.hub.update(|s| s.set_app_icon(&app, path)),
            Err(e) => tracing::debug!(app = %app, error = %e, "can't save an app icon"),
        }
    }
}

type FilesJob = Box<dyn FnOnce() + Send>;

/// Runs `job` on the thread that writes notifications' icons and pictures,
/// after the jobs before it: the core's event loop doesn't wait on the disk,
/// and a toast still comes after the files it shows.
pub(super) fn on_files_thread(job: impl FnOnce() + Send + 'static) {
    static FILES: OnceLock<Option<mpsc::Sender<FilesJob>>> = OnceLock::new();
    let files = FILES.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<FilesJob>();
        let spawned = std::thread::Builder::new().name("notification-files".into()).spawn(move || {
            for job in rx {
                job();
            }
        });
        spawned.ok().map(|_| tx)
    });
    let job: FilesJob = Box::new(job);
    match files {
        Some(tx) => {
            // The thread is gone (a job panicked): done here instead.
            if let Err(mpsc::SendError(job)) = tx.send(job) {
                job();
            }
        }
        None => job(),
    }
}
