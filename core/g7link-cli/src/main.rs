// SPDX-License-Identifier: GPL-3.0-or-later
//! `g7link`: a command-line client for development, testing and scripting.
//!
//! It runs its own node with its own identity (separate from the desktop
//! app), so it can pair with phones, PCs or another CLI instance.

mod action_args;
mod args;
mod control;
mod devices;
mod events;
mod files;
#[allow(unsafe_code)]
mod linux_watch;
mod mirror;
mod notify;
mod notify_when;
mod pictures;
mod platform;
mod sample_phone;
mod samples;
mod share;
mod sound;
mod targets;
mod texts_and_calls;

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use args::{Cli, Command, PhoneScreen, Power};
use clap::Parser;
use control::run_control;
use devices::run_devices;
use events::watch;
use files::run_files;
use g7link_core::{Battery, DeviceInfo, DeviceKind, Node, NodeConfig, PowerLevel};
use mirror::run_mirror;
use notify::{parse_hex_color, run_notify};
use notify_when::run_notify_when;
use pictures::{PHONE_STORAGE, sample_storage_tree};
use platform::TerminalPlatform;
use sample_phone::run_sample_phone;
use samples::{TOGGLES_NODE, sample_toggles};
use share::run_share;
use texts_and_calls::run_texts_and_calls;

/// The capabilities the node started with: `update_power` replaces the
/// list, so later calls add to these rather than drop them.
static BASE_CAPS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

fn with_base_caps(offers: Vec<String>) -> Vec<String> {
    let mut caps = BASE_CAPS.get().cloned().unwrap_or_default();
    for offer in offers {
        if !caps.contains(&offer) {
            caps.push(offer);
        }
    }
    caps
}

fn main() -> Result<()> {
    let code = std::thread::Builder::new()
        .name("main".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| -> Result<i32> {
            tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
                let cli = Cli::parse();
                tracing_subscriber::fmt()
                    .with_env_filter(
                        tracing_subscriber::EnvFilter::try_new(&cli.log).unwrap_or_else(|_| "warn".into()),
                    )
                    .with_writer(std::io::stderr)
                    .init();

                if let Command::NotifyWhen { title, device, target } = &cli.command {
                    return Box::pin(run_notify_when(&cli, title.as_deref(), device.as_deref(), target))
                        .await;
                }

                let node = Box::pin(start_node(&cli)).await?;
                let result = Box::pin(run(&cli, &node)).await;
                node.shutdown().await;
                result.map(|()| 0)
            })
        })?
        .join()
        .unwrap_or_else(|_| bail!("main thread panicked"))?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

async fn start_node(cli: &Cli) -> Result<Node> {
    let data_dir = match &cli.data_dir {
        Some(dir) => dir.clone(),
        None => dirs::data_local_dir().context("no local data directory")?.join("G7Link").join("cli"),
    };
    let name = cli.name.clone().unwrap_or_else(|| {
        hostname::get().ok().and_then(|h| h.into_string().ok()).unwrap_or_else(|| "G7 Link CLI".into())
    });
    let (kind, os, os_ver) = if cli.as_phone {
        (DeviceKind::Phone, "android".into(), "16".into())
    } else {
        (DeviceKind::Desktop, std::env::consts::OS.into(), String::new())
    };
    let is_demo = matches!(cli.command, Command::Demo { .. });
    let screen = if cli.as_phone {
        cli.screen.or_else(|| is_demo.then_some(PhoneScreen::CenterHole)).map(PhoneScreen::to_shape)
    } else {
        None
    };
    let accent = match &cli.accent {
        Some(raw) => Some(0xFF00_0000 | parse_hex_color(raw)?),
        None if cli.as_phone && is_demo => Some(0xFF3F_8F7B),
        None => None,
    };
    let device = DeviceInfo {
        name,
        kind,
        os,
        os_ver,
        model: None,
        accent,
        screen,
        install_id: None,
        maker: None,
        distro: None,
    };
    let power = node_power(cli);
    let mut config = NodeConfig::new(data_dir.clone(), device, env!("CARGO_PKG_VERSION"));
    config.downloads_dir = cli.downloads_dir.clone();
    config.port = cli.port;
    config.localsend_port = cli.localsend_port;
    config.usb_port = cli.usb_port;
    config.adb_server = cli.adb_server;
    config.lan_discovery = !cli.no_lan;
    config.away_mode = cli.away;
    config.power = power;
    if cli.as_phone {
        let storage_root = cli.storage_root.clone().unwrap_or_else(|| data_dir.join("sample-storage"));
        let _ = std::fs::create_dir_all(&storage_root);
        sample_storage_tree(&storage_root);
        let trash_dir = data_dir.join("storage-trash");
        let _ = PHONE_STORAGE.set(g7link_core::FolderStorage::new(storage_root).with_trash_dir(trash_dir));
        config.capabilities.push(g7link_core::STORAGE_READ.into());
        config.capabilities.push(g7link_core::STORAGE_WRITE.into());
        config.capabilities.push(g7link_core::CAMERA_CAPTURE.into());
    } else {
        config.capabilities.push(g7link_core::RECORDER.into());
        config.capabilities.push(g7link_core::TOGGLES_SHOW.into());
        config.capabilities.push(g7link_core::PC_WAKE.into());
        config.capabilities.push(g7link_core::DECK_ACTIONS.into());
        config.capabilities.push(g7link_core::PC_AUDIO.into());
        config.capabilities.push(g7link_core::STORAGE_MOUNT.into());
        config.capabilities.push(g7link_core::WEBCAM_VIRTUAL.into());
        config.capabilities.push(g7link_core::WEBCAM_ADDON_VCAM.into());
    }
    let extra_caps = config.capabilities.clone();
    let _ = BASE_CAPS.set(extra_caps.clone());
    let node = Node::start(config, Arc::new(TerminalPlatform)).await.context("failed to start")?;
    if cli.localsend {
        node.set_localsend_enabled(true).context("failed to enable LocalSend")?;
    }
    if cli.as_phone {
        let _ = TOGGLES_NODE.set(node.clone());
        let _ = node.toggles_changed(sample_toggles()).await;
    } else if is_demo {
        // Demo mode only: a sample PC for showing the phone app without a real one. A
        // normal start must never overwrite a phone's real wake details or Deck state.
        // Documentation-range addresses (RFC 7042 MAC, RFC 5737 network).
        node.set_wake_info(g7link_core::PcWakeInfo {
            macs: vec!["02:00:5e:10:00:01".into()],
            broadcasts: vec!["192.0.2.255".into()],
        })
        .await;
        let _ = node
            .set_deck_state(g7link_core::DeckState {
                playing: false,
                volume: 75,
                muted: false,
                mic_muted: Some(false),
                output_devices: vec![g7link_core::AudioOutputDevice {
                    id: "cli:speakers".into(),
                    name: "Speakers (CLI)".into(),
                    is_default: true,
                }],
            })
            .await;
    }
    if !cli.offers.is_empty() {
        let mut offers = extra_caps;
        for o in &cli.offers {
            if !offers.contains(o) {
                offers.push(o.clone());
            }
        }
        node.update_power(power, offers).await;
    }
    if let Some(level) = cli.battery.or_else(|| is_demo.then_some(78)) {
        let plugged = cli.charging.then(|| "ac".to_owned());
        node.update_battery(Battery {
            level,
            charging: cli.charging,
            plugged,
            full_in: cli.charging.then_some(cli.full_in).flatten(),
            cell_bars: None,
            cell_type: None,
            wifi_bars: None,
        })
        .await;
    }
    Ok(node)
}

fn node_power(cli: &Cli) -> PowerLevel {
    match (cli.as_phone, cli.power) {
        (false, _) => PowerLevel::NotApplicable,
        (true, Power::Basic) => PowerLevel::Basic,
        (true, Power::Assist) => PowerLevel::Assist,
        (true, Power::Elevated) => PowerLevel::Elevated,
    }
}

async fn run(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Id
        | Command::Pair
        | Command::Join { .. }
        | Command::Nearby { .. }
        | Command::Devices { .. }
        | Command::Connect { .. }
        | Command::Unpair { .. }
        | Command::Caps { .. }
        | Command::Toggle { .. } => run_devices(cli, node).await?,
        Command::Ring { .. }
        | Command::Dismiss { .. }
        | Command::Act { .. }
        | Command::Toggles { .. }
        | Command::Input { .. }
        | Command::Remote { .. }
        | Command::Deck { .. }
        | Command::Power { .. }
        | Command::Wake { .. }
        | Command::Open { .. }
        | Command::Media { .. } => run_control(cli, node).await?,
        Command::Send { .. }
        | Command::Record { .. }
        | Command::Clip { .. }
        | Command::Photos { .. }
        | Command::Storage { .. } => run_files(cli, node).await?,
        Command::Apps { .. } | Command::Mirror { .. } | Command::Watch { .. } => {
            run_mirror(cli, node).await?
        }
        Command::Mic { .. } | Command::Screen { .. } | Command::Webcam { .. } => run_share(cli, node).await?,
        Command::Texts
        | Command::IncomingCall { .. }
        | Command::Demo { .. }
        | Command::Play { .. }
        | Command::Photo { .. } => run_sample_phone(cli, node).await?,
        Command::Sms { .. } | Command::Call { .. } | Command::Contacts { .. } | Command::Calls { .. } => {
            run_texts_and_calls(cli, node).await?
        }
        Command::Notify { .. } => run_notify(cli, node).await?,
        Command::Run => watch(node, false).await?,
        Command::NotifyWhen { .. } => unreachable!("handled in main"),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
