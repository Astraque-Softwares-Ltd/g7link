// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window starts with, and which changes it listens to.

use std::{
    pin::Pin,
    sync::{Mutex, atomic::Ordering},
};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use super::{
    any_thread::{CONTROLLER, QUIT_REQUESTED},
    home::note_page,
    qobject,
    retention::spawn_data_retention_refresh,
    tasks::{PENDING_JUMP_TASKS, dispatch_jump_task, on_tray_event},
};
use crate::{
    i18n::tr,
    state::Changes,
    sys::{self, tray},
};

impl cxx_qt::Initialize for qobject::AppController {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().set_version(QString::from(env!("CARGO_PKG_VERSION")));
        self.as_mut().set_distro(QString::from(sys::distro().as_deref().unwrap_or_default()));
        self.as_mut().set_os_label(QString::from(&sys::os_label()));
        self.as_mut().set_current_page(QString::from("home"));
        self.as_mut().on_current_page_changed(|o| note_page(&String::from(o.current_page()))).release();
        self.as_mut().set_can_update(crate::updater::can_update());
        // Nothing downloading yet (0 would show an empty bar).
        self.as_mut().set_update_progress(-1.0);
        self.as_mut().set_clipboard_history(QString::from(&crate::clipboard::history_json()));
        self.as_mut().set_timeline_preview(QString::from(&super::super::timeline::preview_json()));
        self.as_mut().set_command_palette_results(QString::from("[]"));
        self.as_mut().set_data_retention_summary(QString::default());
        self.as_mut().set_localsend_peers_json(QString::from("[]"));
        self.as_mut().set_shelf_items(QString::default());
        if let Ok(qr) = crate::qr::encode("https://github.com/Astraque-Softwares-Ltd/g7link/releases/latest")
        {
            let svg = format!(
                "data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\"><rect width=\"{size}\" height=\"{size}\" fill=\"white\"/><path d=\"{path}\" fill=\"black\"/></svg>",
                size = qr.size,
                path = qr.path
            );
            self.as_mut().set_apk_qr_path(QString::from(&qr.path));
            self.as_mut().set_apk_qr_size(qr.size as i32);
            self.as_mut().set_apk_qr_svg(QString::from(&svg));
        }
        self.as_mut().set_launcher_theme(QString::from(&crate::launcher_theme::current_json()));
        let qt = self.qt_thread();
        crate::launcher_theme::watch(move |json| {
            let _ = qt.queue(move |object| object.set_launcher_theme(QString::from(&json)));
        });
        // Until the background check answers: no "notifications are off" flash at start.
        self.as_mut().set_toasts_enabled(true);
        self.as_mut().refresh_appearance();
        self.as_mut().refresh_localsend_state();
        let qt = self.qt_thread();
        *CONTROLLER.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner()) = Some(qt.clone());
        if QUIT_REQUESTED.load(Ordering::Acquire) {
            let _ = qt.queue(|object| object.quit_requested());
        }
        for task in std::mem::take(&mut *PENDING_JUMP_TASKS.lock().unwrap_or_else(|e| e.into_inner())) {
            dispatch_jump_task(&qt, task);
        }
        super::super::subscribe(
            qt.clone(),
            Changes::STATUS
                | Changes::DEVICES
                | Changes::DEVICE_METRICS
                | Changes::CAPABILITIES
                | Changes::RINGING
                | Changes::REMOTE
                | Changes::TOGGLES
                | Changes::QUEUE,
            Self::refresh,
        );
        super::super::subscribe(qt.clone(), Changes::UPDATE, |object| {
            // Its name for people: "0.1.5", or "Nightly 7 (Amber Clover)".
            let version = crate::updater::available().map(|u| u.title()).unwrap_or_default();
            object.set_update_version(QString::from(&version));
        });
        super::super::subscribe(qt.clone(), Changes::CLIPBOARD, |mut object| {
            let json = crate::clipboard::history_json();
            object.as_mut().set_clipboard_history(QString::from(&json));
            let preview_q = QString::from(&super::super::timeline::preview_json());
            if *object.timeline_preview() != preview_q {
                object.as_mut().set_timeline_preview(preview_q);
            }
            if object.shelf_open {
                object.prepare_shelf();
            }
        });
        super::super::subscribe(
            qt.clone(),
            Changes::TIMELINE | Changes::DEVICES | Changes::STATUS,
            |mut object| {
                let preview_q = QString::from(&super::super::timeline::preview_json());
                if *object.timeline_preview() != preview_q {
                    object.as_mut().set_timeline_preview(preview_q);
                }
                if object.shelf_open {
                    object.prepare_shelf();
                }
            },
        );
        super::super::subscribe(qt.clone(), Changes::TRANSFERS | Changes::PHOTOS, |object| {
            if object.shelf_open {
                object.prepare_shelf();
            }
        });
        super::super::subscribe(qt.clone(), Changes::CONTINUITY, Self::refresh_continuity);
        super::super::subscribe(qt.clone(), Changes::PALETTE, Self::refresh_palette);
        super::super::subscribe(
            qt.clone(),
            Changes::LOCALSEND | Changes::STATUS,
            Self::refresh_localsend_state,
        );
        super::super::subscribe(
            qt.clone(),
            Changes::DATA_RETENTION
                | Changes::CLIPBOARD
                | Changes::TIMELINE
                | Changes::HISTORY
                | Changes::MESSAGES
                | Changes::PHOTOS,
            |object| {
                spawn_data_retention_refresh(object.qt_thread());
            },
        );

        let labels = tray::MenuLabels {
            open: tr!("App", "Open G7 Link"),
            command_palette: tr!("App", "Command palette"),
            shelf: tr!("App", "Toggle Shelf"),
            record_screen: tr!("App", "Record screen"),
            take_photo: tr!("App", "Take photo with phone"),
            scan_document: tr!("App", "Scan document with phone"),
            find_phone: tr!("App", "Find my phone"),
            open_link: tr!("App", "Open copied link on phone"),
            pause_notifications: tr!("App", "Pause phone notifications"),
            resume_notifications: tr!("App", "Resume phone notifications"),
            quit: tr!("App", "Quit G7 Link"),
        };
        match tray::Tray::create("G7 Link", labels, move |event| on_tray_event(&qt, event)) {
            Ok(tray) => self.rust_mut().tray = Some(tray),
            Err(e) => tracing::warn!(error = %e, "no tray icon"),
        }
    }
}
