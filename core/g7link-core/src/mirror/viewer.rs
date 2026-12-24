// SPDX-License-Identifier: MPL-2.0
//! The side that shows the screen: asking for it, steering it, and taking the
//! streams that come.

use std::sync::Arc;

use g7link_protocol::{
    DeviceId, Envelope, ErrorCode, PacketKind, ProtocolError,
    messages::{
        MirrorAct, MirrorActed, MirrorAudioConfig, MirrorConfig, MirrorInput, MirrorPower, MirrorResize,
        MirrorSession, MirrorSound, MirrorStart, PhoneApp, PhoneApps, mirror, types,
    },
    read_video_packet, read_video_packet_max,
};
use iroh::endpoint::{RecvStream, SendStream, VarInt};

use super::{
    AUDIO_PRIORITY, PC_MIRROR_TOGGLE, TOGGLE, agent_apps_allowed, clock::follow_clock, is_local_desktop,
    stream::peer_reports,
};
use crate::{Error, Result, events::NodeEvent, node::Shared, session::Session};

/// `mirror.act` is answered once the app has settled, or had time to open.
const ACT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(25);

/// Aborts its task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) async fn start(shared: &Shared, session: &Session, options: MirrorStart) -> Result<()> {
    let allowed = if is_local_desktop(shared) {
        shared.toggle_on(&session.peer, TOGGLE)
    } else {
        shared.store.toggle(&session.peer, PC_MIRROR_TOGGLE)?.unwrap_or(true)
    };
    if !allowed {
        return Err(Error::Denied);
    }
    if !options.is_valid() {
        // Refused here, before anything reaches the phone: say which options.
        tracing::warn!(
            session = options.session,
            app = options.app.is_some(),
            watch = options.watch.is_some(),
            stay_awake = options.stay_awake,
            screen_off = options.screen_off,
            sound_only = options.sound_only,
            apps_only = options.apps_only,
            "not asking the phone: invalid mirroring options"
        );
        return Err(Error::Protocol("invalid mirroring options".into()));
    }
    let env = Envelope::new(types::MIRROR_START, &options)?;
    match session.request(env, crate::session::REQUEST_TIMEOUT).await?.expect(types::OK) {
        Ok(()) => Ok(()),
        // The phone is locked: it opens nothing without a tap until it's unlocked.
        Err(ProtocolError::Remote { code: ErrorCode::Denied, msg }) if msg == mirror::NOTICE_LOCKED => {
            Err(Error::Declined)
        }
        Err(e) => Err(e.into()),
    }
}

pub(crate) async fn stop(session: &Session, mirroring: u32) -> Result<()> {
    let env = Envelope::new(types::MIRROR_STOP, &MirrorSession { session: mirroring })?;
    session.request(env, crate::session::REQUEST_TIMEOUT).await?.expect(types::OK)?;
    Ok(())
}

/// Mouse and keyboard on a phone's mirrored screen or app window (not
/// answered: input is only worth it right away).
pub(crate) async fn input(
    shared: &Shared,
    session: &Session,
    mirroring: u32,
    input: MirrorInput,
) -> Result<()> {
    let allowed = if is_local_desktop(shared) {
        shared.toggle_on(&session.peer, TOGGLE)
    } else {
        // Whether this phone may control the PC is the PC's to say: it refuses,
        // and asks its user, when `remote_input` is off there.
        shared.store.toggle(&session.peer, PC_MIRROR_TOGGLE)?.unwrap_or(true)
    };
    if !allowed {
        return Err(Error::Denied);
    }
    if !input.is_valid() {
        return Err(Error::Protocol("invalid input".into()));
    }
    session.send(input_envelope(&input, mirroring)?).await
}

fn input_envelope(input: &MirrorInput, mirroring: u32) -> Result<Envelope> {
    Ok(g7link_protocol::messages::mirror_input_envelope(input, mirroring)?)
}

pub(crate) async fn request_keyframe(session: &Session, mirroring: u32) {
    if let Ok(env) = Envelope::new(types::MIRROR_KEYFRAME, &MirrorSession { session: mirroring }) {
        let _ = session.send(env).await;
    }
}

/// Resize an app window's display (`mirroring` != 0) on a phone.
pub(crate) async fn resize(
    shared: &Shared,
    session: &Session,
    mirroring: u32,
    width: u32,
    height: u32,
) -> Result<()> {
    if !shared.toggle_on(&session.peer, TOGGLE) {
        return Err(Error::Denied);
    }
    let msg = MirrorResize { session: mirroring, width, height };
    if !msg.is_valid() {
        return Err(Error::Protocol("invalid resize".into()));
    }
    session.send(Envelope::new(types::MIRROR_RESIZE, &msg)?).await
}

/// Update `stay_awake` and `screen_off` on a phone while mirroring its screen (`session == 0`).
pub(crate) async fn power(
    shared: &Shared,
    session: &Session,
    stay_awake: bool,
    screen_off: bool,
) -> Result<()> {
    if !shared.toggle_on(&session.peer, TOGGLE) {
        return Err(Error::Denied);
    }
    let msg = MirrorPower { stay_awake, screen_off };
    session.send(Envelope::new(types::MIRROR_POWER, &msg)?).await
}

/// Sends the phone's sound here, or leaves it on the phone (not answered).
pub(crate) async fn sound(shared: &Shared, session: &Session, on: bool) -> Result<()> {
    if !shared.toggle_on(&session.peer, TOGGLE) {
        return Err(Error::Denied);
    }
    session.send(Envelope::new(types::MIRROR_SOUND, &MirrorSound { on })?).await
}

/// The apps a phone can open in windows of their own, by name.
pub(crate) async fn apps(shared: &Shared, session: &Session) -> Result<Vec<PhoneApp>> {
    if !shared.toggle_on(&session.peer, TOGGLE) {
        return Err(Error::Denied);
    }
    let env = Envelope::empty(types::MIRROR_APPS);
    let PhoneApps { mut apps } = session.request_paged(env, crate::session::REQUEST_TIMEOUT).await?;
    apps.retain(|a| g7link_protocol::messages::is_package_name(&a.pkg));
    apps.truncate(mirror::MAX_APPS);
    for app in &mut apps {
        app.label = app.label.chars().take(100).collect();
        if app.icon.as_ref().is_some_and(|i| i.len() > mirror::MAX_ICON_BYTES) {
            app.icon = None;
        }
    }
    apps.sort_by_cached_key(|a| a.label.to_lowercase());
    Ok(apps)
}

/// An agent uses an app its user is building on the phone (`mirror.act`).
pub(crate) async fn act(shared: &Shared, session: &Session, act: MirrorAct) -> Result<MirrorActed> {
    if !agent_apps_allowed(shared, &session.peer) {
        return Err(Error::Denied);
    }
    if !act.is_valid() {
        return Err(Error::Protocol("invalid mirror.act".into()));
    }
    let env = Envelope::new(types::MIRROR_ACT, &act)?;
    let answer = session.request(env, ACT_TIMEOUT).await?;
    answer.expect(types::OK)?;
    let acted: MirrorActed = answer.body()?;
    Ok(acted.bounded())
}

/// A phone opened a video stream (its header already read). Its first
/// packet says which mirroring it is.
pub(crate) async fn receive(shared: Arc<Shared>, peer: DeviceId, mut send: SendStream, mut recv: RecvStream) {
    let refuse = |mut send: SendStream, mut recv: RecvStream| {
        let _ = send.reset(VarInt::from_u32(mirror::STOPPED));
        let _ = recv.stop(VarInt::from_u32(mirror::STOPPED));
    };
    let shows = shared.we_offer(mirror::VIEW);
    let toggle_on = || {
        if is_local_desktop(&shared) {
            shared.toggle_on(&peer, TOGGLE)
        } else {
            shared.store.toggle(&peer, PC_MIRROR_TOGGLE).ok().flatten().unwrap_or(true)
        }
    };
    if !shows || !toggle_on() {
        return refuse(send, recv);
    }
    let first = match read_video_packet(&mut recv).await {
        Ok(Some(p)) if p.kind == PacketKind::Config => {
            let config = MirrorConfig::from_cbor(&p.data).ok().filter(|c| c.is_valid());
            if config.is_none() {
                tracing::warn!("a phone sent a video format this PC can't show");
            }
            config
        }
        Ok(Some(_)) => {
            tracing::warn!("a phone's video stream started without its format");
            None
        }
        Ok(None) | Err(_) => {
            tracing::warn!("a phone's video stream ended before its first frame");
            None
        }
    };
    let Some(config) = first else {
        return refuse(send, recv);
    };
    let mirroring = config.session;
    // Turned off, or unpaired, while the format was on its way: it doesn't start.
    let allowed = || shared.session(&peer).is_some() && toggle_on();
    if !allowed() {
        return refuse(send, recv);
    }
    let Some(sink) = shared.platform.mirror_sink(&peer, mirroring) else {
        return refuse(send, recv);
    };
    // Ready to be stopped before anyone hears it's showing: a stop sent the
    // moment it appears must not be lost.
    let stopped = shared.new_mirror_stop(&peer, mirroring, mirror::OP_VIDEO);
    // Turned off since: no one could stop it, so it stops itself.
    if !allowed() {
        stopped.notify_one();
    }
    let started_at = std::time::Instant::now();
    let title = if mirroring == mirror::SCREEN {
        "Screen mirroring".to_owned()
    } else {
        format!("App window #{mirroring}")
    };
    let tl_row = shared.record_timeline(crate::timeline::NewTimelineEntry {
        kind: crate::TimelineKind::Session,
        device_id: peer,
        device_name: shared.peer_name(&peer),
        incoming: true,
        timestamp: crate::now_unix(),
        title,
        detail: format!("{}×{}", config.width, config.height),
        target: "mirror".into(),
        size_bytes: 0,
        duration_secs: 0,
        ref_id: None,
    });
    shared.emit(NodeEvent::Mirroring { device: peer, session: mirroring, on: true });
    sink.config(config);
    // A phone showing a PC's screen times the PC's clock, which its packets
    // are stamped with, for as long as the stream lasts.
    let _clock = (mirroring == mirror::SCREEN && !is_local_desktop(&shared))
        .then(|| AbortOnDrop(tokio::spawn(follow_clock(Arc::downgrade(&shared), peer, sink.clone()))));
    // Reports what arrived, for a sender that uses it (`Pacer`). They go ahead
    // of anything else this side is sending, or they'd measure that instead.
    let reports = peer_reports(&shared, &peer);
    let _ = send.set_priority(AUDIO_PRIORITY);
    if reports {
        let _ = send.write_all(&[1]).await;
    }
    loop {
        let packet = tokio::select! {
            _ = stopped.notified() => break,
            packet = read_video_packet(&mut recv) => packet,
        };
        match packet {
            Ok(Some(p)) if p.kind == PacketKind::Config => match MirrorConfig::from_cbor(&p.data) {
                Ok(config) if config.is_valid() && config.session == mirroring => sink.config(config),
                _ => {
                    tracing::warn!("a phone sent a video format this PC can't show");
                    break;
                }
            },
            Ok(Some(p)) => sink.packet(p.kind == PacketKind::Keyframe, p.time_us, p.data),
            Ok(None) => break,
            Err(e) => {
                tracing::debug!(error = %e, "mirroring stream ended");
                break;
            }
        }
        if reports && send.write_all(&[1]).await.is_err() {
            break;
        }
    }
    let _ = recv.stop(VarInt::from_u32(mirror::STOPPED));
    let _ = send.finish();
    if let Some(row_id) = tl_row {
        shared.finish_timeline_session(row_id, started_at.elapsed().as_secs().max(1));
    }
    if shared.clear_mirror_stop(&peer, mirroring, mirror::OP_VIDEO, &stopped) {
        sink.ended();
        shared.emit(NodeEvent::Mirroring { device: peer, session: mirroring, on: false });
    }
}

/// A phone opened a sound stream (its header already read).
pub(crate) async fn receive_audio(
    shared: Arc<Shared>,
    peer: DeviceId,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    // Sound comes with the screen, or on its own (`MirrorStart::sound_only`);
    // the app gives a sink for either.
    let listens = shared.we_offer(mirror::LISTEN);
    let allowed = if is_local_desktop(&shared) {
        shared.toggle_on(&peer, TOGGLE)
    } else {
        shared.store.toggle(&peer, PC_MIRROR_TOGGLE).ok().flatten().unwrap_or(true)
    };
    let sink = (listens && allowed).then(|| shared.platform.mirror_sink(&peer, mirror::SCREEN)).flatten();
    let Some(sink) = sink else {
        let _ = send.reset(VarInt::from_u32(mirror::STOPPED));
        let _ = recv.stop(VarInt::from_u32(mirror::STOPPED));
        return;
    };
    let stopped = shared.new_mirror_stop(&peer, mirror::SCREEN, mirror::OP_AUDIO);
    loop {
        let packet = tokio::select! {
            _ = stopped.notified() => break,
            packet = read_video_packet_max(&mut recv, mirror::MAX_SOUND_PACKET) => packet,
        };
        match packet {
            Ok(Some(p)) if p.kind == PacketKind::Config => match MirrorAudioConfig::from_cbor(&p.data) {
                Ok(config) if config.is_valid() => sink.audio_config(config),
                _ => {
                    tracing::warn!("a phone sent a sound format this PC can't play");
                    break;
                }
            },
            Ok(Some(p)) => sink.audio(p.time_us, p.data),
            Ok(None) => break,
            Err(e) => {
                tracing::debug!(error = %e, "mirrored sound ended");
                break;
            }
        }
    }
    let _ = recv.stop(VarInt::from_u32(mirror::STOPPED));
    let _ = send.finish();
    if shared.clear_mirror_stop(&peer, mirror::SCREEN, mirror::OP_AUDIO, &stopped) {
        sink.audio_ended();
    }
}
