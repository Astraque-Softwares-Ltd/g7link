// SPDX-License-Identifier: GPL-3.0-or-later
//! What's kept on this PC, summed up for Settings, and clearing it.

use std::{pin::Pin, sync::Mutex};

use cxx_qt::{CxxQtThread, Threading};
use cxx_qt_lib::QString;

use super::{OneAtATime, any_thread::show_message, qobject};
use crate::{core_host, i18n::tr, state::Changes};

/// The retention summary being worked out: it reads whole caches, so one at a
/// time, and one more after it when something changed meanwhile.
static RETENTION_REFRESH: Mutex<OneAtATime> = Mutex::new(OneAtATime { running: false, again: false });

fn retention_refresh(f: impl FnOnce(&mut OneAtATime) -> bool) -> bool {
    f(&mut RETENTION_REFRESH.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(super) fn spawn_data_retention_refresh(qt: CxxQtThread<qobject::AppController>) {
    if !retention_refresh(OneAtATime::start) {
        return;
    }
    core_host::host().runtime.spawn_blocking(move || {
        loop {
            let summary = compute_data_retention_json();
            let _ = qt.queue(move |mut object| {
                let q = QString::from(&summary);
                if *object.data_retention_summary() != q {
                    object.as_mut().set_data_retention_summary(q);
                }
            });
            if !retention_refresh(OneAtATime::finish) {
                break;
            }
        }
    });
}

impl qobject::AppController {
    pub fn refresh_data_retention(self: Pin<&mut Self>) {
        spawn_data_retention_refresh(self.qt_thread());
    }

    pub fn clear_notification_history(self: Pin<&mut Self>) {
        core_host::host().hub.update(|s| s.clear_notification_history() | Changes::DATA_RETENTION);
        crate::notification_store::clear_disk();
        self.refresh_data_retention();
    }

    pub fn clear_message_cache(self: Pin<&mut Self>) {
        if let Some(Err(e)) = core_host::node().map(|node| node.clear_message_cache()) {
            tracing::warn!(error = %e, "can't clear the message cache");
            show_message(tr!("App", "Some messages couldn't be cleared. Try again."));
        }
        crate::messages::clear_cache();
        core_host::host().hub.changed(Changes::DATA_RETENTION);
        self.refresh_data_retention();
    }

    pub fn clear_photo_thumbnails(self: Pin<&mut Self>) {
        crate::photos::clear_cache();
        core_host::host().hub.changed(Changes::DATA_RETENTION);
        self.refresh_data_retention();
    }

    pub fn clear_received_file_history(self: Pin<&mut Self>) {
        if let Some(Err(e)) = core_host::node().map(|node| node.clear_received_file_history()) {
            tracing::warn!(error = %e, "can't clear the received file history");
            show_message(tr!("App", "The received file history couldn't be cleared. Try again."));
        }
        core_host::host()
            .hub
            .update(|s| s.clear_transfer_history() | Changes::TIMELINE | Changes::DATA_RETENTION);
        self.refresh_data_retention();
    }

    pub fn clear_everything(mut self: Pin<&mut Self>) {
        let failed = match core_host::node().map(|node| node.clear_all_local_data()) {
            Some(Err(e)) => {
                tracing::warn!(error = %e, "can't clear local data");
                true
            }
            _ => false,
        };
        crate::clipboard::clear_history();
        core_host::host().hub.update(|s| {
            s.clear_notification_history()
                | s.clear_transfer_history()
                | Changes::CLIPBOARD
                | Changes::TIMELINE
                | Changes::DATA_RETENTION
        });
        crate::notification_store::clear_disk();
        crate::messages::clear_cache();
        crate::photos::clear_cache();
        self.as_mut().refresh_data_retention();
        if failed {
            show_message(tr!("App", "Some history couldn't be cleared. Try again."));
        } else {
            self.toast(QString::from("Cleared all local history and caches"));
        }
    }
}

fn compute_data_retention_json() -> String {
    let counts = core_host::node().map(|n| n.data_retention_counts()).unwrap_or_default();
    let (notification_history, notification_history_enabled, transfer_records) =
        core_host::host().hub.read(|s| {
            let finished = s.transfers.iter().filter(|t| t.transfer.state.is_finished()).count();
            (s.history.len(), s.history_enabled, finished)
        });
    let notification_image_bytes = crate::notifications::cached_image_bytes();
    let (cached_sms_threads, cached_sms_messages, message_attachment_bytes) = crate::messages::cache_stats();
    let (photo_thumb_files, photo_thumb_bytes) = crate::photos::cache_stats();
    serde_json::json!({
        "clipboardItems": counts.clipboard_items,
        "clipboardBytes": counts.clipboard_bytes,
        "timelineItems": counts.timeline_items,
        "timelineRetentionDays": counts.timeline_retention_days,
        "notificationHistory": notification_history,
        "notificationHistoryEnabled": notification_history_enabled,
        "notificationImageBytes": notification_image_bytes,
        "chatThreads": counts.chat_threads,
        "chatMessages": counts.chat_messages,
        "cachedSmsThreads": cached_sms_threads,
        "cachedSmsMessages": cached_sms_messages,
        "messageAttachmentBytes": message_attachment_bytes,
        "photoThumbFiles": photo_thumb_files,
        "photoThumbBytes": photo_thumb_bytes,
        "receivedFileRecords": counts.received_file_records as usize + transfer_records,
    })
    .to_string()
}
