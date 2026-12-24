// SPDX-License-Identifier: MPL-2.0
//! `G7LinkNode`: the Timeline and data retention.

use g7link_core as core;

use crate::timeline_records::{DataRetentionCounts, TimelineKind, TimelinePage, TimelineRetention};
use crate::{G7LinkNode, Result, parse_id};

#[uniffi::export]
impl G7LinkNode {
    // ---- Timeline ----

    /// Returns the local timeline's retention policy.
    pub fn timeline_retention(&self) -> Result<TimelineRetention> {
        Ok(self.node.timeline_retention()?.into())
    }

    /// Updates the local timeline's retention policy and runs an immediate purge.
    pub fn set_timeline_retention(&self, max_days: u32, max_entries: u32) -> Result<()> {
        Ok(self.node.set_timeline_retention(core::TimelineRetention { max_days, max_entries })?)
    }

    /// Queries a page of the local cross-device timeline (newest first).
    pub fn timeline_page(
        &self,
        kind: Option<TimelineKind>,
        device_id: Option<String>,
        search: Option<String>,
        offset: u32,
        limit: u32,
    ) -> Result<TimelinePage> {
        let device = match device_id {
            Some(ref id) if !id.is_empty() => Some(parse_id(id)?),
            _ => None,
        };
        Ok(self
            .node
            .timeline_page(&core::TimelineQuery {
                kind: kind.map(Into::into),
                device,
                search,
                offset,
                limit,
            })?
            .into())
    }

    /// Deletes one timeline entry by row ID.
    pub fn delete_timeline_entry(&self, id: i64) -> Result<bool> {
        Ok(self.node.delete_timeline_entry(id)?)
    }

    /// Clears all timeline entries.
    pub fn clear_timeline(&self) -> Result<()> {
        let _ = self.node.clear_timeline()?;
        Ok(())
    }

    /// Updates a timeline entry matching `ref_id` (e.g. after publishing an
    /// incoming transfer to `MediaStore`).
    pub fn update_timeline_by_ref(
        &self,
        ref_id: String,
        kind: TimelineKind,
        title: String,
        detail: String,
        target: String,
        size_bytes: u64,
    ) {
        self.node.update_timeline_by_ref(&ref_id, kind.into(), &title, &detail, &target, size_bytes);
    }

    // ---- Data retention & privacy ----

    /// Returns current item/byte counts and retention settings across local history and caches.
    pub fn data_retention_counts(&self) -> DataRetentionCounts {
        self.node.data_retention_counts().into()
    }

    /// Clears all locally cached `MessagingStyle` chat threads and messages.
    pub fn clear_message_cache(&self) -> Result<()> {
        Ok(self.node.clear_message_cache()?)
    }

    /// Clears all file transfer records from the local timeline without deleting downloaded files.
    pub fn clear_received_file_history(&self) -> Result<()> {
        Ok(self.node.clear_received_file_history()?)
    }

    /// Wipes all local history and caches (encrypted clipboard history, timeline, and message cache)
    /// while preserving device identity, paired devices, and per-device feature toggles.
    pub fn clear_all_local_data(&self) -> Result<()> {
        Ok(self.node.clear_all_local_data()?)
    }
}
