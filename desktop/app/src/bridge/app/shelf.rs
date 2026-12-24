// SPDX-License-Identifier: GPL-3.0-or-later
//! The Shelf: opening and closing it, and files dragged out of it, dropped on it and
//! opened from it.

use std::{pin::Pin, sync::atomic::Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QList, QString, QVariant};
use g7link_core::{DeviceId, LinkState};

use super::{
    any_thread::{controller, describe, show_message, show_offline_queued_toast},
    home::refresh_shelf_photo_if_needed,
    qobject,
    shelf_items::compute_shelf_items_json,
};
use crate::{core_host, i18n::tr, sys};

static SHELF_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the slide-out Shelf panel is currently open.
pub fn is_shelf_open() -> bool {
    SHELF_OPEN.load(Ordering::Relaxed)
}

/// Toggles the slide-out Shelf panel from any thread (Command Palette, tray, or hotkey).
pub fn toggle_shelf_from_anywhere() {
    if let Some(qt) = controller() {
        let _ = qt.queue(|object| object.toggle_shelf());
    }
}

impl qobject::AppController {
    /// Opens the Shelf once its items are ready, or closes it.
    pub fn toggle_shelf(mut self: Pin<&mut Self>) {
        if self.shelf_open || self.rust().shelf_opening {
            self.close_shelf();
        } else {
            SHELF_OPEN.store(true, Ordering::Relaxed);
            let generation = self.rust().shelf_generation.wrapping_add(1);
            self.as_mut().rust_mut().shelf_generation = generation;
            self.as_mut().rust_mut().shelf_opening = true;
            self.prepare_shelf();
        }
    }

    pub fn close_shelf(mut self: Pin<&mut Self>) {
        SHELF_OPEN.store(false, Ordering::Relaxed);
        let generation = self.rust().shelf_generation.wrapping_add(1);
        self.as_mut().rust_mut().shelf_generation = generation;
        self.as_mut().rust_mut().shelf_opening = false;
        self.as_mut().rust_mut().shelf_preparing.again = false;
        self.as_mut().set_shelf_open(false);
        self.as_mut().set_shelf_items(QString::default());
    }

    pub fn refresh_shelf(self: Pin<&mut Self>) {
        if !self.shelf_open {
            return;
        }
        if let (Some(dev), _, true) = resolve_shelf_device(self.current_device) {
            refresh_shelf_photo_if_needed(dev, true);
        }
        self.prepare_shelf();
    }

    /// Prepares the Shelf's items off the GUI thread (the database, the
    /// received files folder, the clipboard), one preparation at a time.
    pub(super) fn prepare_shelf(mut self: Pin<&mut Self>) {
        if self.as_mut().rust_mut().shelf_preparing.start() {
            self.run_shelf_preparation();
        }
    }

    fn run_shelf_preparation(self: Pin<&mut Self>) {
        let (generation, device, qt) = (self.rust().shelf_generation, self.current_device, self.qt_thread());
        core_host::host().runtime.spawn_blocking(move || {
            let json = compute_shelf_items_json(device);
            let _ = qt.queue(move |object| object.shelf_prepared(generation, json));
        });
    }

    /// Shows prepared items while the Shelf is open, or opening, as it was
    /// when they were asked for, opening it if it waited for them.
    fn shelf_prepared(mut self: Pin<&mut Self>, generation: u64, json: String) {
        let again = self.as_mut().rust_mut().shelf_preparing.finish();
        let wanted = self.shelf_open || self.rust().shelf_opening;
        if wanted && self.rust().shelf_generation == generation {
            self.as_mut().set_shelf_items(QString::from(&json));
            if self.rust().shelf_opening {
                self.as_mut().rust_mut().shelf_opening = false;
                self.as_mut().set_shelf_open(true);
                sys::tray::apply_no_activate_style_by_title("G7 Link Shelf");
            }
        }
        if again {
            self.run_shelf_preparation();
        }
    }

    pub fn style_shelf_window(&self) {
        sys::tray::apply_no_activate_style_by_title("G7 Link Shelf");
        sys::tray::apply_no_activate_style_by_title("G7 Island");
    }

    pub fn start_shelf_drag(&self, kind: &QString, id_or_path: &QString, text: &QString) -> bool {
        let kind_str = String::from(kind);
        let s = String::from(id_or_path).trim().to_owned();
        let t = String::from(text);

        if !s.is_empty() && std::path::Path::new(&s).exists() {
            return super::super::native::ffi::start_external_drag(&s, &t);
        }
        if (kind_str == "photo" || kind_str == "screenshot")
            && !s.is_empty()
            && let (Some(dev), _, _) = resolve_shelf_device(self.current_device)
        {
            let thumb = crate::photos::thumb_path(dev, &s);
            if let Some(dir) = thumb.parent() {
                let prefix = format!("full-{:016x}.", crate::photos::fingerprint(&s));
                if let Ok(entries) = std::fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix))
                            && p.exists()
                        {
                            return super::super::native::ffi::start_external_drag(&p.to_string_lossy(), &t);
                        }
                    }
                }
            }
            if thumb.exists() {
                return super::super::native::ffi::start_external_drag(&thumb.to_string_lossy(), &t);
            }
        }
        if kind_str == "clip"
            && !s.is_empty()
            && t.is_empty()
            && let Some(node) = core_host::node()
            && let Some((_, bytes)) = node.clipboard_history_image(&s)
        {
            // A file per drag: the app it's dropped on may read it later, after
            // another drag. Ones from more than an hour ago go.
            let cache = core_host::host().data_dir.join("cache");
            let _ = std::fs::create_dir_all(&cache);
            for old in std::fs::read_dir(&cache).into_iter().flatten().flatten() {
                let stale = old
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().unwrap_or_default() > std::time::Duration::from_secs(3600));
                if stale && old.file_name().to_string_lossy().starts_with("shelf-clip") {
                    let _ = std::fs::remove_file(old.path());
                }
            }
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let tmp = cache.join(format!("shelf-clip-{nanos}.png"));
            if std::fs::write(&tmp, &bytes).is_ok() {
                return super::super::native::ffi::start_external_drag(&tmp.to_string_lossy(), "");
            }
        }
        super::super::native::ffi::start_external_drag("", &t)
    }

    pub fn drop_to_shelf(&self, urls: &QList<QVariant>, text: &QString) {
        let (Some(device), device_name, online) = resolve_shelf_device(self.current_device) else {
            show_message(tr!("App", "No phone is paired yet."));
            return;
        };

        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        let mut url_text_fallback = String::new();
        for v in urls.iter() {
            let raw = v
                .value::<QString>()
                .map(|qs| String::from(&qs))
                .or_else(|| v.value::<cxx_qt_lib::QUrl>().map(|qu| String::from(&qu.to_qstring())))
                .unwrap_or_default();
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let local = cxx_qt_lib::QUrl::from(&QString::from(raw))
                .to_local_file()
                .map(|p| String::from(&p))
                .filter(|p| !p.is_empty())
                .or_else(|| raw.strip_prefix("file://").map(str::to_owned));
            if let Some(local_str) = local {
                let pb = std::path::PathBuf::from(&local_str);
                if pb.exists() {
                    paths.push(pb);
                    continue;
                }
            }
            let pb = std::path::PathBuf::from(raw);
            if pb.exists() {
                paths.push(pb);
            } else if url_text_fallback.is_empty() {
                url_text_fallback = raw.to_owned();
            }
        }

        if !paths.is_empty() {
            crate::transfers::send(device, paths);
            if online {
                show_message(tr!("App", "Sending to %1…", device_name));
            }
            return;
        }

        let dropped_text = {
            let t = String::from(text).trim().to_owned();
            if t.is_empty() { url_text_fallback } else { t }
        };
        if !dropped_text.is_empty() {
            if crate::links::is_handoff_text(&dropped_text) {
                crate::links::send_to(device, dropped_text);
            } else if let Some(node) = core_host::node() {
                let name = device_name.clone();
                core_host::spawn(async move {
                    match node.send_clipboard(device, dropped_text).await {
                        Ok(()) => {
                            if !show_offline_queued_toast(device, None) {
                                show_message(tr!("App", "Sent text to %1.", name));
                            }
                        }
                        Err(e) => show_message(describe(&e)),
                    }
                });
            }
        }
    }

    pub fn activate_shelf_item(&self, kind: &QString, action: &QString, id_or_path: &QString) {
        let kind_str = String::from(kind);
        let action_str = String::from(action);
        let s = String::from(id_or_path).trim().to_owned();

        match kind_str.as_str() {
            "photo" | "screenshot" => {
                let p = std::path::Path::new(&s);
                if !s.is_empty() && p.exists() {
                    match action_str.as_str() {
                        "folder" | "reveal" | "save" => crate::transfers::show_in_folder(p),
                        "copy" => {
                            let failed = tr!("App", "The photo couldn't be copied to the clipboard.");
                            let say = crate::copy::ImageCopy::new(failed);
                            crate::copy::copy_image_file(p.to_path_buf(), say, |_| {});
                        }
                        _ => crate::transfers::open(p),
                    }
                } else if !s.is_empty()
                    && let (Some(dev), _, _) = resolve_shelf_device(self.current_device)
                {
                    let toast_action = match action_str.as_str() {
                        "save" => Some(crate::photos::ACTION_SAVE),
                        "copy" => Some(crate::photos::ACTION_COPY),
                        _ => None,
                    };
                    crate::photos::on_toast(&format!("{dev} {s}"), toast_action);
                }
            }
            "clip" => {
                if !s.is_empty() {
                    crate::clipboard::copy_history_item(&s);
                } else {
                    show_message(tr!("App", "Already on clipboard."));
                }
            }
            "file" => {
                let p = std::path::Path::new(&s);
                if !s.is_empty() && p.exists() {
                    if action_str == "folder" || action_str == "reveal" {
                        crate::transfers::show_in_folder(p);
                    } else {
                        crate::transfers::open(p);
                    }
                } else {
                    show_message(tr!("App", "That file is no longer in its saved location."));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn resolve_shelf_device(current_device_idx: i32) -> (Option<DeviceId>, String, bool) {
    core_host::host().hub.read(|s| {
        let idx = current_device_idx.max(0) as usize;
        let chosen = s
            .devices
            .get(idx)
            .filter(|d| matches!(d.link, LinkState::Online { .. }))
            .or_else(|| s.devices.iter().find(|d| matches!(d.link, LinkState::Online { .. })))
            .or_else(|| s.devices.get(idx))
            .or_else(|| s.devices.first());
        match chosen {
            Some(d) => (Some(d.id), d.info.name.clone(), matches!(d.link, LinkState::Online { .. })),
            None => (None, String::new(), false),
        }
    })
}
