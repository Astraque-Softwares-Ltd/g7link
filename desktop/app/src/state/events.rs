// SPDX-License-Identifier: GPL-3.0-or-later
//! What each of the core's events changes.

use std::time::Instant;

use g7link_core::{DeviceId, LinkState, NodeEvent, PairingEvent};

use super::{AppState, Changes, DeviceView, NotificationView, PairingView};

impl AppState {
    /// Folds one core event into the state.
    pub fn apply(&mut self, event: &NodeEvent) -> Changes {
        let changes = self.apply_event(event);
        if changes.intersects(Changes::NOTIFICATIONS) {
            self.prune_replies();
        }
        changes
    }

    fn apply_event(&mut self, event: &NodeEvent) -> Changes {
        match event {
            NodeEvent::DeviceAdded(device) => {
                match self.device_mut(&device.id) {
                    Some(existing) => {
                        existing.info = device.info.clone();
                        existing.paired_at = device.paired_at;
                    }
                    None => {
                        self.devices.push(DeviceView::from(device.clone()));
                    }
                }
                self.sort_devices();
                Changes::DEVICES
            }
            NodeEvent::DeviceRemoved(id) => {
                let before = self.devices.len();
                self.devices.retain(|d| d.id != *id);
                let mut changes = Changes::NONE;
                if self.devices.len() != before {
                    changes |= Changes::DEVICES;
                }
                if self.matrices.remove(id).is_some() {
                    self.matrices_version = self.matrices_version.wrapping_add(1);
                    changes |= Changes::CAPABILITIES;
                }
                if self.toggles.remove(id).is_some() {
                    self.toggles_version = self.toggles_version.wrapping_add(1);
                    changes |= Changes::TOGGLES;
                }
                if self.ringing_devices.remove(id) {
                    changes |= Changes::RINGING;
                }
                if self.ringing_from == Some(*id) {
                    self.ringing_from = None;
                    changes |= Changes::RINGING;
                }
                if self.remote_prompt == Some(*id) {
                    self.remote_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.agents_prompt == Some(*id) {
                    self.agents_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.agent_sessions_prompt == Some(*id) {
                    self.agent_sessions_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.agent_reply_prompt == Some(*id) {
                    self.agent_reply_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.ble_prompt == Some(*id) {
                    self.ble_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.pc_mirror_prompt.as_ref().is_some_and(|(d, _)| d == id) {
                    self.pc_mirror_prompt = None;
                    changes |= Changes::REMOTE;
                }
                if self.laser.is_some_and(|(d, _, _)| d == *id) {
                    self.laser = None;
                    changes |= Changes::REMOTE;
                }
                let notifications = self.notifications.len();
                self.notifications.retain(|n| n.device != *id);
                if self.notifications.len() != notifications {
                    changes |= Changes::NOTIFICATIONS;
                }
                // Nothing of an unpaired phone's stays, nor comes back with Undo.
                let kept = (self.history.len(), self.last_dismissed.len());
                self.history.retain(|h| h.device != *id);
                self.last_dismissed.retain(|n| n.device != *id);
                self.notification_images.retain(|(device, _), _| device != id);
                self.cleared.retain(|(device, _), _| device != id);
                if self.history.len() != kept.0 {
                    // Saved again without them.
                    changes |= Changes::HISTORY;
                }
                if self.last_dismissed.len() != kept.1 {
                    changes |= Changes::NOTIFICATIONS;
                }
                let transfers = self.transfers.len();
                self.transfers.retain(|t| t.transfer.device != *id);
                if self.transfers.len() != transfers {
                    changes |= Changes::TRANSFERS;
                }
                let queue_len = self.send_queue.len();
                self.send_queue.retain(|q| q.peer != *id);
                if self.send_queue.len() != queue_len {
                    changes |= Changes::QUEUE | Changes::TRANSFERS;
                }
                changes | self.set_media(*id, Vec::new())
            }
            NodeEvent::ReconnectChanged { device, on } => self.update_device(device, |d| d.reconnect = *on),
            NodeEvent::WhyOffline { device, why } => self.set_why(device, *why),
            // The Apps page says what's wrong (crate::mirror::apps::elevated_help).
            NodeEvent::ElevatedAdbChanged { .. } => Changes::MIRROR,
            NodeEvent::DeviceToggleChanged { .. } => {
                self.matrices_version = self.matrices_version.wrapping_add(1);
                Changes::CAPABILITIES
            }
            NodeEvent::LinkChanged { device, link } => {
                let tier_or_path_changed = self.device(device).is_some_and(|d| {
                    !matches!(
                        (&d.link, link),
                        (LinkState::Online { path: p1, .. }, LinkState::Online { path: p2, .. }) if p1 == p2
                    )
                });
                let mut changes = if tier_or_path_changed {
                    let c = self.update_device(device, |d| {
                        d.link = link.clone();
                        d.why = d.why.filter(|_| !matches!(link, LinkState::Online { .. }));
                    });
                    if !c.is_empty() {
                        self.sort_devices();
                        c | Changes::DEVICE_METRICS
                    } else {
                        c
                    }
                } else {
                    self.update_device_metrics(device, |d| d.link = link.clone())
                };
                // A device that comes back sends what plays and its toggles then.
                if matches!(link, LinkState::Offline { .. }) {
                    changes |= self.set_toggles(*device, None);
                    changes |= self.set_media(*device, Vec::new());
                }
                changes
            }
            NodeEvent::PeerInfoChanged { device, info } => {
                self.update_device(device, |d| d.info = info.clone())
            }
            NodeEvent::PeerPowerChanged { device, power } => {
                self.update_device_metrics(device, |d| d.power = *power)
            }
            NodeEvent::Battery { device, battery } => {
                self.update_device_metrics(device, |d| d.battery = Some(battery.clone()))
            }
            NodeEvent::PhoneToggles { device, toggles } => self.set_toggles(*device, Some(toggles.clone())),
            NodeEvent::Capabilities(matrix) => {
                if self.matrices.get(&matrix.device) == Some(matrix) {
                    return Changes::NONE;
                }
                self.set_matrix(matrix.clone())
            }
            NodeEvent::Ring { device, on } => {
                let next = if *on {
                    Some(*device)
                } else {
                    self.ringing_from.filter(|id| id != device)
                };
                if self.ringing_from == next {
                    return Changes::NONE;
                }
                self.ringing_from = next;
                Changes::RINGING
            }
            NodeEvent::RemoteRing { device, on } => {
                let changed = if *on {
                    self.ringing_devices.insert(*device)
                } else {
                    self.ringing_devices.remove(device)
                };
                if changed { Changes::RINGING } else { Changes::NONE }
            }
            NodeEvent::RemoteInputRequested { device } => {
                if self.remote_prompt == Some(*device) {
                    return Changes::NONE;
                }
                self.remote_prompt = Some(*device);
                Changes::REMOTE
            }
            NodeEvent::AgentsRequested { device } => {
                if self.agents_prompt == Some(*device) {
                    return Changes::NONE;
                }
                self.agents_prompt = Some(*device);
                Changes::REMOTE
            }
            NodeEvent::AgentSessionsRequested { device } => {
                if self.agent_sessions_prompt == Some(*device) {
                    return Changes::NONE;
                }
                self.agent_sessions_prompt = Some(*device);
                Changes::REMOTE
            }
            NodeEvent::AgentReplyRequested { device } => {
                if self.agent_reply_prompt == Some(*device) {
                    return Changes::NONE;
                }
                self.agent_reply_prompt = Some(*device);
                Changes::REMOTE
            }
            NodeEvent::BleLinkRequested { device } => {
                if self.ble_prompt == Some(*device) {
                    return Changes::NONE;
                }
                self.ble_prompt = Some(*device);
                Changes::REMOTE
            }
            NodeEvent::PcMirrorRequested { device, options } => {
                self.pc_mirror_prompt = Some((*device, options.clone()));
                Changes::REMOTE
            }
            NodeEvent::Discovered(found) => {
                match self.discovered.iter_mut().find(|d| d.id == found.id) {
                    Some(existing) if existing == found => return Changes::NONE,
                    Some(existing) => *existing = found.clone(),
                    None => self.discovered.push(found.clone()),
                }
                Changes::DISCOVERED
            }
            NodeEvent::DiscoveryExpired(id) => {
                let before = self.discovered.len();
                self.discovered.retain(|d| d.id != *id);
                if self.discovered.len() == before { Changes::NONE } else { Changes::DISCOVERED }
            }
            NodeEvent::Pairing(event) => self.apply_pairing(event),
            NodeEvent::NotificationsReset { device, items } => {
                // What the phone no longer shows can't come back as the same post.
                self.cleared.retain(|(d, key), _| d != device || items.iter().any(|i| i.key == *key));
                let before = self.notifications.len();
                // What's gone since the last list went away on the phone.
                let gone: Vec<NotificationView> = self
                    .notifications
                    .iter()
                    .filter(|n| n.device == *device && !items.iter().any(|i| i.key == n.notification.key))
                    .cloned()
                    .collect();
                self.notifications.retain(|n| n.device != *device);
                if before == self.notifications.len() && items.is_empty() {
                    return Changes::NONE;
                }
                let mut changes = Changes::NOTIFICATIONS;
                for n in items {
                    if !self.is_cleared(*device, n) {
                        changes |= self.insert_notification(*device, n.clone());
                    }
                }
                changes | self.remember(gone)
            }
            NodeEvent::NotificationPosted { device, notification } => {
                if self.is_cleared(*device, notification) {
                    return Changes::NONE;
                }
                self.cleared.remove(&(*device, notification.key.clone()));
                Changes::NOTIFICATIONS | self.upsert_notification(*device, notification.clone())
            }
            NodeEvent::NotificationRemoved { device, key } => {
                let Some(at) =
                    self.notifications.iter().position(|n| n.device == *device && n.notification.key == *key)
                else {
                    return Changes::NONE;
                };
                let gone = self.notifications.remove(at);
                Changes::NOTIFICATIONS | self.remember(vec![gone])
            }
            // Feedback (crate::clipboard), notifications (crate::photos,
            // crate::calls) and state kept elsewhere (crate::messages,
            // crate::mirror).
            NodeEvent::ClipboardReceived { .. }
            | NodeEvent::PhotoAdded { .. }
            | NodeEvent::PhotosChanged { .. }
            | NodeEvent::Call { .. }
            | NodeEvent::CallLogChanged { .. }
            | NodeEvent::ContactsChanged { .. }
            | NodeEvent::SmsChanged { .. }
            | NodeEvent::Mirroring { .. }
            | NodeEvent::MirrorNotice { .. }
            // Heard on phones only.
            | NodeEvent::ElevatedRetry { .. }
            | NodeEvent::PcTextFocus { .. }
            | NodeEvent::PcTextState { .. }
            // `remote::on_event` follows these.
            | NodeEvent::TextWatch { .. }
            | NodeEvent::PcClip { .. }
            | NodeEvent::PcCapturePrompt { .. }
            | NodeEvent::AgentFolderPrompt { .. }
            | NodeEvent::PcCaptureRecordEnded { .. }
            | NodeEvent::WakeInfoChanged { .. }
            | NodeEvent::DeckLayout { .. }
            | NodeEvent::DeckState { .. }
            | NodeEvent::StorageRequested { .. }
            | NodeEvent::StorageChanged { .. }
            | NodeEvent::Webcam { .. }
            | NodeEvent::Mic { .. }
            | NodeEvent::PcAudioFrame { .. }
            | NodeEvent::CameraCaptureRequested { .. }
            | NodeEvent::CameraCaptureCancelled { .. }
            // The updater acts on it (update_relay); nothing shows.
            | NodeEvent::UpdateHint { .. }
            // A desktop notification (update_relay).
            | NodeEvent::PeerNeedsUpdate { .. }
            // The Bluetooth beacon and link follow these (sys::ble_beacon,
            // ble_link); nothing shows.
            | NodeEvent::BleKeysChanged
            | NodeEvent::BleOutbound { .. }
            | NodeEvent::BleWanted { .. }
            | NodeEvent::BleLinkChanged { .. }
            | NodeEvent::BleHoldChanged { .. }
            // A phone's own touchpad route; a PC has none.
            | NodeEvent::RemoteRouteChanged { .. }
            // A phone follows a PC's agents; this is a PC.
            | NodeEvent::AgentCatalog { .. }
            | NodeEvent::AgentEvent { .. }
            | NodeEvent::AgentAsk { .. }
            | NodeEvent::AgentAsked { .. }
            | NodeEvent::AgentSession { .. }
            | NodeEvent::AgentSessionItem { .. }
            | NodeEvent::AgentQuestion { .. }
            | NodeEvent::AgentQuestioned { .. }
            | NodeEvent::AgentDraft { .. }
            | NodeEvent::AgentTurn { .. }
            | NodeEvent::AgentCut { .. }
            | NodeEvent::AgentImport { .. }
            | NodeEvent::AgentOutbox { .. }
            | NodeEvent::AgentPresence { .. }
            | NodeEvent::AgentGit { .. }
            | NodeEvent::AgentGitJob { .. }
            // What a phone shows; the agents' presence reads it (Node::agent_views).
            | NodeEvent::AgentViewing { .. }
            // Phones only: a PC hands them threads, it never gets one this way.
            | NodeEvent::AgentHandoff { .. }
            // Phones only: a PC switches what they show beside it.
            | NodeEvent::AgentBeside { .. }
            // Phones only: a PC's script runs, as its phones see them.
            | NodeEvent::AgentScriptRun { .. }
            // Copied and toasted (notifications).
            | NodeEvent::OneTimeCode { .. } => Changes::NONE,
            NodeEvent::CameraCaptureReceived { .. } => Changes::TIMELINE,
            NodeEvent::ClipboardHistoryChanged => Changes::CLIPBOARD | Changes::TIMELINE,
            NodeEvent::TimelineChanged => Changes::TIMELINE,
            NodeEvent::LocalSendChanged => Changes::LOCALSEND,
            NodeEvent::QueueChanged | NodeEvent::QueueDroppedOnUnpair { .. } => {
                Changes::QUEUE | Changes::TRANSFERS
            }
            // The gallery's own downloads (for its viewer, or the clipboard)
            // aren't files the user keeps.
            NodeEvent::Transfer(transfer)
                if crate::photos::is_private(&transfer.id) || crate::photo_backup::claims(transfer) =>
            {
                self.forget_transfer(&transfer.id)
            }
            NodeEvent::Transfer(transfer) => self.update_transfer(transfer.clone(), Instant::now()),
            // With artwork saved first (see crate::media).
            NodeEvent::MediaChanged { .. } => Changes::NONE,
        }
    }

    pub(super) fn update_device(&mut self, id: &DeviceId, f: impl FnOnce(&mut DeviceView)) -> Changes {
        let Some(device) = self.device_mut(id) else { return Changes::NONE };
        let before = device.clone();
        f(device);
        if *device == before { Changes::NONE } else { Changes::DEVICES }
    }

    fn update_device_metrics(&mut self, id: &DeviceId, f: impl FnOnce(&mut DeviceView)) -> Changes {
        let Some(device) = self.device_mut(id) else { return Changes::NONE };
        let before = device.clone();
        f(device);
        if *device == before { Changes::NONE } else { Changes::DEVICE_METRICS }
    }

    fn apply_pairing(&mut self, event: &PairingEvent) -> Changes {
        let next = match event {
            PairingEvent::SasCode { peer, code } => {
                PairingView::Comparing { peer: *peer, code: code.clone() }
            }
            PairingEvent::Paired(device) => {
                PairingView::Paired { device: device.id, name: device.info.name.clone() }
            }
            PairingEvent::Failed(failure) => {
                // The core reports failures of attempts the UI isn't showing
                // (e.g. a stranger's wrong code while idle); keep idle then.
                if self.pairing == PairingView::Idle {
                    return Changes::NONE;
                }
                PairingView::Failed(failure.clone())
            }
        };
        self.set_pairing(next)
    }
}
