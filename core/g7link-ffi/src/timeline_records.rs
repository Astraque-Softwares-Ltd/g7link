// SPDX-License-Identifier: MPL-2.0
//! Records of the Timeline and data retention.

use g7link_core as core;

/// Kind of cross-device activity recorded in the local timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TimelineKind {
    File,
    Clip,
    Link,
    Photo,
    Recording,
    Session,
}

impl From<core::TimelineKind> for TimelineKind {
    fn from(k: core::TimelineKind) -> Self {
        match k {
            core::TimelineKind::File => TimelineKind::File,
            core::TimelineKind::Clip => TimelineKind::Clip,
            core::TimelineKind::Link => TimelineKind::Link,
            core::TimelineKind::Photo => TimelineKind::Photo,
            core::TimelineKind::Recording => TimelineKind::Recording,
            core::TimelineKind::Session => TimelineKind::Session,
        }
    }
}

impl From<TimelineKind> for core::TimelineKind {
    fn from(k: TimelineKind) -> Self {
        match k {
            TimelineKind::File => core::TimelineKind::File,
            TimelineKind::Clip => core::TimelineKind::Clip,
            TimelineKind::Link => core::TimelineKind::Link,
            TimelineKind::Photo => core::TimelineKind::Photo,
            TimelineKind::Recording => core::TimelineKind::Recording,
            TimelineKind::Session => core::TimelineKind::Session,
        }
    }
}

/// One item in the local cross-device timeline.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimelineEntry {
    pub id: i64,
    pub kind: TimelineKind,
    pub device_id: String,
    pub device_name: String,
    pub incoming: bool,
    pub timestamp: i64,
    pub title: String,
    pub detail: String,
    pub target: String,
    pub size_bytes: u64,
    pub duration_secs: u64,
    pub ref_id: Option<String>,
    pub clip_available: bool,
    pub image_data_url: Option<String>,
}

impl From<core::TimelineEntry> for TimelineEntry {
    fn from(e: core::TimelineEntry) -> Self {
        let (title, detail, target) =
            if e.kind == core::TimelineKind::Clip && !e.title.is_empty() && e.title != "Image clip" {
                let raw = e.title.clone();
                let (friendly, raw_detail) = core::format_clip_display(&e.title);
                let det = raw_detail.unwrap_or(e.detail);
                let tgt = if e.target.is_empty() { raw } else { e.target };
                (friendly, det, tgt)
            } else {
                (e.title, e.detail, e.target)
            };
        TimelineEntry {
            id: e.id,
            kind: e.kind.into(),
            device_id: e.device_id.to_string(),
            device_name: e.device_name,
            incoming: e.incoming,
            timestamp: e.timestamp,
            title,
            detail,
            target,
            size_bytes: e.size_bytes,
            duration_secs: e.duration_secs,
            ref_id: e.ref_id,
            clip_available: e.clip_available,
            image_data_url: e.image_data_url,
        }
    }
}

/// A paged result from the local timeline.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimelinePage {
    pub items: Vec<TimelineEntry>,
    pub has_more: bool,
    pub total: u32,
}

impl From<core::TimelinePage> for TimelinePage {
    fn from(p: core::TimelinePage) -> Self {
        TimelinePage {
            items: p.entries.into_iter().map(Into::into).collect(),
            has_more: p.has_more,
            total: p.total,
        }
    }
}

/// Retention policy for the local timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct TimelineRetention {
    pub max_days: u32,
    pub max_entries: u32,
}

impl From<core::TimelineRetention> for TimelineRetention {
    fn from(r: core::TimelineRetention) -> Self {
        TimelineRetention { max_days: r.max_days, max_entries: r.max_entries }
    }
}

/// Summary of locally stored history and cache counts for Privacy & Data settings.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DataRetentionCounts {
    pub clipboard_items: u32,
    pub clipboard_bytes: u64,
    pub timeline_items: u32,
    pub timeline_retention_days: u32,
    pub chat_threads: u32,
    pub chat_messages: u32,
    pub received_file_records: u32,
}

impl From<core::DataRetentionCounts> for DataRetentionCounts {
    fn from(c: core::DataRetentionCounts) -> Self {
        DataRetentionCounts {
            clipboard_items: c.clipboard_items,
            clipboard_bytes: c.clipboard_bytes,
            timeline_items: c.timeline_items,
            timeline_retention_days: c.timeline_retention_days,
            chat_threads: c.chat_threads,
            chat_messages: c.chat_messages,
            received_file_records: c.received_file_records,
        }
    }
}
