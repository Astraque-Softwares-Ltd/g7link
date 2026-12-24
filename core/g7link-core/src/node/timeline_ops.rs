// SPDX-License-Identifier: MPL-2.0
//! `Node`: the Timeline, data retention and privacy.

use g7link_protocol::DeviceId;

use super::{Node, lock};
use crate::{Result, events::NodeEvent};

impl Node {
    // ---- Timeline ----

    /// Returns the current retention policy for the local timeline.
    pub fn timeline_retention(&self) -> Result<crate::TimelineRetention> {
        self.shared.store.timeline_retention()
    }

    /// Sets the retention policy for the local timeline and runs auto-purge immediately.
    pub fn set_timeline_retention(&self, retention: crate::TimelineRetention) -> Result<()> {
        self.shared.store.set_timeline_retention(retention, crate::now_unix())?;
        self.shared.emit(NodeEvent::TimelineChanged);
        Ok(())
    }

    /// Queries one page of the local timeline, resolving linked clipboard items
    /// in memory without duplicating clip content in SQLite.
    pub fn timeline_page(&self, query: &crate::TimelineQuery) -> Result<crate::TimelinePage> {
        let matching_clip_refs: Vec<String> = match query.search.as_deref().map(str::trim) {
            Some(q) if !q.is_empty() => {
                self.shared.clipboard_history.list(Some(q)).into_iter().map(|c| c.id).collect()
            }
            _ => Vec::new(),
        };
        let mut page = self.shared.store.query_timeline(query, &matching_clip_refs)?;
        for entry in &mut page.entries {
            self.resolve_timeline_clip(entry);
            Self::resolve_timeline_link(entry);
        }
        Ok(page)
    }

    /// Returns one timeline entry by ID, resolving its linked clip if any.
    pub fn timeline_entry(&self, id: i64) -> Result<Option<crate::TimelineEntry>> {
        let mut entry = self.shared.store.get_timeline(id)?;
        if let Some(ref mut e) = entry {
            self.resolve_timeline_clip(e);
            Self::resolve_timeline_link(e);
        }
        Ok(entry)
    }

    /// Records a custom local timeline entry (e.g. a saved mirror screenshot or
    /// mirror video recording) and emits [`NodeEvent::TimelineChanged`].
    #[allow(clippy::too_many_arguments)]
    pub fn record_timeline(
        &self,
        kind: crate::TimelineKind,
        peer: DeviceId,
        incoming: bool,
        title: String,
        detail: String,
        target: String,
        size_bytes: u64,
        duration_secs: u64,
        ref_id: Option<String>,
    ) -> Option<i64> {
        self.shared.record_timeline(crate::timeline::NewTimelineEntry {
            kind,
            device_id: peer,
            device_name: self.shared.peer_name(&peer),
            incoming,
            timestamp: crate::now_unix(),
            title,
            detail,
            target,
            size_bytes,
            duration_secs,
            ref_id,
        })
    }

    /// Updates a timeline entry matching `ref_id` (e.g. when a photo or voice
    /// recording finishes post-processing into its final destination).
    pub fn update_timeline_by_ref(
        &self,
        ref_id: &str,
        kind: crate::TimelineKind,
        title: &str,
        detail: &str,
        target: &str,
        size_bytes: u64,
    ) -> bool {
        let updated = self
            .shared
            .store
            .update_timeline_by_ref(ref_id, kind, title, detail, target, size_bytes)
            .unwrap_or(false);
        if updated {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        updated
    }

    /// Removes a timeline entry matching `ref_id` (e.g. private photo preview fetches).
    pub fn delete_timeline_by_ref(&self, ref_id: &str) -> bool {
        let deleted = self.shared.store.delete_timeline_by_ref(ref_id).unwrap_or(false);
        if deleted {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        deleted
    }

    /// Removes one entry from the local timeline by row ID.
    pub fn delete_timeline_entry(&self, id: i64) -> Result<bool> {
        let deleted = self.shared.store.delete_timeline(id)?;
        if deleted {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        Ok(deleted)
    }

    /// Clears all entries from the local timeline.
    pub fn clear_timeline(&self) -> Result<usize> {
        let removed = self.shared.store.clear_timeline()?;
        if removed > 0 {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        Ok(removed)
    }

    // ---- Data retention & privacy ----

    /// Returns current item/byte counts and retention settings across local history and caches.
    pub fn data_retention_counts(&self) -> DataRetentionCounts {
        let (clip_count, clip_bytes) = self.shared.clipboard_history.count_and_bytes();
        let timeline_items = self.shared.store.timeline_total_count().unwrap_or(0);
        let timeline_retention_days = self
            .shared
            .store
            .timeline_retention()
            .map(|r| r.max_days)
            .unwrap_or(crate::DEFAULT_TIMELINE_MAX_DAYS);
        let (chat_threads, chat_messages) = self.shared.store.chat_cache_counts().unwrap_or((0, 0));
        let received_file_records =
            self.shared.store.timeline_count_by_kind(crate::TimelineKind::File).unwrap_or(0);
        DataRetentionCounts {
            clipboard_items: u32::try_from(clip_count).unwrap_or(u32::MAX),
            clipboard_bytes: clip_bytes,
            timeline_items,
            timeline_retention_days,
            chat_threads,
            chat_messages,
            received_file_records,
        }
    }

    /// Clears all locally cached `MessagingStyle` chat threads and messages.
    pub fn clear_message_cache(&self) -> Result<()> {
        let removed = self.shared.store.clear_chat_threads()?;
        if removed > 0
            && let Ok(peers) = self.shared.store.list_peers()
        {
            for peer in peers {
                self.shared.emit(NodeEvent::SmsChanged { device: peer.id, thread: None });
            }
        }
        Ok(())
    }

    /// Clears all file transfer records (`TimelineKind::File`) from the local timeline
    /// without deleting downloaded files on disk.
    pub fn clear_received_file_history(&self) -> Result<()> {
        let removed = self.shared.store.delete_timeline_kind(crate::TimelineKind::File)?;
        if removed > 0 {
            self.shared.emit(NodeEvent::TimelineChanged);
        }
        Ok(())
    }

    /// Wipes all local history and caches (encrypted clipboard history + image files,
    /// timeline entries, and `MessagingStyle` conversation cache) while preserving
    /// device identity, paired devices, per-device feature toggles, and the outgoing send queue.
    pub fn clear_all_local_data(&self) -> Result<()> {
        self.shared.clipboard_history.clear()?;
        *self.shared.last_clip_suggestion.lock().unwrap_or_else(|e| e.into_inner()) = None;
        lock(&self.shared.notification_history).clear();
        self.shared.notifications.clear_all();
        self.shared.store.clear_all_history_and_cache()?;
        // Files waiting to send stay: they're only references, and the user
        // chose to send them. What's copied or linked goes with everything else.
        self.shared.store.remove_queue_items_of_kinds(&[
            crate::QueueKind::Clipboard,
            crate::QueueKind::ClipboardImage,
            crate::QueueKind::Link,
            crate::QueueKind::TaskNotify,
        ])?;
        self.shared.emit(NodeEvent::QueueChanged);
        self.shared.emit(NodeEvent::ClipboardHistoryChanged);
        self.shared.emit(NodeEvent::TimelineChanged);
        if let Ok(peers) = self.shared.store.list_peers() {
            for peer in peers {
                self.shared.emit(NodeEvent::SmsChanged { device: peer.id, thread: None });
            }
        }
        Ok(())
    }

    fn resolve_timeline_clip(&self, entry: &mut crate::TimelineEntry) {
        if entry.kind != crate::TimelineKind::Clip {
            return;
        }
        if let Some(ref_id) = entry.ref_id.as_deref()
            && let Some(clip) = self.shared.clipboard_history.entry(ref_id)
        {
            entry.clip_available = true;
            match clip.kind {
                crate::ClipboardItemKind::Text => {
                    entry.title = clip.text;
                    entry.detail = "text".into();
                }
                crate::ClipboardItemKind::Image => {
                    entry.title = "Image clip".into();
                    entry.detail = clip.mime.unwrap_or_else(|| "image/png".into());
                    if self.shared.clipboard_history.has_image(ref_id) {
                        entry.image_data_url = Some(String::new());
                    }
                }
            }
        } else {
            entry.clip_available = false;
            if entry.title.is_empty() {
                entry.title =
                    if entry.detail.contains("image") { "Image clip".into() } else { "Text clip".into() };
            }
        }
    }

    fn resolve_timeline_link(entry: &mut crate::TimelineEntry) {
        if entry.kind != crate::TimelineKind::Link {
            return;
        }
        let raw_url = if !entry.target.is_empty() {
            entry.target.clone()
        } else if !entry.title.is_empty() {
            entry.title.clone()
        } else {
            return;
        };
        let lower = raw_url.get(..8).map(str::to_ascii_lowercase).unwrap_or_default();
        let is_uri =
            lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("geo:");
        if !is_uri {
            return;
        }
        let title_lower = entry.title.get(..8).map(str::to_ascii_lowercase).unwrap_or_default();
        let title_is_raw_uri = entry.title.is_empty()
            || entry.title == raw_url
            || title_lower.starts_with("http://")
            || title_lower.starts_with("https://")
            || title_lower.starts_with("geo:");
        if title_is_raw_uri {
            let (friendly_title, detail) = crate::handoff::timeline_link_title_and_detail(&raw_url, None);
            entry.title = friendly_title;
            entry.detail = detail;
        } else if entry.detail != raw_url {
            entry.detail = raw_url;
        }
    }
}

/// Summary of locally stored history and cache counts for the Privacy & Data settings UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DataRetentionCounts {
    pub clipboard_items: u32,
    pub clipboard_bytes: u64,
    pub timeline_items: u32,
    pub timeline_retention_days: u32,
    pub chat_threads: u32,
    pub chat_messages: u32,
    pub received_file_records: u32,
}
