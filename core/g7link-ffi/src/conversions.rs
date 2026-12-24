// SPDX-License-Identifier: MPL-2.0
//! Conversions between core types and the records here.

use g7link_core as core;
use g7link_core::{
    ConnectionPath, LinkState,
    features::{CapabilityMatrix, FeatureState},
};

use crate::device_records::{
    Battery, DeviceInfo, DeviceKind, DiscoveredDevice, Feature, FeatureStatus, Link, LocalSendPeer,
    PairedDevice, PairingFailure, PowerLevel, ScreenCorners, ScreenRect, ScreenShape, Upgrade,
};
use crate::notification_records::{
    LivePoint, LiveSegment, Notification, NotificationAction, NotificationChatMessage,
    NotificationConversation, NotificationLive, TaskNotify,
};
use crate::phone_content_records::SmsAttachment;
use crate::transfer_records::{FileToSend, RecordingMarker, Transfer, TransferDirection, TransferStatus};
use crate::{G7LinkError, Result};

// ---- Conversions ----

impl From<core::DeviceKind> for DeviceKind {
    fn from(kind: core::DeviceKind) -> Self {
        match kind {
            core::DeviceKind::Phone => DeviceKind::Phone,
            core::DeviceKind::Tablet => DeviceKind::Tablet,
            core::DeviceKind::Desktop => DeviceKind::Desktop,
            core::DeviceKind::Laptop => DeviceKind::Laptop,
            core::DeviceKind::Unknown => DeviceKind::Unknown,
        }
    }
}

impl From<DeviceKind> for core::DeviceKind {
    fn from(kind: DeviceKind) -> Self {
        match kind {
            DeviceKind::Phone => core::DeviceKind::Phone,
            DeviceKind::Tablet => core::DeviceKind::Tablet,
            DeviceKind::Desktop => core::DeviceKind::Desktop,
            DeviceKind::Laptop => core::DeviceKind::Laptop,
            DeviceKind::Unknown => core::DeviceKind::Unknown,
        }
    }
}

impl From<core::ScreenRect> for ScreenRect {
    fn from(r: core::ScreenRect) -> Self {
        ScreenRect { x: r.x, y: r.y, w: r.w, h: r.h }
    }
}

impl From<ScreenRect> for core::ScreenRect {
    fn from(r: ScreenRect) -> Self {
        core::ScreenRect { x: r.x, y: r.y, w: r.w, h: r.h }
    }
}

impl From<core::ScreenCorners> for ScreenCorners {
    fn from(c: core::ScreenCorners) -> Self {
        ScreenCorners { tl: c.tl, tr: c.tr, br: c.br, bl: c.bl }
    }
}

impl From<ScreenCorners> for core::ScreenCorners {
    fn from(c: ScreenCorners) -> Self {
        core::ScreenCorners { tl: c.tl, tr: c.tr, br: c.br, bl: c.bl }
    }
}

impl From<core::ScreenShape> for ScreenShape {
    fn from(s: core::ScreenShape) -> Self {
        ScreenShape {
            v: s.v,
            aspect: s.aspect,
            corners: s.corners.map(Into::into),
            cutouts: s.cutouts.into_iter().map(Into::into).collect(),
            cutout_path: s.cutout_path,
        }
    }
}

impl From<ScreenShape> for core::ScreenShape {
    fn from(s: ScreenShape) -> Self {
        core::ScreenShape {
            v: s.v,
            aspect: s.aspect,
            corners: s.corners.map(Into::into),
            cutouts: s.cutouts.into_iter().map(Into::into).collect(),
            cutout_path: s.cutout_path,
        }
    }
}

impl From<core::DeviceInfo> for DeviceInfo {
    fn from(i: core::DeviceInfo) -> Self {
        DeviceInfo {
            name: i.name,
            kind: i.kind.into(),
            os: i.os,
            os_version: i.os_ver,
            model: i.model,
            accent: i.accent,
            screen: i.screen.map(Into::into),
            install_id: i.install_id,
            maker: i.maker,
            distro: i.distro,
        }
    }
}

impl From<DeviceInfo> for core::DeviceInfo {
    fn from(i: DeviceInfo) -> Self {
        core::DeviceInfo {
            name: i.name,
            kind: i.kind.into(),
            os: i.os,
            os_ver: i.os_version,
            model: i.model,
            accent: i.accent,
            screen: i.screen.map(Into::into),
            install_id: i.install_id,
            maker: i.maker,
            distro: i.distro,
        }
        .sanitized()
    }
}

impl From<core::PowerLevel> for PowerLevel {
    fn from(p: core::PowerLevel) -> Self {
        match p.effective() {
            core::PowerLevel::Assist => PowerLevel::Assist,
            core::PowerLevel::Elevated => PowerLevel::Elevated,
            core::PowerLevel::NotApplicable => PowerLevel::NotApplicable,
            core::PowerLevel::Basic | core::PowerLevel::Unknown => PowerLevel::Basic,
        }
    }
}

impl From<PowerLevel> for core::PowerLevel {
    fn from(p: PowerLevel) -> Self {
        match p {
            PowerLevel::Basic => core::PowerLevel::Basic,
            PowerLevel::Assist => core::PowerLevel::Assist,
            PowerLevel::Elevated => core::PowerLevel::Elevated,
            PowerLevel::NotApplicable => core::PowerLevel::NotApplicable,
        }
    }
}

impl From<core::Battery> for Battery {
    fn from(b: core::Battery) -> Self {
        Battery {
            level: b.level,
            charging: b.charging,
            plugged: b.plugged,
            full_in: b.full_in,
            cell_bars: b.cell_bars,
            cell_type: b.cell_type,
            wifi_bars: b.wifi_bars,
        }
    }
}

impl From<Battery> for core::Battery {
    fn from(b: Battery) -> Self {
        core::Battery {
            level: b.level.min(100),
            charging: b.charging,
            plugged: b.plugged,
            full_in: b.full_in,
            cell_bars: b.cell_bars,
            cell_type: b.cell_type,
            wifi_bars: b.wifi_bars,
        }
        .sanitized()
    }
}

impl From<LinkState> for Link {
    fn from(l: LinkState) -> Self {
        match l {
            LinkState::Offline { last_seen } => Link::Offline { last_seen },
            LinkState::Connecting => Link::Connecting,
            LinkState::Online { path, rtt_ms } => Link::Online {
                relayed: path == ConnectionPath::Relay,
                usb: path == ConnectionPath::Usb,
                rtt_ms,
                tailnet: path == ConnectionPath::Tailscale,
            },
        }
    }
}

impl From<core::PairedDevice> for PairedDevice {
    fn from(d: core::PairedDevice) -> Self {
        PairedDevice {
            id: d.id.to_string(),
            info: d.info.into(),
            paired_at: d.paired_at,
            link: d.link.into(),
            can_wake: d.can_wake,
            reconnect: d.reconnect,
        }
    }
}

impl From<core::DiscoveredDevice> for DiscoveredDevice {
    fn from(d: core::DiscoveredDevice) -> Self {
        DiscoveredDevice { id: d.id.to_string(), name: d.name }
    }
}

impl From<core::LocalSendPeer> for LocalSendPeer {
    fn from(p: core::LocalSendPeer) -> Self {
        LocalSendPeer {
            id: p.id.to_string(),
            alias: p.alias,
            device_model: p.device_model,
            device_type: p.device_type,
            fingerprint: p.fingerprint,
            ip: p.ip,
            port: p.port,
            protocol: p.protocol,
        }
    }
}

impl From<core::PairingFailure> for PairingFailure {
    fn from(f: core::PairingFailure) -> Self {
        match f {
            core::PairingFailure::Rejected => PairingFailure::Rejected,
            core::PairingFailure::Declined => PairingFailure::Declined,
            core::PairingFailure::Expired => PairingFailure::Expired,
            core::PairingFailure::Unreachable => PairingFailure::Unreachable,
            core::PairingFailure::Other(message) => PairingFailure::Other { message },
        }
    }
}

impl From<core::LiveSegment> for LiveSegment {
    fn from(s: core::LiveSegment) -> Self {
        LiveSegment { length: s.length, color: s.color }
    }
}

impl From<LiveSegment> for core::LiveSegment {
    fn from(s: LiveSegment) -> Self {
        core::LiveSegment { length: s.length, color: s.color }
    }
}

impl From<core::LivePoint> for LivePoint {
    fn from(p: core::LivePoint) -> Self {
        LivePoint { position: p.position, color: p.color }
    }
}

impl From<LivePoint> for core::LivePoint {
    fn from(p: LivePoint) -> Self {
        core::LivePoint { position: p.position, color: p.color }
    }
}

impl From<core::NotificationLive> for NotificationLive {
    fn from(l: core::NotificationLive) -> Self {
        NotificationLive {
            v: l.v,
            progress: l.progress,
            max: l.max,
            indeterminate: l.indeterminate,
            chip: l.chip,
            segments: l.segments.into_iter().map(Into::into).collect(),
            points: l.points.into_iter().map(Into::into).collect(),
            chronometer: l.chronometer,
            countdown: l.countdown,
        }
    }
}

impl From<NotificationLive> for core::NotificationLive {
    fn from(l: NotificationLive) -> Self {
        core::NotificationLive {
            v: l.v,
            progress: l.progress,
            max: l.max,
            indeterminate: l.indeterminate,
            chip: l.chip,
            segments: l.segments.into_iter().map(Into::into).collect(),
            points: l.points.into_iter().map(Into::into).collect(),
            chronometer: l.chronometer,
            countdown: l.countdown,
        }
    }
}

impl From<core::TaskNotify> for TaskNotify {
    fn from(t: core::TaskNotify) -> Self {
        TaskNotify {
            id: t.id,
            title: t.title,
            active: t.active,
            elapsed_ms: t.elapsed_ms,
            exit_code: t.exit_code,
        }
    }
}

impl From<TaskNotify> for core::TaskNotify {
    fn from(t: TaskNotify) -> Self {
        core::TaskNotify {
            id: t.id,
            title: t.title,
            active: t.active,
            elapsed_ms: t.elapsed_ms,
            exit_code: t.exit_code,
        }
    }
}

impl From<core::NotificationChatMessage> for NotificationChatMessage {
    fn from(m: core::NotificationChatMessage) -> Self {
        NotificationChatMessage {
            sender: m.sender,
            text: m.text,
            time: m.time,
            self_sent: m.self_sent,
            avatar: m.avatar,
        }
    }
}

impl From<NotificationChatMessage> for core::NotificationChatMessage {
    fn from(m: NotificationChatMessage) -> Self {
        core::NotificationChatMessage {
            sender: m.sender,
            text: m.text,
            time: m.time,
            self_sent: m.self_sent,
            avatar: m.avatar,
        }
    }
}

impl From<core::NotificationConversation> for NotificationConversation {
    fn from(c: core::NotificationConversation) -> Self {
        NotificationConversation {
            v: c.v,
            title: c.title,
            group: c.group,
            avatar: c.avatar,
            messages: c.messages.into_iter().map(Into::into).collect(),
            id: c.id,
        }
    }
}

impl From<NotificationConversation> for core::NotificationConversation {
    fn from(c: NotificationConversation) -> Self {
        core::NotificationConversation {
            v: c.v,
            id: c.id,
            title: c.title,
            group: c.group,
            avatar: c.avatar,
            messages: c.messages.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<core::SmsAttachment> for SmsAttachment {
    fn from(a: core::SmsAttachment) -> Self {
        SmsAttachment { mime: a.mime, data: a.data }
    }
}

impl From<SmsAttachment> for core::SmsAttachment {
    fn from(a: SmsAttachment) -> Self {
        core::SmsAttachment { mime: a.mime, data: a.data }
    }
}

impl From<core::Notification> for Notification {
    fn from(n: core::Notification) -> Self {
        Notification {
            key: n.key,
            app: n.app,
            app_name: n.app_name,
            title: n.title,
            text: n.text,
            sub: n.sub,
            when: n.when,
            actions: n
                .actions
                .into_iter()
                .map(|a| NotificationAction { id: a.id, title: a.title, reply: a.reply })
                .collect(),
            silent: n.silent,
            ongoing: n.ongoing,
            icon: n.icon,
            image: n.image,
            live: n.live.map(Into::into),
            conversation: n.conversation.map(Into::into),
        }
    }
}

impl From<Notification> for core::Notification {
    fn from(n: Notification) -> Self {
        core::Notification {
            key: n.key,
            app: n.app,
            app_name: n.app_name,
            title: n.title,
            text: n.text,
            sub: n.sub,
            when: n.when,
            actions: n
                .actions
                .into_iter()
                .map(|a| core::NotificationAction { id: a.id, title: a.title, reply: a.reply })
                .collect(),
            silent: n.silent,
            ongoing: n.ongoing,
            icon: n.icon,
            image: n.image,
            live: n.live.map(Into::into),
            conversation: n.conversation.map(Into::into),
        }
    }
}

impl From<core::RecordingMarker> for RecordingMarker {
    fn from(m: core::RecordingMarker) -> Self {
        RecordingMarker { at_ms: m.at_ms, label: m.label }
    }
}

impl From<RecordingMarker> for core::RecordingMarker {
    fn from(m: RecordingMarker) -> Self {
        core::RecordingMarker { at_ms: m.at_ms, label: m.label }
    }
}

impl From<core::Transfer> for Transfer {
    fn from(t: core::Transfer) -> Self {
        Transfer {
            id: t.id,
            device_id: t.device.to_string(),
            direction: match t.direction {
                core::Direction::Outgoing => TransferDirection::Outgoing,
                core::Direction::Incoming => TransferDirection::Incoming,
            },
            names: t.names,
            files: u32::try_from(t.files).unwrap_or(u32::MAX),
            total: t.total,
            done: t.done,
            status: match t.state {
                core::TransferState::Requested => TransferStatus::Requested,
                core::TransferState::Waiting => TransferStatus::Waiting,
                core::TransferState::Running => TransferStatus::Running,
                core::TransferState::Paused => TransferStatus::Paused,
                core::TransferState::Done { saved } => TransferStatus::Done {
                    saved: saved.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                },
                core::TransferState::Failed(failure) => TransferStatus::Failed {
                    reason: match failure {
                        core::TransferFailure::Denied => "denied",
                        core::TransferFailure::Unreachable => "unreachable",
                        core::TransferFailure::NoSpace => "noSpace",
                        core::TransferFailure::Interrupted => "interrupted",
                        core::TransferFailure::Integrity => "integrity",
                        core::TransferFailure::Other(_) => "other",
                    }
                    .into(),
                },
                core::TransferState::Cancelled => TransferStatus::Cancelled,
            },
            recording: t.recording,
            markers: t.markers.into_iter().map(Into::into).collect(),
            open_on_arrival: t.open_on_arrival,
        }
    }
}

pub(crate) fn file_to_send(file: FileToSend) -> Result<core::OutgoingFile> {
    Ok(match file {
        FileToSend::Path { name, path, folder } => {
            core::OutgoingFile { name, folder, source: core::FileSource::Path(path.into()) }
        }
        FileToSend::Fd { name, fd, folder } => {
            use std::os::fd::FromRawFd;
            if fd < 0 {
                return Err(G7LinkError::Internal { reason: "invalid file descriptor".into() });
            }
            // SAFETY: the caller hands over an open descriptor it no longer
            // uses (documented on `FileToSend::Fd`); the File closes it.
            #[allow(unsafe_code)]
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            core::OutgoingFile { name, folder, source: core::FileSource::File(file) }
        }
    })
}

/// Converts every item first so all valid descriptors are owned by `File` (and
/// closed on drop) even when one item or a later check fails.
pub(crate) fn files_to_send(files: Vec<FileToSend>) -> Result<Vec<core::OutgoingFile>> {
    let mut out = Vec::with_capacity(files.len());
    let mut first_err: Option<G7LinkError> = None;
    for f in files {
        match file_to_send(f) {
            Ok(outgoing) => out.push(outgoing),
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(out)
}

fn upgrade(u: core::features::Upgrade) -> Upgrade {
    let (action, target) = u.action.describe();
    Upgrade { action: action.into(), target, minutes: u.effort.minutes() }
}

impl From<FeatureState> for FeatureStatus {
    fn from(state: FeatureState) -> Self {
        match state {
            FeatureState::Available => FeatureStatus::Available,
            FeatureState::Partial { limit, upgrade: u } => {
                FeatureStatus::Partial { limit: limit.into(), upgrade: u.map(upgrade) }
            }
            FeatureState::Locked { upgrade: u } => FeatureStatus::Locked { upgrade: upgrade(u) },
            FeatureState::Unsupported { reason } => FeatureStatus::Unsupported { reason: reason.describe() },
        }
    }
}

pub(crate) fn features(matrix: &CapabilityMatrix) -> Vec<Feature> {
    matrix.features.iter().map(|(id, state)| Feature { id: (*id).into(), status: (*state).into() }).collect()
}
