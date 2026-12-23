// SPDX-License-Identifier: GPL-3.0-or-later
//! Events, printed as they come.

use anyhow::Result;
use g7link_core::{DeviceId, Direction, FeatureState, Node, NodeEvent, TransferState};
use tokio::sync::broadcast::error::RecvError;

use crate::devices::{describe_link, print_device};

/// "3:07".
pub(super) fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Prints events until Ctrl+C; with `fetch_photos`, also asks for each new photo.
pub(super) async fn watch(node: &Node, fetch_photos: bool) -> Result<()> {
    println!("Online as {}. Press Ctrl+C to stop.", node.device_id());
    for d in node.paired_devices()? {
        print_device(&d);
    }
    let mut events = node.events();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            event = events.recv() => match event {
                Ok(event) => {
                    print_event(node, &event);
                    if let (true, NodeEvent::PhotoAdded { device, photo }) = (fetch_photos, &event) {
                        let (node, device, id) = (node.clone(), *device, photo.id.clone());
                        tokio::spawn(async move {
                            if let Err(e) = node.fetch_photo(device, id).await {
                                println!("Couldn't fetch it: {e}");
                            }
                        });
                    }
                }
                Err(RecvError::Lagged(n)) => println!("(missed {n} events)"),
                Err(RecvError::Closed) => return Ok(()),
            }
        }
    }
}

fn format_marker_time(ms: u64) -> String {
    let total_secs = ms / 1000;
    let millis = ms % 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}.{millis:03}")
}

fn print_event(node: &Node, event: &NodeEvent) {
    let name = |id: &DeviceId| {
        node.paired_devices()
            .ok()
            .and_then(|ds| ds.into_iter().find(|d| d.id == *id).map(|d| d.info.name))
            .or_else(|| node.localsend_peers().into_iter().find(|p| p.id == *id).map(|p| p.alias))
            .unwrap_or_else(|| id.short())
    };
    match event {
        NodeEvent::LinkChanged { device, link } => println!("{}: {}", name(device), describe_link(link)),
        NodeEvent::Battery { device, battery } => println!(
            "{}: battery {}%{}",
            name(device),
            battery.level,
            if battery.charging { " (charging)" } else { "" }
        ),
        NodeEvent::RemoteRing { device, on: false } => println!("{}: stopped ringing", name(device)),
        NodeEvent::RemoteRing { .. } => {}
        NodeEvent::Ring { device, on } => {
            println!("{}: {}", name(device), if *on { "asked us to ring" } else { "stopped ringing" })
        }
        NodeEvent::DeviceAdded(d) => println!("Paired with {}", d.info.name),
        NodeEvent::DeviceRemoved(id) => println!("{} unpaired", id.short()),
        NodeEvent::PeerInfoChanged { device, info } => {
            println!("{} is now called {}", device.short(), info.name)
        }
        NodeEvent::Discovered(d) => {
            println!("Found nearby: {} ({})", d.name.as_deref().unwrap_or("unnamed"), d.id.short())
        }
        NodeEvent::Capabilities(m) => {
            let available = m.features.values().filter(|s| **s == FeatureState::Available).count();
            println!("{}: {available} of {} features available", name(&m.device), m.features.len())
        }
        NodeEvent::NotificationsReset { device, items } => {
            println!("{}: {} notifications showing", name(device), items.len())
        }
        NodeEvent::NotificationPosted { device, notification: n } => {
            let live = n
                .live
                .as_ref()
                .map(|l| {
                    let mut parts = Vec::new();
                    if let Some(chip) = &l.chip {
                        parts.push(format!("chip={chip:?}"));
                    }
                    if l.indeterminate {
                        parts.push("indeterminate".into());
                    } else if let (Some(p), Some(m)) = (l.progress, l.max) {
                        parts.push(format!("{p}/{m}"));
                    }
                    if !l.segments.is_empty() {
                        parts.push(format!("{} segs", l.segments.len()));
                    }
                    if !l.points.is_empty() {
                        parts.push(format!("{} pts", l.points.len()));
                    }
                    if l.chronometer {
                        parts.push(if l.countdown { "countdown".into() } else { "chrono".into() });
                    }
                    format!(" [live: {}]", parts.join(", "))
                })
                .unwrap_or_default();
            println!(
                "{}: {} · {}{}{}  [key {}]",
                name(device),
                n.app_name,
                n.title.as_deref().or(n.text.as_deref()).unwrap_or_default(),
                n.image.as_ref().map(|i| format!(" (with a picture, {} bytes)", i.len())).unwrap_or_default(),
                live,
                n.key
            );
            for a in &n.actions {
                println!("    action {}: {}{}", a.id, a.title, if a.reply { " (reply)" } else { "" });
            }
        }
        NodeEvent::NotificationRemoved { device, .. } => {
            println!("{}: a notification went away", name(device))
        }
        NodeEvent::ClipboardReceived { device } => {
            let chip = node
                .last_clip_suggestion()
                .filter(|(from, _)| from == device)
                .map(|(_, s)| format!(" [chip: {} ({})]", s.action_label(), s.kind.as_str()))
                .unwrap_or_default();
            println!("{}: sent its clipboard{chip}", name(device));
        }
        NodeEvent::Call { device, call } => println!(
            "{}: {} call {} {}{}{}",
            name(device),
            if call.incoming { "incoming" } else { "outgoing" },
            call.id,
            call.state,
            match (&call.name, &call.number) {
                (Some(n), Some(num)) => format!(" from {n} ({num})"),
                (None, Some(num)) => format!(" from {num}"),
                _ => String::new(),
            },
            match (call.missed, call.photo.is_some(), call.controls) {
                (true, ..) => ", missed".to_owned(),
                (_, _, Some(c)) => format!(
                    " [muted {}, speaker {}, held {}, can hold {}]",
                    c.muted, c.speaker, c.held, c.can_hold
                ),
                (_, true, _) => ", with photo".to_owned(),
                _ => String::new(),
            },
        ),
        NodeEvent::CallLogChanged { device } => println!("{}: call log changed", name(device)),
        NodeEvent::ContactsChanged { device } => println!("{}: contacts changed", name(device)),
        NodeEvent::PhotosChanged { device } => println!("{}: photo library changed", name(device)),
        NodeEvent::PhoneToggles { device, toggles } => {
            println!("{}: toggles {}", name(device), summarize_toggles(toggles));
        }
        NodeEvent::DeckLayout { device, layout } => {
            let tiles: usize = layout.pages.iter().map(|p| p.tiles.len()).sum();
            println!("{}: deck layout ({} page(s), {tiles} tile(s))", name(device), layout.pages.len());
        }
        NodeEvent::DeckState { device, state } => {
            println!("{}: deck state {}", name(device), summarize_deck_state(state));
        }
        NodeEvent::WakeInfoChanged { device, can_wake } => {
            let detail = node
                .wake_info(*device)
                .ok()
                .flatten()
                .map(|w| {
                    let b = if w.broadcasts.is_empty() {
                        "255.255.255.255".to_owned()
                    } else {
                        w.broadcasts.join(", ")
                    };
                    format!(" ({} adapter(s), broadcasts: {b})", w.macs.len())
                })
                .unwrap_or_default();
            println!("{}: Wake-on-LAN {}{detail}", name(device), if *can_wake { "ready" } else { "cleared" });
        }
        NodeEvent::RemoteInputRequested { device } => println!(
            "{}: asked to control mouse and keyboard (allow with: g7link toggle {} remote_input on)",
            name(device),
            device.short()
        ),
        NodeEvent::PcMirrorRequested { device, .. } => println!(
            "{}: asked to view this PC's screen (allow with: g7link toggle {} pc_mirror on)",
            name(device),
            device.short()
        ),
        NodeEvent::PcCapturePrompt { device } => {
            println!("{}: approve sharing the screen on that PC", name(device));
        }
        NodeEvent::PcCaptureRecordEnded { device, file } => println!(
            "{}: stopped recording its screen{}",
            name(device),
            file.as_ref().map(|f| format!(", sending {}", f.name)).unwrap_or_default()
        ),
        NodeEvent::StorageRequested { device } => println!(
            "{}: asked to browse phone storage (allow with: g7link toggle {} storage on)",
            name(device),
            device.short()
        ),
        NodeEvent::AgentsRequested { device } => println!(
            "{}: asked to use Agents on this PC (allow with: g7link toggle {} agents on)",
            name(device),
            device.short()
        ),
        NodeEvent::AgentCatalog { device, catalog, .. } => println!(
            "{}: Agents: {}",
            name(device),
            catalog
                .as_ref()
                .map(|c| format!("{} agent(s), {} folder(s)", c.agents.len(), c.folders.len()))
                .unwrap_or_else(|| "not available".into())
        ),
        NodeEvent::AgentEvent { device, event } => {
            println!("{}: agent thread {} {}", name(device), event.thread, event.kind)
        }
        NodeEvent::AgentAsk { device, ask } => {
            println!("{}: an agent asks ({}) in thread {}", name(device), ask.kind, ask.thread)
        }
        NodeEvent::AgentAsked { device, thread, outcome, .. } => {
            println!("{}: an agent's ask in thread {thread} was {outcome}", name(device))
        }
        NodeEvent::StorageChanged { device, path } => println!(
            "{}: storage folder {} changed",
            name(device),
            if path.is_empty() { "/" } else { path.as_str() }
        ),
        NodeEvent::PhotoAdded { device, photo } => println!(
            "{}: new {} {} ({} bytes, preview {} bytes)",
            name(device),
            if photo.screenshot { "screenshot" } else { "photo" },
            photo.name,
            photo.size,
            photo.thumb.len()
        ),
        NodeEvent::CameraCaptureRequested { device, request_id, mode } => {
            println!("{}: requested Continuity Camera {:?} ({request_id})", name(device), mode)
        }
        NodeEvent::CameraCaptureReceived {
            device, request_id, mode, file_name, data, saved_path, ..
        } => {
            let where_str = saved_path.as_ref().map(|p| format!(" -> {}", p.display())).unwrap_or_default();
            println!(
                "{}: Continuity Camera {:?} {file_name} ({} bytes, {request_id}){where_str}",
                name(device),
                mode,
                data.len()
            );
        }
        NodeEvent::CameraCaptureCancelled { device, request_id, reason } => println!(
            "{}: Continuity Camera cancelled ({request_id}{})",
            name(device),
            reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default()
        ),
        NodeEvent::MediaChanged { device, players } if players.is_empty() => {
            println!("{}: nothing playing", name(device));
        }
        NodeEvent::MediaChanged { device, players } => {
            for p in players {
                println!(
                    "{}: {} {} - {} ({}, {} of {}{}) [player {}]",
                    name(device),
                    if p.playing { "▶" } else { "⏸" },
                    p.title.as_deref().unwrap_or("?"),
                    p.artist.as_deref().unwrap_or("?"),
                    p.app,
                    clock(p.position.unwrap_or(0)),
                    clock(p.duration.unwrap_or(0)),
                    if p.art.is_some() { ", with artwork" } else { "" },
                    p.id,
                );
            }
        }
        NodeEvent::Transfer(t) if t.direction == Direction::Incoming => match &t.state {
            TransferState::Requested => {
                println!(
                    "{}: incoming LocalSend transfer ({} file(s), {} bytes): {}; accepting…",
                    name(&t.device),
                    t.files,
                    t.total,
                    t.names.join(", ")
                );
                node.accept_transfer(&t.id);
            }
            TransferState::Done { saved } => {
                for path in saved {
                    if t.recording {
                        if !t.markers.is_empty() {
                            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Recording");
                            let markers_path = path.with_file_name(format!("{stem}.markers.txt"));
                            let mut text = String::new();
                            for (i, m) in t.markers.iter().enumerate() {
                                let label = m.label.as_deref().unwrap_or_default();
                                if label.is_empty() {
                                    text.push_str(&format!(
                                        "{}  Marker {}\n",
                                        format_marker_time(m.at_ms),
                                        i + 1
                                    ));
                                } else {
                                    text.push_str(&format!("{}  {label}\n", format_marker_time(m.at_ms)));
                                }
                            }
                            let _ = std::fs::write(&markers_path, text);
                        }
                        let markers_summary = if t.markers.is_empty() {
                            String::new()
                        } else {
                            let list: Vec<String> = t
                                .markers
                                .iter()
                                .enumerate()
                                .map(|(i, m)| match &m.label {
                                    Some(l) if !l.is_empty() => {
                                        format!("{} ({l})", format_marker_time(m.at_ms))
                                    }
                                    _ => format!("{} (Marker {})", format_marker_time(m.at_ms), i + 1),
                                })
                                .collect();
                            format!(" [markers: {}]", list.join(", "))
                        };
                        println!(
                            "{}: received recording {}{markers_summary}",
                            name(&t.device),
                            path.display()
                        );
                    } else {
                        println!("{}: received {}", name(&t.device), path.display());
                    }
                }
            }
            TransferState::Failed(why) => println!("{}: a transfer failed ({why:?})", name(&t.device)),
            TransferState::Cancelled => println!("{}: a transfer was cancelled", name(&t.device)),
            _ => {}
        },
        _ => {}
    }
}

fn summarize_toggles(t: &g7link_core::PhoneToggles) -> String {
    let yn = |b: bool| if b { "on" } else { "off" };
    let yn_opt = |b: Option<bool>| match b {
        Some(true) => "on",
        Some(false) => "off",
        None => "n/a",
    };
    format!(
        "dnd={} ringer={} flash={} vol={}% bright={}% wifi={} bt={}",
        yn(t.dnd),
        t.ringer,
        yn_opt(t.flashlight),
        t.volume,
        t.brightness,
        yn(t.wifi),
        yn(t.bluetooth),
    )
}

pub(super) fn summarize_deck_state(state: &g7link_core::DeckState) -> String {
    let vol = if state.muted { format!("muted ({}%)", state.volume) } else { format!("{}%", state.volume) };
    let mic = match state.mic_muted {
        Some(true) => "muted",
        Some(false) => "live",
        None => "n/a",
    };
    let media = if state.playing { "playing" } else { "paused" };
    let out = state.default_output_name().map(|n| format!(" output={n:?}")).unwrap_or_default();
    format!("vol={vol} mic={mic} media={media}{out}")
}
