// SPDX-License-Identifier: GPL-3.0-or-later
//! Screenshots and MP4 recordings of a mirror window, from the pictures and sound as
//! they come.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use g7link_core::{DeviceId, MIRROR_SCREEN};

use super::{Phase, Window, phase, power::has_sound, quality::OPTIONS, set_notice};
use crate::{
    bridge::{app::show_message, native::ffi},
    core_host,
    i18n::tr,
    state::Changes,
    sys::{
        h264::{Picture, to_bgrx},
        image::{Bitmap, encode_png},
        mp4::{MirrorRecorder, local_timestamp_filename},
        toast::{self, Toast},
    },
    transfers::{ACTION_OPEN, ACTION_SHOW, TOAST_GROUP},
};

/// The picture a window shows, as it was decoded and with the size it's
/// shown at. It's turned into RGB only when a screenshot is taken.
struct LatestPicture {
    width: u32,
    height: u32,
    picture: Picture,
}

type FrameMap = HashMap<Window, Arc<LatestPicture>>;

/// Latest displayed picture per window, for instant screenshots.
static FRAMES: Mutex<Option<FrameMap>> = Mutex::new(None);
/// Active MP4 recorders per window.
pub(super) static RECORDERS: Mutex<Option<HashMap<Window, MirrorRecorder>>> = Mutex::new(None);
/// Fast atomic count of active recorders to skip locking RECORDERS on the 60fps packet/audio hot path.
pub(super) static ACTIVE_RECORDERS: AtomicUsize = AtomicUsize::new(0);
/// Latest video stream dimensions per window.
pub(super) static LAST_CONFIG: Mutex<Option<HashMap<Window, (u32, u32)>>> = Mutex::new(None);
/// Latest audio stream format `(rate, channels)` per device.
pub(super) static LAST_AUDIO_CONFIG: Mutex<Option<HashMap<DeviceId, (u32, u8)>>> = Mutex::new(None);
/// Latest Annex-B SPS/PPS bytes per window so mid-stream recordings have parameter sets immediately.
pub(super) static LAST_SPS_PPS: Mutex<Option<HashMap<Window, Vec<u8>>>> = Mutex::new(None);

fn save_latest_frame(window: Window, width: u32, height: u32, picture: Picture) {
    FRAMES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(window, Arc::new(LatestPicture { width, height, picture }));
}

/// Hands a decoded picture to the window's `VideoView` as it is: the GPU
/// turns it into RGB while drawing it. Doing that here first took longer
/// than decoding the picture did, and halved the frame rate.
pub(super) fn show_picture(stream: &str, window: Window, picture: Picture, width: u32, height: u32) {
    let Ok(stride) = u32::try_from(picture.stride) else { return };
    let Ok(plane_rows) = u32::try_from(picture.plane_rows.max(picture.height as usize)) else { return };
    let colors = picture.colors;
    ffi::video_frame_nv12(
        stream,
        width,
        height,
        stride,
        plane_rows,
        &picture.nv12,
        colors.bt601,
        colors.full_range,
    );
    save_latest_frame(window, width, height, picture);
}

pub(super) fn clear_window_buffers(window: &Window) {
    if let Some(frames) = FRAMES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        frames.remove(window);
    }
    if let Some(cfg) = LAST_CONFIG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        cfg.remove(window);
    }
    if let Some(sps) = LAST_SPS_PPS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        sps.remove(window);
    }
}

fn latest_bitmap(window: &Window) -> Option<Bitmap> {
    let latest = FRAMES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(window).cloned()?;
    let (width, height) = (latest.width.min(latest.picture.width), latest.height.min(latest.picture.height));
    if width == 0 || height == 0 {
        return None;
    }
    // Every pixel comes out opaque.
    Some(Bitmap { width, height, bgra: to_bgrx(&latest.picture, width, height) })
}

/// Copies the current mirror frame for `window` to the PC clipboard as PNG.
pub fn screenshot_clipboard(window: Window) {
    let Some(bitmap) = latest_bitmap(&window) else {
        set_notice(window, "Wait for the screen to appear first");
        show_message(tr!("Mirror", "Wait for the screen to appear first."));
        return;
    };
    let copied = encode_png(&bitmap)
        .map_err(|e| e.to_string())
        .and_then(|png| crate::sys::clipboard::write_image("image/png", &png));
    match copied {
        Ok(()) => {
            set_notice(window, "Screenshot copied to clipboard");
            show_message(tr!("Mirror", "Screenshot copied to clipboard."));
        }
        Err(e) => {
            tracing::warn!(error = %e, "can't copy mirror screenshot");
            set_notice(window, "Couldn't copy screenshot");
            show_message(tr!("Mirror", "The screenshot couldn't be copied to the clipboard."));
        }
    }
}

/// Saves the current mirror frame for `window` to `Downloads/G7Link` as a PNG file.
pub fn screenshot_file(window: Window) {
    let Some(bitmap) = latest_bitmap(&window) else {
        set_notice(window, "Wait for the screen to appear first");
        show_message(tr!("Mirror", "Wait for the screen to appear first."));
        return;
    };
    let png = match encode_png(&bitmap) {
        Ok(png) => png,
        Err(e) => {
            tracing::warn!(error = %e, "can't encode mirror screenshot");
            set_notice(window, "Couldn't save screenshot");
            show_message(tr!("Mirror", "The screenshot couldn't be saved."));
            return;
        }
    };
    let base_name = local_timestamp_filename("Screenshot", "png");
    let dir = core_host::downloads_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        let subdir = "Downloads/G7Link";
        tracing::warn!(error = %e, "can't create {subdir}");
        set_notice(window, "Couldn't save screenshot");
        show_message(tr!("Mirror", "The screenshot couldn't be saved."));
        return;
    }
    let path = crate::photos::free_path(&dir, &base_name);
    if let Err(e) = std::fs::write(&path, &png) {
        tracing::warn!(error = %e, "can't write mirror screenshot");
        set_notice(window, "Couldn't save screenshot");
        show_message(tr!("Mirror", "The screenshot couldn't be saved."));
        return;
    }
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or(&base_name).to_owned();
    if let Some(node) = core_host::node() {
        node.record_timeline(
            g7link_core::TimelineKind::Photo,
            window.device,
            true,
            file_name.clone(),
            tr!("Mirror", "Mirror screenshot"),
            path.to_string_lossy().into_owned(),
            png.len() as u64,
            0,
            None,
        );
    }
    let device_name =
        core_host::host().hub.read(|s| s.name_of(&window.device)).unwrap_or_else(|| "your phone".into());
    let toast_body = tr!("Mirror", "Screenshot from %1, saved in Downloads/G7Link", device_name);
    toast::show(Toast {
        device: TOAST_GROUP.into(),
        key: path.to_string_lossy().into_owned(),
        title: file_name.clone(),
        body: toast_body,
        attribution: "G7 Link".into(),
        icon: None,
        image: Some(path),
        actions: vec![(ACTION_OPEN.into(), "Open".into()), (ACTION_SHOW.into(), "Show in folder".into())],
        reply: None,
        silent: false,
        progress: None,
        call: false,
    });
    set_notice(window, tr!("Mirror", "Saved %1", file_name));
    let saved_msg = tr!("Mirror", "Saved %1 to Downloads/G7Link.", file_name);
    show_message(saved_msg);
}

/// Whether `window` is currently recording to an MP4 file.
pub fn is_recording(window: &Window) -> bool {
    ACTIVE_RECORDERS.load(Ordering::Relaxed) > 0
        && RECORDERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|m| m.contains_key(window))
}

/// Unix epoch milliseconds when the active recording for `window` started (`0` if not recording).
pub fn recording_started_ms(window: &Window) -> i64 {
    if ACTIVE_RECORDERS.load(Ordering::Relaxed) == 0 {
        return 0;
    }
    RECORDERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(window))
        .map_or(0, MirrorRecorder::started_epoch_ms)
}

/// Starts or stops MP4 recording for `window`.
pub fn toggle_recording(window: Window) {
    if is_recording(&window) {
        stop_recording(window);
        return;
    }
    if !matches!(phase(&window), Some(Phase::Showing)) {
        set_notice(window, "Wait for the screen to appear first");
        show_message(tr!("Mirror", "Wait for the screen to appear first."));
        return;
    }
    let base_name = local_timestamp_filename("Mirror", "mp4");
    let dir = core_host::downloads_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        let subdir = "Downloads/G7Link";
        tracing::warn!(error = %e, "can't create {subdir}");
        set_notice(window, "Couldn't start recording");
        show_message(tr!("Mirror", "Couldn't start recording."));
        return;
    }
    let path = crate::photos::free_path(&dir, &base_name);
    let (width, height) = LAST_CONFIG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&window).copied())
        .or_else(|| {
            FRAMES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|m| m.get(&window).map(|latest| (latest.width, latest.height)))
        })
        .unwrap_or((0, 0));

    let audio_cfg = if window.session == MIRROR_SCREEN && has_sound(&window.device) {
        LAST_AUDIO_CONFIG
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|m| m.get(&window.device).copied())
            .or(Some((48_000, 2)))
    } else {
        None
    };

    let mut recorder = MirrorRecorder::new(path, width, height, OPTIONS.fps, audio_cfg);
    if let Some(sps_pps) =
        LAST_SPS_PPS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&window))
    {
        recorder.set_sps_pps(sps_pps);
    }

    {
        let mut guard = RECORDERS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(window, recorder);
        ACTIVE_RECORDERS.store(map.len(), Ordering::Release);
    }

    set_notice(window, "Recording started");
    core_host::host().hub.changed(Changes::MIRROR);
    if let Some(node) = core_host::node() {
        core_host::spawn(async move { node.mirror_keyframe(window.device, window.session).await });
    }
}

/// Stops and finalizes any active MP4 recording for `window`.
pub fn stop_recording(window: Window) {
    let recorder = {
        let mut guard = RECORDERS.lock().unwrap_or_else(|e| e.into_inner());
        let rec = guard.as_mut().and_then(|m| m.remove(&window));
        ACTIVE_RECORDERS.store(guard.as_ref().map_or(0, HashMap::len), Ordering::Release);
        rec
    };
    let Some(recorder) = recorder else { return };
    core_host::host().hub.changed(Changes::MIRROR);
    let duration_secs = recorder.started_at().elapsed().as_secs().max(1);

    core_host::spawn(async move {
        let res = tokio::task::spawn_blocking(move || recorder.finish()).await;
        match res {
            Ok(Ok(path)) => {
                let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("Mirror.mp4").to_owned();
                let size_bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
                if let Some(node) = core_host::node() {
                    node.record_timeline(
                        g7link_core::TimelineKind::Recording,
                        window.device,
                        true,
                        file_name.clone(),
                        tr!("Mirror", "Mirror recording"),
                        path.to_string_lossy().into_owned(),
                        size_bytes,
                        duration_secs,
                        None,
                    );
                }
                let device_name = core_host::host()
                    .hub
                    .read(|s| s.name_of(&window.device))
                    .unwrap_or_else(|| "your phone".into());
                let toast_body = tr!("Mirror", "Recording from %1, saved in Downloads/G7Link", device_name);
                toast::show(Toast {
                    device: TOAST_GROUP.into(),
                    key: path.to_string_lossy().into_owned(),
                    title: file_name.clone(),
                    body: toast_body,
                    attribution: "G7 Link".into(),
                    icon: None,
                    image: None,
                    actions: vec![
                        (ACTION_OPEN.into(), "Open".into()),
                        (ACTION_SHOW.into(), tr!("Mirror", "Show in folder")),
                    ],
                    reply: None,
                    silent: false,
                    progress: None,
                    call: false,
                });
                set_notice(window, tr!("Mirror", "Saved %1", file_name));
                let saved_msg = tr!("Mirror", "Saved %1 to Downloads/G7Link.", file_name);
                show_message(saved_msg);
            }
            Ok(Err(msg)) => {
                set_notice(window, msg.clone());
                show_message(msg);
            }
            Err(e) => {
                tracing::warn!(error = %e, "mirror recording finalize panicked");
            }
        }
    });
}
