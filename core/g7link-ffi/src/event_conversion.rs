// SPDX-License-Identifier: MPL-2.0
//! Core events as [`Event`]s.

use g7link_core as core;
use g7link_core::{NodeEvent, PairingEvent};

use crate::agent_catalog_records::AgentCatalog;
use crate::agent_enums::{AgentAskOutcome, AgentOutcome};
use crate::agent_session_records::AgentSession;
use crate::agent_thread_records::{AgentAsk, AgentItem, AgentThread};
use crate::conversions::features;
use crate::event::Event;
use crate::mirror_records::PcMirrorNoticeKind;
use crate::{AgentGitStrip, AgentJob, AgentPane, AgentQuestionOutcome, AgentScriptRun};

/// The `Event` for an `agent.event`, if its wire strings are known.
fn agent_event(id: String, e: core::AgentEvent) -> Option<Event> {
    use core::agent::event;
    Some(match e.kind.as_str() {
        event::STATE => Event::AgentThreadChanged { id, thread: AgentThread::from_core(e.state?)? },
        event::REMOVED => Event::AgentThreadRemoved { id, thread: e.thread },
        event::DELTA => Event::AgentDelta {
            id,
            thread: e.thread,
            item_id: e.item_id?,
            seq: e.seq?,
            offset: e.offset?,
            text: e.text?,
        },
        event::ITEM => Event::AgentItemChanged { id, thread: e.thread, item: AgentItem::from_core(e.item?)? },
        event::DONE => Event::AgentDone {
            id,
            thread: AgentThread::from_core(e.state?)?,
            outcome: AgentOutcome::from_wire(e.outcome.as_deref()?)?,
            summary: e.summary.unwrap_or_default(),
        },
        _ => return None,
    })
}

impl Event {
    pub(crate) fn from_node(event: NodeEvent) -> Option<Self> {
        Some(match event {
            NodeEvent::DeviceAdded(device) => Event::DeviceAdded { device: device.into() },
            NodeEvent::DeviceRemoved(id) => Event::DeviceRemoved { id: id.to_string() },
            NodeEvent::LinkChanged { device, link } => {
                Event::LinkChanged { id: device.to_string(), link: link.into() }
            }
            NodeEvent::PeerInfoChanged { device, info } => {
                Event::PeerInfoChanged { id: device.to_string(), info: info.into() }
            }
            NodeEvent::PeerPowerChanged { device, power } => {
                Event::PeerPowerChanged { id: device.to_string(), power: power.into() }
            }
            NodeEvent::UpdateHint { device, channel, version } => {
                Event::UpdateHint { id: device.to_string(), channel, version }
            }
            NodeEvent::PeerNeedsUpdate { device } => Event::PeerNeedsUpdate { id: device.to_string() },
            NodeEvent::Battery { device, battery } => {
                Event::Battery { id: device.to_string(), battery: battery.into() }
            }
            NodeEvent::Ring { device, on } => Event::Ring { id: device.to_string(), on },
            NodeEvent::RemoteRing { device, on } => Event::RemoteRing { id: device.to_string(), on },
            NodeEvent::PcTextFocus { device, editable } => {
                Event::PcTextFocus { id: device.to_string(), editable }
            }
            NodeEvent::PcTextState { device, state } => {
                Event::PcTextState { id: device.to_string(), state: state.into() }
            }
            NodeEvent::ElevatedRetry { device } => Event::ElevatedRetry { id: device.to_string() },
            NodeEvent::PcClip { device, kind, preview } => {
                Event::PcClip { id: device.to_string(), kind: kind.into(), preview }
            }
            NodeEvent::Discovered(device) => Event::Discovered { device: device.into() },
            NodeEvent::DiscoveryExpired(id) => Event::DiscoveryExpired { id: id.to_string() },
            NodeEvent::Pairing(PairingEvent::SasCode { peer, code }) => {
                Event::PairingCode { peer: peer.to_string(), code }
            }
            NodeEvent::Pairing(PairingEvent::Paired(device)) => Event::Paired { device: device.into() },
            NodeEvent::Pairing(PairingEvent::Failed(failure)) => {
                Event::PairingFailed { failure: failure.into() }
            }
            NodeEvent::Capabilities(matrix) => {
                Event::Capabilities { id: matrix.device.to_string(), features: features(&matrix) }
            }
            NodeEvent::NotificationsReset { device, items } => Event::NotificationsReset {
                id: device.to_string(),
                items: items.into_iter().map(Into::into).collect(),
            },
            NodeEvent::NotificationPosted { device, notification } => {
                Event::NotificationPosted { id: device.to_string(), notification: notification.into() }
            }
            NodeEvent::NotificationRemoved { device, key } => {
                Event::NotificationRemoved { id: device.to_string(), key }
            }
            NodeEvent::ClipboardReceived { device } => Event::ClipboardReceived { id: device.to_string() },
            NodeEvent::ClipboardHistoryChanged => Event::ClipboardHistoryChanged,
            NodeEvent::Transfer(t) => Event::Transfer { transfer: t.into() },
            NodeEvent::MediaChanged { device, players } => Event::MediaChanged {
                id: device.to_string(),
                players: players.into_iter().map(Into::into).collect(),
            },
            NodeEvent::PhotoAdded { device, photo } => {
                Event::PhotoAdded { id: device.to_string(), photo_id: photo.id }
            }
            NodeEvent::Call { device, call } => {
                Event::CallChanged { id: device.to_string(), call_id: call.id }
            }
            NodeEvent::CallLogChanged { device } => Event::CallLogChanged { id: device.to_string() },
            NodeEvent::ContactsChanged { device } => Event::ContactsChanged { id: device.to_string() },
            NodeEvent::SmsChanged { device, thread } => Event::SmsChanged { id: device.to_string(), thread },
            NodeEvent::PhotosChanged { device } => Event::PhotosChanged { id: device.to_string() },
            NodeEvent::Mirroring { device, session, on } => {
                Event::Mirroring { id: device.to_string(), session, on }
            }
            NodeEvent::Webcam { device, on } => Event::Webcam { id: device.to_string(), on },
            NodeEvent::CameraCaptureRequested { .. }
            | NodeEvent::CameraCaptureReceived { .. }
            | NodeEvent::CameraCaptureCancelled { .. }
            | NodeEvent::PcMirrorRequested { .. }
            // A phone's microphone arrives on PCs only.
            | NodeEvent::Mic { .. } => return None,
            // What a PC says about sharing its screen; the rest is for PCs.
            NodeEvent::MirrorNotice { device, session, code } => Event::PcMirrorNotice {
                id: device.to_string(),
                notice: PcMirrorNoticeKind::from_code(session, &code)?,
            },
            NodeEvent::RemoteInputRequested { device } => {
                Event::RemoteInputRequested { id: device.to_string() }
            }
            NodeEvent::PcCapturePrompt { device } => Event::PcCapturePrompt { id: device.to_string() },
            NodeEvent::AgentFolderPrompt { device, place } => {
                Event::AgentFolderPrompt { id: device.to_string(), place }
            }
            NodeEvent::PcCaptureRecordEnded { device, file } => Event::PcCaptureRecordEnded {
                id: device.to_string(),
                transfer: file.as_ref().map(|f| f.transfer.clone()),
                name: file.map(|f| f.name),
            },
            NodeEvent::PhoneToggles { device, toggles } => {
                Event::PhoneToggles { id: device.to_string(), toggles: toggles.into() }
            }
            NodeEvent::WakeInfoChanged { device, can_wake } => {
                Event::WakeInfoChanged { id: device.to_string(), can_wake }
            }
            NodeEvent::WhyOffline { device, why } => {
                Event::WhyOffline { id: device.to_string(), why: why.map(Into::into) }
            }
            NodeEvent::ReconnectChanged { device, on } => {
                Event::ReconnectChanged { id: device.to_string(), on }
            }
            NodeEvent::DeviceToggleChanged { device, toggle, on } => {
                Event::DeviceToggleChanged { id: device.to_string(), toggle, on }
            }
            NodeEvent::DeckLayout { device, layout } => {
                Event::DeckLayout { id: device.to_string(), layout: layout.into() }
            }
            NodeEvent::DeckState { device, state } => {
                Event::DeckState { id: device.to_string(), state: state.into() }
            }
            NodeEvent::StorageRequested { device } => Event::StorageRequested { id: device.to_string() },
            NodeEvent::StorageChanged { device, path } => {
                Event::StorageChanged { id: device.to_string(), path }
            }
            NodeEvent::TimelineChanged => Event::TimelineChanged,
            NodeEvent::LocalSendChanged => Event::LocalSendChanged,
            NodeEvent::QueueChanged => Event::QueueChanged,
            NodeEvent::QueueDroppedOnUnpair { peer, peer_name, dropped_count } => {
                Event::QueueDroppedOnUnpair {
                    device_id: peer.to_string(),
                    device_name: peer_name,
                    dropped_count,
                }
            }
            NodeEvent::PcAudioFrame { device, sample_rate, channels, seq, ts_ms, pcm } => {
                Event::PcAudioFrame { device: device.to_string(), sample_rate, channels, seq, ts_ms, pcm }
            }
            NodeEvent::BleKeysChanged => Event::BleKeysChanged,
            NodeEvent::BleOutbound { endpoint } => Event::BleOutbound { endpoint },
            NodeEvent::BleLinkChanged { device, up } => Event::BleLinkChanged { id: device.to_string(), up },
            NodeEvent::RemoteRouteChanged { device, state } => {
                Event::RemoteRouteChanged { id: device.to_string(), state: state.into() }
            }
            NodeEvent::AgentCatalog { device, catalog, can_say_why, can_control } => Event::AgentCatalog {
                id: device.to_string(),
                catalog: catalog.map(|c| AgentCatalog::from_core(c, can_say_why, can_control)),
            },
            NodeEvent::AgentQuestion { device, question } => {
                Event::AgentQuestion { id: device.to_string(), question: question.into() }
            }
            NodeEvent::AgentQuestioned { device, token, thread, outcome, by_name } => Event::AgentQuestioned {
                id: device.to_string(),
                token,
                thread,
                outcome: AgentQuestionOutcome::from_wire(&outcome)?,
                by_name,
            },
            NodeEvent::AgentDraft { device, key, rev } => {
                Event::AgentDraftChanged { id: device.to_string(), key, rev }
            }
            NodeEvent::AgentEvent { device, event } => return agent_event(device.to_string(), *event),
            NodeEvent::AgentAsk { device, ask } => {
                Event::AgentAsk { id: device.to_string(), ask: AgentAsk::from_core(ask)? }
            }
            NodeEvent::AgentAsked { device, token, thread, outcome, by_name, message } => Event::AgentAsked {
                id: device.to_string(),
                token,
                thread,
                outcome: AgentAskOutcome::from_wire(&outcome)?,
                by_name,
                message,
            },
            NodeEvent::AgentSession { device, session: Some(session), .. } => Event::AgentSessionChanged {
                id: device.to_string(),
                session: AgentSession::from_core(session)?,
            },
            NodeEvent::AgentSession { device, session: None, removed } => {
                Event::AgentSessionRemoved { id: device.to_string(), session: removed? }
            }
            NodeEvent::AgentSessionItem { device, session, item } => {
                Event::AgentSessionItem { id: device.to_string(), session, item: AgentItem::from_core(item)? }
            }
            NodeEvent::AgentTurn { device, thread, turn } => {
                Event::AgentTurn { id: device.to_string(), thread, turn: turn.into() }
            }
            NodeEvent::AgentCut { device, cut } => Event::AgentCut {
                id: device.to_string(),
                thread: cut.thread,
                from_seq: cut.from_seq,
                to_seq: cut.to_seq,
                restored: cut.restored,
            },
            NodeEvent::AgentImport { device, progress } => {
                Event::AgentImport { id: device.to_string(), progress: progress.into() }
            }
            NodeEvent::AgentOutbox { device, held } => {
                Event::AgentOutbox { id: device.to_string(), held: held.into_iter().map(Into::into).collect() }
            }
            NodeEvent::AgentPresence { device, presence } => {
                Event::AgentPresence { id: device.to_string(), presence: presence.into() }
            }
            NodeEvent::AgentGit { device, change } => {
                let strip = AgentGitStrip::from(change.clone());
                Event::AgentGit {
                    id: device.to_string(),
                    thread: change.thread,
                    branch: strip.branch,
                    detached: strip.detached,
                    changed: strip.changed,
                    ahead: strip.ahead,
                    behind: strip.behind,
                    pr: strip.pr,
                }
            }
            NodeEvent::AgentGitJob { device, job } => {
                Event::AgentGitJob { id: device.to_string(), job: AgentJob::from_core(job)? }
            }
            NodeEvent::AgentHandoff { device, handoff } => Event::AgentHandoff {
                id: device.to_string(),
                thread: handoff.thread,
                seq: handoff.seq,
                offer: handoff.offer,
                expires_ms: handoff.expires_ms,
            },
            NodeEvent::AgentBeside { device, thread, pane } => {
                Event::AgentBeside { id: device.to_string(), thread, pane: AgentPane::from_wire(&pane)? }
            }
            NodeEvent::AgentScriptRun { device, run } => {
                Event::AgentScriptRun { id: device.to_string(), run: AgentScriptRun::from_core(run)? }
            }
            // Shown on PCs only.
            NodeEvent::AgentsRequested { .. }
            | NodeEvent::AgentSessionsRequested { .. }
            | NodeEvent::AgentReplyRequested { .. }
            | NodeEvent::AgentViewing { .. }
            | NodeEvent::ElevatedAdbChanged { .. } => return None,
            // Asked for by PCs only, and codes go to PCs.
            NodeEvent::BleWanted { .. }
            | NodeEvent::OneTimeCode { .. }
            | NodeEvent::TextWatch { .. }
            | NodeEvent::BleLinkRequested { .. }
            | NodeEvent::BleHoldChanged { .. } => return None,
        })
    }
}
