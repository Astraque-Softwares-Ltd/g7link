// SPDX-License-Identifier: MPL-2.0
//! The `mirror.*` messages that arrive: asking for the screen or an app, input,
//! power.

use std::sync::Arc;

use g7link_protocol::{
    Envelope, ErrorCode,
    messages::{
        AppActError, MirrorAct, MirrorActed, MirrorClock, MirrorInput, MirrorNotice, MirrorPower,
        MirrorResize, MirrorSession, MirrorSound, MirrorSoundStats, MirrorStart, PhoneApp, PhoneApps, mirror,
        types,
    },
};

use super::{TOGGLE, agent_apps_allowed, clock::monotonic_us, is_local_desktop, pc_mirror_allowed};
use crate::{Error, Result, dispatch::Responder, events::NodeEvent, node::Shared, session::Session};

/// Tells the PC something about its mirroring (`mirror.notice`), by `code`.
pub(crate) async fn notice(session: &Session, mirroring: u32, code: &str) -> Result<()> {
    let body = MirrorNotice { session: mirroring, code: code.to_owned() };
    if !body.is_valid() {
        return Err(Error::Protocol("invalid mirror notice".into()));
    }
    session.send(Envelope::new(types::MIRROR_NOTICE, &body)?).await
}

/// Handles `mirror.*` on a session. Returns false for other types.
pub(crate) async fn handle(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    env: &Envelope,
    rsp: &Responder<'_>,
) -> Result<bool> {
    let peer = session.peer;
    let platform = shared.platform.clone();
    match env.t.as_str() {
        types::MIRROR_START => {
            let options: MirrorStart = env.body()?;
            let desktop = is_local_desktop(shared);
            let needs = if options.sound_only {
                mirror::SOUND
            } else if options.app.is_some() {
                mirror::VIRTUAL_DISPLAY
            } else if desktop && options.watch.is_some() {
                g7link_protocol::messages::media_watch::STREAM
            } else {
                mirror::CAPTURE
            };
            let allowed = match &options.watch {
                // Play on phone: only what this PC offered that phone.
                Some(player) if desktop => crate::media::watch_allowed(shared, &peer, player),
                Some(_) => false,
                // Sound on its own is the phone's (a PC shares its screen).
                None if desktop && options.sound_only => false,
                None if desktop => pc_mirror_allowed(shared, &peer),
                None if options.agent.is_some() => agent_apps_allowed(shared, &peer),
                None => shared.toggle_on(&peer, TOGGLE),
            };
            let reply = if !options.is_valid() {
                Envelope::error(ErrorCode::BadMessage, "invalid mirroring options")
            } else if !allowed {
                if desktop && options.app.is_none() && options.watch.is_none() {
                    shared.emit(NodeEvent::PcMirrorRequested { device: peer, options: options.clone() });
                }
                Envelope::error(ErrorCode::Denied, "mirroring is off for this device")
            } else if !shared.we_offer(needs) {
                Envelope::error(ErrorCode::Unsupported, "this device doesn't share that")
            } else {
                let requested_session = options.session;
                // An app window opens without a tap on the phone: not while it's locked.
                let app_window = !desktop && options.app.is_some();
                let started = tokio::task::spawn_blocking(move || {
                    if app_window && platform.phone_locked() {
                        return Ok(false);
                    }
                    platform.mirror_requested(&peer, &options).map(|()| true)
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                match started {
                    Ok(true) => {
                        shared.record_outgoing_mirror_session(peer, requested_session);
                        Envelope::empty(types::OK)
                    }
                    Ok(false) => Envelope::error(ErrorCode::Denied, mirror::NOTICE_LOCKED),
                    Err(reason) => {
                        tracing::warn!(reason, "can't ask to share the screen");
                        if desktop {
                            Envelope::error(ErrorCode::Denied, reason)
                        } else {
                            Envelope::error(ErrorCode::Internal, "the phone couldn't ask")
                        }
                    }
                }
            };
            rsp.send(reply).await?;
        }
        types::MIRROR_STOP => {
            let MirrorSession { session: mirroring } = env.body()?;
            // The PC's side: stop showing; the phone's: stop sharing.
            shared.stop_showing(&peer, mirroring);
            shared.remove_outgoing_mirror_session(&peer, mirroring);
            if mirroring == mirror::SCREEN {
                shared.pc_mirror_sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&peer);
                // Watching stopped: the phone may come back to it for a while
                // (the screen rotated, the app went to the background).
                crate::media::renew_watch(shared, &peer);
            }
            shared.emit(NodeEvent::Mirroring { device: peer, session: mirroring, on: false });
            tokio::task::spawn_blocking(move || platform.mirror_stop_requested(&peer, mirroring));
            rsp.send(Envelope::empty(types::OK)).await?;
        }
        types::MIRROR_NOTICE => {
            let notice: MirrorNotice = env.body()?;
            if notice.is_valid() && shared.we_offer(mirror::VIEW) {
                shared.emit(NodeEvent::MirrorNotice {
                    device: peer,
                    session: notice.session,
                    code: notice.code,
                });
            }
        }
        types::MIRROR_SOUND_STATS => {
            let stats: MirrorSoundStats = env.body()?;
            if shared.we_offer(mirror::LISTEN) {
                shared.sound_sources.heard(&peer, stats);
            }
        }
        types::MIRROR_KEYFRAME => {
            let MirrorSession { session: mirroring } = env.body()?;
            tokio::task::spawn_blocking(move || platform.mirror_keyframe_requested(&peer, mirroring));
        }
        types::MIRROR_CLOCK => {
            // A PC's screen is stamped with its clock; the phone showing it
            // times it against its own.
            if is_local_desktop(shared) {
                rsp.send(Envelope::new(types::MIRROR_CLOCK, &MirrorClock { now_us: monotonic_us() })?)
                    .await?;
            } else {
                rsp.error(ErrorCode::Unsupported, "only a PC's screen goes by its clock").await?;
            }
        }
        types::MIRROR_RESIZE => {
            let resize: MirrorResize = env.body()?;
            let allowed = shared.toggle_on(&peer, TOGGLE) && shared.we_offer(mirror::VIRTUAL_DISPLAY);
            if allowed && resize.is_valid() {
                tokio::task::spawn_blocking(move || {
                    platform.mirror_resize_requested(&peer, resize.session, resize.width, resize.height);
                });
            }
        }
        types::MIRROR_SOUND => {
            let MirrorSound { on } = env.body()?;
            if shared.toggle_on(&peer, TOGGLE) && shared.we_offer(mirror::CAPTURE) {
                tokio::task::spawn_blocking(move || platform.mirror_sound_requested(&peer, on));
            }
        }
        types::MIRROR_POWER => {
            let power: MirrorPower = env.body()?;
            let allowed = shared.toggle_on(&peer, TOGGLE) && shared.we_offer(mirror::CAPTURE);
            if allowed {
                tokio::task::spawn_blocking(move || {
                    platform.mirror_power_requested(&peer, power.stay_awake, power.screen_off);
                });
            }
        }
        types::MIRROR_INPUT => {
            let input: MirrorInput = env.body()?;
            let MirrorSession { session: mirroring } = env.body()?;
            // App windows take input as they're Elevated; the screen, with mirror.input.
            let needs = if mirroring == mirror::SCREEN { mirror::INPUT } else { mirror::VIRTUAL_DISPLAY };
            let desktop = is_local_desktop(shared);
            let mirror_on =
                if desktop { pc_mirror_allowed(shared, &peer) } else { shared.toggle_on(&peer, TOGGLE) };
            let remote_input_on = !desktop || shared.toggle_on(&peer, crate::remote::TOGGLE);
            let has_cap = shared.we_offer(needs);
            let allowed = mirror_on && remote_input_on && has_cap;
            if allowed && input.is_valid() {
                let _ =
                    tokio::task::spawn_blocking(move || platform.mirror_input(&peer, mirroring, input)).await;
            } else if mirroring == mirror::SCREEN && mirror_on && input.is_valid() {
                if desktop {
                    if !remote_input_on {
                        let first_time =
                            shared.remote.lock().unwrap_or_else(|e| e.into_inner()).mark_prompted(peer);
                        if first_time {
                            shared.emit(NodeEvent::RemoteInputRequested { device: peer });
                        }
                    }
                } else if !has_cap {
                    shared.emit(NodeEvent::RemoteInputRequested { device: peer });
                }
            }
        }
        types::MIRROR_APPS => {
            if !shared.toggle_on(&peer, TOGGLE) {
                rsp.error(ErrorCode::Denied, "mirroring is off for this device").await?;
            } else if !shared.we_offer(mirror::VIRTUAL_DISPLAY) {
                rsp.error(ErrorCode::Unsupported, "this device doesn't open apps in windows").await?;
            } else {
                match tokio::task::spawn_blocking(move || platform.phone_apps())
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                {
                    Ok(apps) => rsp.paged(PhoneApps { apps: fit_apps(apps) }).await?,
                    Err(reason) => {
                        tracing::warn!(reason, "can't list the apps");
                        rsp.error(ErrorCode::Internal, "the phone couldn't list its apps").await?;
                    }
                }
            }
        }
        types::MIRROR_ACT => {
            let act: MirrorAct = env.body()?;
            if !act.is_valid() {
                rsp.error(ErrorCode::BadMessage, "invalid mirror.act").await?;
            } else if is_local_desktop(shared) {
                rsp.error(ErrorCode::Unsupported, "only a phone's apps").await?;
            } else if !agent_apps_allowed(shared, &peer) {
                rsp.error(ErrorCode::Denied, "agents may not use apps here").await?;
            } else {
                let acted = if shared.we_offer(mirror::VIRTUAL_DISPLAY) {
                    tokio::task::spawn_blocking(move || {
                        if platform.phone_locked() {
                            MirrorActed::failed(AppActError::Locked)
                        } else {
                            platform.app_act(&peer, act.session, act.act)
                        }
                    })
                    .await
                    .unwrap_or_else(|_| MirrorActed::failed(AppActError::Failed))
                } else {
                    MirrorActed::failed(AppActError::NotElevated)
                };
                rsp.send(Envelope::new(types::OK, &acted.bounded())?).await?;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Apps within the limits: at most [`mirror::MAX_APPS`], each icon small.
/// A long list goes in parts.
fn fit_apps(mut apps: Vec<PhoneApp>) -> Vec<PhoneApp> {
    apps.retain(|a| g7link_protocol::messages::is_package_name(&a.pkg));
    apps.truncate(mirror::MAX_APPS);
    for app in &mut apps {
        app.label = app.label.chars().take(100).collect();
        if app.icon.as_ref().is_some_and(|icon| icon.len() > mirror::MAX_ICON_BYTES) {
            app.icon = None;
        }
    }
    apps
}
