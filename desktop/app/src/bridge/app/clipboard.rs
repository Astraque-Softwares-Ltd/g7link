// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard and its history, sent and copied; links opened on the phone; and
//! pictures its camera takes for this PC.

use std::sync::Mutex;

use cxx_qt_lib::QString;

use super::{
    any_thread::{LAST_TOAST_ACTION, ToastAction, show_message},
    qobject,
};
use crate::{core_host, i18n::tr, state::AppState};

impl qobject::AppController {
    pub fn send_clipboard(&self, device: &QString) {
        if let Some(id) = super::super::parse_device(device) {
            crate::clipboard::send_now(id);
        }
    }

    pub fn send_clipboard_history(&self, device: &QString, id: &QString) {
        if let Some(dev) = super::super::parse_device(device) {
            crate::clipboard::send_history_item(dev, &String::from(id));
        }
    }

    pub fn copy_clipboard_history(&self, id: &QString) {
        crate::clipboard::copy_history_item(&String::from(id));
    }

    pub fn pin_clipboard_history(&self, id: &QString, pinned: bool) {
        crate::clipboard::pin_history_item(&String::from(id), pinned);
    }

    pub fn delete_clipboard_history(&self, id: &QString) {
        crate::clipboard::delete_history_item(&String::from(id));
    }

    pub fn clear_clipboard_history(&self) {
        crate::clipboard::clear_history();
    }

    pub fn run_clip_suggestion(&self) {
        let action =
            LAST_TOAST_ACTION.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner()).take();
        match action {
            Some(ToastAction::UndoQueuedSend { device, item_id }) => {
                if crate::continuity_camera::view().busy {
                    crate::continuity_camera::cancel();
                }
                if let Some(id) = item_id {
                    crate::transfers::cancel_queue_item(&id);
                } else {
                    crate::transfers::cancel_all_queued(Some(device));
                }
                show_message(tr!("App", "Send cancelled"));
            }
            Some(ToastAction::UndoDismiss) => core_host::host().hub.update(AppState::undo_dismiss),
            _ => crate::clipboard::run_last_suggestion(),
        }
    }

    pub fn open_link_on_phone(&self, device: &QString, text: &QString) {
        if let Some(id) = super::super::parse_device(device) {
            crate::links::send_to(id, String::from(text));
        }
    }

    pub fn is_handoff_text(&self, text: &QString) -> bool {
        crate::links::is_handoff_text(&String::from(text))
    }

    pub fn start_continuity_camera(&self, mode: &QString) {
        let idx = self.current_device.max(0) as usize;
        crate::continuity_camera::start_for_index(idx, &String::from(mode));
    }

    pub fn cancel_continuity_camera(&self) {
        crate::continuity_camera::cancel();
    }

    pub fn confirm_continuity_paste(&self) {
        crate::continuity_camera::confirm_paste();
    }

    pub fn dismiss_continuity_paste(&self) {
        crate::continuity_camera::dismiss_paste();
    }

    pub fn copy_text(&self, text: &QString) {
        let s = String::from(text);
        if s.is_empty() {
            return;
        }
        match crate::sys::clipboard::write(&s) {
            Ok(()) => show_message(tr!("App", "Copied to clipboard.")),
            Err(_) => show_message(tr!("App", "Could not copy to the clipboard.")),
        }
    }
}
