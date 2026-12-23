// SPDX-License-Identifier: GPL-3.0-or-later
//! Using a paired device: its notifications, quick settings, input, deck, power and media.

use std::time::Duration;

use crate::action_args::{
    DeckArg, InputArg, MouseButtonArg, OnOff, PowerArg, RemoteArg, SlideArg, TogglesArg,
};
use crate::args::{Cli, Command};
use crate::devices::describe_state;
use crate::events::summarize_deck_state;
use crate::targets::{resolve, wait_until_online};
use crate::{node_power, with_base_caps};
use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, FeatureState, Node, NodeEvent, PowerAction};

pub(super) async fn run_control(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Ring { device, off } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.ring(id, !off).await.context("ring failed")?;
            println!("{}", if *off { "Stopped ringing." } else { "Ringing…" });
        }
        Command::Dismiss { device, key } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.dismiss_notification(id, key.clone()).await.context("dismiss failed")?;
            println!("Dismissed.");
        }
        Command::Act { device, key, action, reply } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.run_notification_action(id, key.clone(), action.clone(), reply.clone())
                .await
                .context("action failed")?;
            println!("Done.");
        }
        Command::Toggles { device, action: None } => {
            let mut events = node.events();
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let toggles = match node.phone_toggles(id) {
                Some(t) => t,
                None => {
                    let wait = async {
                        loop {
                            if let Ok(NodeEvent::PhoneToggles { device: d, toggles }) = events.recv().await
                                && d == id
                            {
                                return toggles;
                            }
                        }
                    };
                    tokio::time::timeout(Duration::from_secs(5), wait)
                        .await
                        .context("the phone didn't report its quick settings")?
                }
            };
            print_phone_toggles(node, id, &toggles)?;
        }
        Command::Toggles { device, action: Some(TogglesArg::Set { id: toggle_id, value }) } => {
            let parsed = parse_phone_toggle_value(toggle_id, value)?;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.set_phone_toggle(id, toggle_id.clone(), parsed)
                .await
                .with_context(|| format!("couldn't set {toggle_id}"))?;
            println!("{toggle_id} set to {value}.");
        }
        Command::Input { device, session, action } => {
            use g7link_core::{MirrorInput, TouchAction};
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::MIRROR_VIEW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let touch = |action, x, y| MirrorInput::Touch { action, x, y };
            let inputs = match action {
                InputArg::Tap { x, y } => {
                    vec![touch(TouchAction::Down, *x, *y), touch(TouchAction::Up, *x, *y)]
                }
                InputArg::Swipe { x1, y1, x2, y2 } => (0..=10)
                    .map(|i| {
                        let t = i as f32 / 10.0;
                        let action = match i {
                            0 => TouchAction::Down,
                            10 => TouchAction::Up,
                            _ => TouchAction::Move,
                        };
                        touch(action, x1 + (x2 - x1) * t, y1 + (y2 - y1) * t)
                    })
                    .collect(),
                InputArg::Scroll { x, y, notches } => {
                    vec![MirrorInput::Scroll { x: *x, y: *y, dx: 0.0, dy: *notches }]
                }
                InputArg::Key { key } => vec![MirrorInput::Key { key: key.clone() }],
                InputArg::Type { text } => vec![MirrorInput::Text { text: text.clone() }],
            };
            for input in inputs {
                node.mirror_input(id, *session, input).await.context("not sent")?;
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            // Let it leave before this client goes.
            tokio::time::sleep(Duration::from_millis(500)).await;
            println!("Sent.");
        }
        Command::Remote { device, action } => {
            use g7link_core::{ButtonAction, KeyMod, MouseButton, RemoteInput, SlideAction};
            if !cli.as_phone {
                bail!("remote input is sent by phones: add --as-phone");
            }
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            match action {
                RemoteArg::Move { dx, dy } => {
                    node.remote_check(id).await.context("the PC refused remote input")?;
                    node.remote_move(id, *dx, *dy).await.context("move not sent")?;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                RemoteArg::Click { button, down, up } => {
                    let button = match button {
                        MouseButtonArg::Left => MouseButton::Left,
                        MouseButtonArg::Right => MouseButton::Right,
                        MouseButtonArg::Middle => MouseButton::Middle,
                    };
                    let action = if *down {
                        ButtonAction::Down
                    } else if *up {
                        ButtonAction::Up
                    } else {
                        ButtonAction::Click
                    };
                    node.remote_input(id, RemoteInput::Button { button, action })
                        .await
                        .context("the PC refused remote input")?;
                }
                RemoteArg::Scroll { dx, dy } => {
                    node.remote_input(id, RemoteInput::Scroll { dx: *dx, dy: *dy })
                        .await
                        .context("the PC refused remote input")?;
                }
                RemoteArg::Type { text } => {
                    node.remote_input(id, RemoteInput::Text { text: text.clone() })
                        .await
                        .context("the PC refused remote input")?;
                }
                RemoteArg::Key { key, ctrl, alt, shift, win } => {
                    let mut mods = Vec::new();
                    if *ctrl {
                        mods.push(KeyMod::Ctrl);
                    }
                    if *alt {
                        mods.push(KeyMod::Alt);
                    }
                    if *shift {
                        mods.push(KeyMod::Shift);
                    }
                    if *win {
                        mods.push(KeyMod::Win);
                    }
                    node.remote_input(id, RemoteInput::Key { key: key.clone(), mods })
                        .await
                        .context("the PC refused remote input")?;
                }
                RemoteArg::Slide { action } => {
                    let action = match action {
                        SlideArg::Next => SlideAction::Next,
                        SlideArg::Previous => SlideAction::Previous,
                        SlideArg::Start => SlideAction::Start,
                        SlideArg::Stop => SlideAction::Stop,
                        SlideArg::Black => SlideAction::Black,
                    };
                    node.remote_input(id, RemoteInput::Slide { action })
                        .await
                        .context("the PC refused remote input")?;
                }
                RemoteArg::Laser { x, y, off } => {
                    if *off {
                        node.remote_laser(id, false, 0.0, 0.0)
                            .await
                            .context("the PC refused remote input")?;
                    } else {
                        let (x, y) = (x.unwrap_or(0.5), y.unwrap_or(0.5));
                        node.remote_check(id).await.context("the PC refused remote input")?;
                        node.remote_laser(id, true, x, y).await.context("laser not sent")?;
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            }
            println!("Sent.");
        }
        Command::Deck { device, action: None } => {
            let mut events = node.events();
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let layout = match node.deck_layout(id) {
                Some(l) => l,
                None => {
                    let wait = async {
                        loop {
                            if let Ok(NodeEvent::DeckLayout { device: d, layout }) = events.recv().await
                                && d == id
                            {
                                return layout;
                            }
                        }
                    };
                    tokio::time::timeout(Duration::from_secs(5), wait)
                        .await
                        .context("the PC didn't report its deck layout")?
                }
            };
            let state = match node.deck_state(id) {
                Some(s) => s,
                None => {
                    let wait = async {
                        loop {
                            if let Ok(NodeEvent::DeckState { device: d, state }) = events.recv().await
                                && d == id
                            {
                                return state;
                            }
                        }
                    };
                    tokio::time::timeout(Duration::from_millis(500), wait)
                        .await
                        .ok()
                        .or_else(|| node.deck_state(id))
                        .unwrap_or_default()
                }
            };
            print_deck(&layout, &state);
        }
        Command::Deck { device, action: Some(DeckArg::Press { tile }) } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.deck_press(id, tile.clone())
                .await
                .with_context(|| format!("the PC refused deck tile {tile:?}"))?;
            println!("Pressed {tile}.");
        }
        Command::Deck { device, action: Some(DeckArg::Volume { level }) } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.set_pc_audio(id, Some(*level), None)
                .await
                .with_context(|| format!("couldn't set PC volume to {level}%"))?;
            println!("PC volume set to {level}%.");
        }
        Command::Deck { device, action: Some(DeckArg::Mute { state }) } => {
            let muted = matches!(state, OnOff::On);
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            node.set_pc_audio(id, None, Some(muted)).await.context("couldn't set PC mute")?;
            println!("PC speakers {}.", if muted { "muted" } else { "unmuted" });
        }
        Command::Power { device, action } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let action = match action {
                PowerArg::Lock => PowerAction::Lock,
                PowerArg::Sleep => PowerAction::Sleep,
            };
            node.pc_power(id, action).await.context("the PC didn't do it")?;
            println!("Done.");
        }
        Command::Wake { device } => {
            let id = resolve(node, device)?;
            if node.wake_info(id)?.is_none() {
                let mut events = node.events();
                let _ = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        if let Ok(NodeEvent::WakeInfoChanged { device: d, can_wake: true }) =
                            events.recv().await
                            && d == id
                        {
                            break;
                        }
                    }
                })
                .await;
            }
            let info = node.wake_info(id)?.context(
                "no Wake-on-LAN addresses stored for this PC (connect to it once with `pc_actions` on)",
            )?;
            node.wake(id).await.context("wake failed")?;
            let bcasts = if info.broadcasts.is_empty() {
                "255.255.255.255".to_owned()
            } else {
                format!("{}, 255.255.255.255", info.broadcasts.join(", "))
            };
            println!(
                "Sent Wake-on-LAN magic packets for {} ({} adapter{} -> {}).",
                device,
                info.macs.len(),
                if info.macs.len() == 1 { "" } else { "s" },
                bcasts,
            );
        }
        Command::Open { device, url, at_seconds } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let resolved =
                g7link_core::extract_handoff_link(url).map(|h| h.url).unwrap_or_else(|| url.clone());
            let final_url = match at_seconds {
                Some(secs) => g7link_core::with_video_timestamp(&resolved, *secs),
                None => resolved,
            };
            node.open_link(id, final_url).await.context("the link didn't open")?;
            println!("Opened.");
        }
        Command::Media { device, action, player, position } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            let player = match player {
                Some(player) => player.clone(),
                None => first_player(node, id).await?,
            };
            node.media_command(id, player.clone(), (*action).into(), position.map(|s| s * 1000))
                .await
                .context("media command failed")?;
            println!("Done ({player}).");
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}

/// The first player a device reports (it reports them when connecting).
async fn first_player(node: &Node, device: DeviceId) -> Result<String> {
    let mut events = node.events();
    // Ask again in case the report came before we listened.
    node.set_device_toggle(device, "media", true)?;
    let wait = async {
        loop {
            if let Ok(NodeEvent::MediaChanged { device: d, players }) = events.recv().await
                && d == device
                && let Some(p) = players.first()
            {
                return p.id.clone();
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait).await.context("nothing is playing on that device")
}

fn print_deck(layout: &g7link_core::DeckLayout, state: &g7link_core::DeckState) {
    println!("State: {}", summarize_deck_state(state));
    if !state.output_devices.is_empty() {
        println!("Audio outputs:");
        for d in &state.output_devices {
            let mark = if d.is_default { "* " } else { "  " };
            println!("  {mark}{}", d.name);
        }
    }
    for (idx, page) in layout.pages.iter().enumerate() {
        if idx > 0 {
            println!();
        }
        println!("Page {}: {} [{}]", idx + 1, page.name, page.id);
        for tile in &page.tiles {
            let status = state.tile_status(&tile.kind).map(|s| format!("  ({s})")).unwrap_or_default();
            println!(
                "  {:<18} {:<22} [{}, {}, {}]{status}",
                tile.id, tile.label, tile.kind, tile.icon, tile.color
            );
        }
    }
}

fn parse_phone_toggle_value(id: &str, raw: &str) -> Result<g7link_core::PhoneToggleValue> {
    use g7link_core::PhoneToggleValue as V;
    let s = raw.trim().to_ascii_lowercase();
    match id {
        "dnd" | "flashlight" | "wifi" | "bluetooth" => match s.as_str() {
            "on" | "true" | "1" => Ok(V::Bool(true)),
            "off" | "false" | "0" => Ok(V::Bool(false)),
            _ => bail!("{id} takes `on` or `off`"),
        },
        "ringer" => match s.as_str() {
            "ring" | "vibrate" | "silent" => Ok(V::Mode(s)),
            _ => bail!("ringer takes `ring`, `vibrate`, or `silent`"),
        },
        "volume" | "brightness" => {
            let level: u8 = s
                .trim_end_matches('%')
                .parse()
                .ok()
                .filter(|&v| v <= 100)
                .with_context(|| format!("{id} takes 0..=100"))?;
            Ok(V::Level(level))
        }
        _ => bail!(
            "unknown toggle {id:?}; expected dnd, ringer, flashlight, volume, brightness, wifi or bluetooth"
        ),
    }
}

fn print_phone_toggles(node: &Node, id: DeviceId, t: &g7link_core::PhoneToggles) -> Result<()> {
    let matrix = node.capabilities(id)?;
    let yn = |b: bool| if b { "on" } else { "off" }.to_owned();
    let yn_opt = |b: Option<bool>| match b {
        Some(true) => "on".to_owned(),
        Some(false) => "off".to_owned(),
        None => "n/a".to_owned(),
    };
    let rows = [
        ("dnd", yn(t.dnd), "toggles.dnd"),
        ("ringer", t.ringer.clone(), "toggles.ringer"),
        ("flashlight", yn_opt(t.flashlight), "toggles.flashlight"),
        ("volume", format!("{}%", t.volume), "toggles.volume"),
        ("brightness", format!("{}%", t.brightness), "toggles.brightness"),
        ("wifi", yn(t.wifi), "toggles.wifi"),
        ("bluetooth", yn(t.bluetooth), "toggles.bluetooth"),
    ];
    for (name, val, feat) in rows {
        let note = match matrix.state(feat) {
            Some(FeatureState::Available) => String::new(),
            Some(state) => format!("  ({})", describe_state(&state)),
            None => String::new(),
        };
        println!("{name:<12} {val:<10}{note}");
    }
    Ok(())
}
