// SPDX-License-Identifier: MPL-2.0
//! Events to the apps, and the notification history that goes with them.

use g7link_protocol::{
    DeviceId,
    messages::{Notification, NotificationChatMessage, NotificationConversation},
};

use super::{EVENT_CAPACITY, EVENT_PAYLOAD_BUDGET, Shared, lock};
use crate::events::NodeEvent;

/// The text of `n` for the in-memory notification history, which is only
/// listed and searched: its icon, picture and avatars stay out.
pub(super) fn history_copy(n: &Notification) -> Notification {
    Notification {
        key: n.key.clone(),
        app: n.app.clone(),
        app_name: n.app_name.clone(),
        title: n.title.clone(),
        text: n.text.clone(),
        sub: n.sub.clone(),
        when: n.when,
        actions: n.actions.clone(),
        silent: n.silent,
        ongoing: n.ongoing,
        icon: None,
        image: None,
        live: n.live.clone(),
        conversation: n.conversation.as_ref().map(|c| NotificationConversation {
            v: c.v,
            id: c.id.clone(),
            title: c.title.clone(),
            group: c.group,
            avatar: None,
            messages: c
                .messages
                .iter()
                .map(|m| NotificationChatMessage {
                    sender: m.sender.clone(),
                    text: m.text.clone(),
                    time: m.time,
                    self_sent: m.self_sent,
                    avatar: None,
                })
                .collect(),
        }),
    }
}

/// The bytes `event` carries beyond its own size, for the ones that can carry a lot.
fn payload_bytes(event: &NodeEvent) -> usize {
    match event {
        NodeEvent::PcAudioFrame { pcm, .. } => pcm.len(),
        NodeEvent::CameraCaptureReceived { data, .. } => data.len(),
        _ => 0,
    }
}

/// The notification history's order: newest first, then by key.
pub(super) fn history_order(a: &Notification, b: &Notification) -> std::cmp::Ordering {
    b.when.cmp(&a.when).then_with(|| a.key.cmp(&b.key))
}

impl Shared {
    pub fn emit(&self, event: NodeEvent) {
        let bytes = payload_bytes(&event);
        // Sent under the lock, so the sizes stay in the ring's order.
        let mut payloads = lock(&self.event_payloads);
        if matches!(event, NodeEvent::PcAudioFrame { .. }) {
            // An event stays in the ring until every subscriber has seen it: one that
            // lags mustn't keep sound piling up there, so past the budget sound is let go.
            let held: usize = payloads.iter().rev().take(self.events.len()).sum();
            if held.saturating_add(bytes) > EVENT_PAYLOAD_BUDGET {
                return;
            }
        }
        if payloads.len() == EVENT_CAPACITY {
            payloads.pop_front();
        }
        payloads.push_back(bytes);
        // No subscribers is fine; events are a UI convenience.
        let _ = self.events.send(event);
    }

    pub(crate) fn peer_name(&self, peer: &DeviceId) -> String {
        self.store
            .get_peer(peer)
            .ok()
            .flatten()
            .map(|p| p.info.name)
            .or_else(|| self.localsend.peer_name(peer))
            .unwrap_or_else(|| peer.short())
    }

    pub(crate) fn record_timeline(&self, mut entry: crate::timeline::NewTimelineEntry) -> Option<i64> {
        if entry.device_name.is_empty() {
            entry.device_name = self.peer_name(&entry.device_id);
        }
        let id = self.store.insert_timeline(&entry, crate::now_unix()).ok()?;
        self.emit(NodeEvent::TimelineChanged);
        Some(id)
    }

    pub(crate) fn record_timeline_clip(
        &self,
        peer: DeviceId,
        peer_name: &str,
        incoming: bool,
        detail: &str,
        clip_id: String,
        evicted_ids: Vec<String>,
    ) {
        for evicted in evicted_ids {
            let _ = self.store.delete_timeline_by_ref(&evicted);
        }
        let _ = self.store.delete_timeline_by_ref(&clip_id);
        let _ = self.record_timeline(crate::timeline::NewTimelineEntry {
            kind: crate::TimelineKind::Clip,
            device_id: peer,
            device_name: peer_name.to_owned(),
            incoming,
            timestamp: crate::now_unix(),
            title: String::new(),
            detail: detail.to_owned(),
            target: String::new(),
            size_bytes: 0,
            duration_secs: 0,
            ref_id: Some(clip_id),
        });
    }

    pub(crate) fn finish_timeline_session(&self, row_id: i64, duration_secs: u64) {
        if self.store.update_timeline_duration(row_id, duration_secs.max(1)).unwrap_or(false) {
            self.emit(NodeEvent::TimelineChanged);
        }
    }

    pub(crate) fn nudge_reconnect(&self) {
        for supervisor in lock(&self.supervisors).values() {
            supervisor.wake.notify_one();
        }
    }
}
