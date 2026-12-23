// SPDX-License-Identifier: GPL-3.0-or-later
//! As a phone: sample conversations, a call, a photo and a song, one by one or all at once.

use crate::args::{Cli, Command};
use crate::events::watch;
use crate::pictures::{PHOTO, PHOTO_ID, sample_photos};
use crate::samples::{
    CALL, CALL_CONTROLS, CALL_NODE, TEXTS_NODE, TOGGLES_NODE, sample_call_log, sample_chat_notifications,
    sample_contacts, sample_texts, sample_toggles,
};
use crate::share::SCREEN_APPS;
use crate::targets::wait_until_online;
use crate::{node_power, with_base_caps};
use anyhow::{Context, Result, bail};
use g7link_core::{MediaAction, MediaPlayer, Node, Notification, NotificationAction, PowerLevel};

/// Media commands from paired devices, for `play`.
pub(super) static MEDIA_COMMANDS: std::sync::OnceLock<
    tokio::sync::mpsc::UnboundedSender<(MediaAction, Option<u64>)>,
> = std::sync::OnceLock::new();

pub(super) async fn run_sample_phone(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Texts => {
            if !cli.as_phone {
                bail!("texts are on phones: add --as-phone");
            }
            sample_texts(3);
            sample_contacts();
            sample_call_log();
            let _ = TEXTS_NODE.set(node.clone());
            let _ = CALL_NODE.set(node.clone());
            CALL_CONTROLS.store(true, std::sync::atomic::Ordering::Relaxed);
            let mut offers = cli.offers.clone();
            offers.extend(
                [
                    "notify.mirror",
                    "notify.reply",
                    g7link_core::SMS_READ,
                    g7link_core::SMS_SEND,
                    g7link_core::CALLS_STATE,
                    g7link_core::CALLS_CONTROL,
                    g7link_core::CALLS_IN_CALL,
                    g7link_core::CALLS_LOG,
                    g7link_core::CALLS_DIAL,
                    g7link_core::CONTACTS_READ,
                ]
                .map(str::to_owned),
            );
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            for n in sample_chat_notifications() {
                node.notification_posted(n).await;
            }
            println!("Sharing sample conversations, contacts, and calls with paired PCs.");
            watch(node, false).await?;
        }
        Command::IncomingCall { number, caller, basic, answered } => {
            if !cli.as_phone {
                bail!("calls are on phones: add --as-phone");
            }
            let _ = CALL_NODE.set(node.clone());
            let mut offers = cli.offers.clone();
            offers.extend([g7link_core::CALLS_STATE.to_owned(), g7link_core::CALLS_CONTROL.to_owned()]);
            CALL_CONTROLS.store(!*basic, std::sync::atomic::Ordering::Relaxed);
            if !*basic {
                offers.push(g7link_core::CALLS_IN_CALL.to_owned());
            }
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
            let call = g7link_core::CallState {
                id: now.to_string(),
                state: if *answered { "active" } else { "ringing" }.into(),
                incoming: true,
                number: Some(number.clone()),
                name: caller.clone(),
                photo: None,
                missed: false,
                since: answered.then_some(now),
                controls: (*answered && !*basic)
                    .then(|| g7link_core::CallControls { can_hold: true, ..Default::default() }),
            };
            *CALL.lock().unwrap() = Some(call.clone());
            node.call_changed(call).await.context("can't tell PCs")?;
            println!("Ringing on connected PCs (and on others when they connect).");
            watch(node, false).await?;
        }
        Command::Demo { call, art, photos, messages } => {
            if !cli.as_phone {
                bail!("the demo is a phone: add --as-phone");
            }
            sample_texts(*messages);
            sample_contacts();
            sample_call_log();
            sample_photos(*photos);
            let _ = TEXTS_NODE.set(node.clone());
            let _ = CALL_NODE.set(node.clone());
            let _ = TOGGLES_NODE.set(node.clone());
            CALL_CONTROLS.store(true, std::sync::atomic::Ordering::Relaxed);
            let mut offers = cli.offers.clone();
            offers.extend(
                [
                    "notify.mirror",
                    "notify.reply",
                    "notify.live",
                    "media.control",
                    "clip.write",
                    "clip.share",
                    g7link_core::SMS_READ,
                    g7link_core::SMS_SEND,
                    g7link_core::CALLS_STATE,
                    g7link_core::CALLS_CONTROL,
                    g7link_core::CALLS_IN_CALL,
                    g7link_core::CALLS_LOG,
                    g7link_core::CALLS_DIAL,
                    g7link_core::CONTACTS_READ,
                    g7link_core::PHOTOS_READ,
                    g7link_core::CAMERA_CAPTURE,
                    g7link_core::TOGGLES_READ,
                    g7link_core::TOGGLES_RINGER,
                    g7link_core::TOGGLES_VOLUME,
                    g7link_core::TOGGLES_FLASHLIGHT,
                    g7link_core::TOGGLES_DND,
                    g7link_core::TOGGLES_BRIGHTNESS,
                    g7link_core::STORAGE_READ,
                    g7link_core::STORAGE_WRITE,
                ]
                .map(str::to_owned),
            );
            if node_power(cli) == PowerLevel::Elevated {
                SCREEN_APPS.store(true, std::sync::atomic::Ordering::Relaxed);
                offers.extend(
                    [
                        g7link_core::TOGGLES_WIFI,
                        g7link_core::TOGGLES_BLUETOOTH,
                        g7link_core::MIRROR_CAPTURE,
                        g7link_core::MIRROR_INPUT,
                        g7link_core::MIRROR_VIRTUAL_DISPLAY,
                    ]
                    .map(str::to_owned),
                );
            }
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let _ = node.toggles_changed(sample_toggles()).await;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
            let samples = [
                ("Messages", "Sam Rivera", "Are we still on for dinner tonight?", true),
                ("Calendar", "Design review", "Today 15:30 · Room 4", false),
                (
                    "Gmail",
                    "Alex Chen",
                    "Photos from Saturday: here they are, plus the ones from the lake",
                    false,
                ),
            ];
            for (i, (app, title, text, reply)) in samples.into_iter().enumerate() {
                let mut actions = vec![NotificationAction {
                    id: "read".into(),
                    title: "Mark as read".into(),
                    reply: false,
                }];
                if reply {
                    actions.insert(
                        0,
                        NotificationAction { id: "reply".into(), title: "Reply".into(), reply: true },
                    );
                }
                node.notification_posted(Notification {
                    key: format!("demo|{i}"),
                    app: format!("dev.g7link.demo.{}", app.to_lowercase()),
                    app_name: app.into(),
                    title: Some(title.into()),
                    text: Some(text.into()),
                    sub: None,
                    when: now - 7 * 60_000 * i as i64,
                    actions,
                    silent: true,
                    ongoing: false,
                    icon: None,
                    image: None,
                    live: None,
                    conversation: None,
                })
                .await;
            }
            for n in sample_chat_notifications() {
                node.notification_posted(n).await;
            }
            if *call {
                let call = g7link_core::CallState {
                    id: now.to_string(),
                    state: "active".into(),
                    incoming: true,
                    number: Some("+15550144".into()),
                    name: Some("Sam Rivera".into()),
                    photo: None,
                    missed: false,
                    since: Some(now - 83_000),
                    controls: Some(g7link_core::CallControls { can_hold: true, ..Default::default() }),
                };
                *CALL.lock().unwrap() = Some(call.clone());
                node.call_changed(call).await.context("can't tell PCs")?;
            }
            println!("Showing sample content to paired PCs.");
            play(node, "Golden Hour Drive", "Lumen Coast", "Music", 215, art.as_deref()).await?;
        }
        Command::Play { title, artist, app, length, art } => {
            let mut offers = cli.offers.clone();
            offers.push("media.control".into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            play(node, title, artist, app, *length, art.as_deref()).await?;
        }
        Command::Photo { path, preview } => {
            if !cli.as_phone {
                bail!("photos come from phones: add --as-phone");
            }
            let thumb =
                preview.as_deref().map(std::fs::read).transpose().context("can't read the preview")?;
            let size = std::fs::metadata(path).context("can't read the picture")?.len();
            let _ = PHOTO.set(path.clone());
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::PHOTOS_READ.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            // Only connected PCs hear of it.
            let first = node.paired_devices()?.first().map(|d| d.id).context("pair with a PC first")?;
            wait_until_online(node, first).await?;
            let name = g7link_core::safe_file_name(&path.to_string_lossy());
            let taken = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64;
            node.photo_taken(g7link_core::Photo {
                id: PHOTO_ID.into(),
                screenshot: name.to_ascii_lowercase().contains("screenshot"),
                name,
                size,
                taken,
                thumb: thumb.unwrap_or_default(),
            })
            .await
            .context("can't announce it")?;
            println!("Announced to connected PCs that show photos.");
            watch(node, false).await?;
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}

/// A pretend player that follows the commands it gets.
async fn play(
    node: &Node,
    title: &str,
    artist: &str,
    app: &str,
    length: u64,
    art: Option<&std::path::Path>,
) -> Result<()> {
    let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
    let _ = MEDIA_COMMANDS.set(sender);
    let art = art.map(std::fs::read).transpose().context("can't read the artwork")?;
    let art_key = art.as_ref().map(|a| format!("{:x}", a.len()));
    let length = length * 1000;
    let mut track = 1u32;
    let mut position = 0u64;
    let mut playing = true;
    let mut since = std::time::Instant::now();
    let player = |track: u32, position: u64, playing: bool| MediaPlayer {
        id: "cli.player".into(),
        app: app.into(),
        title: Some(if track == 1 { title.to_owned() } else { format!("{title} ({track})") }),
        artist: Some(artist.into()),
        album: Some("G7 Link Test Album".into()),
        playing,
        duration: Some(length),
        position: Some(position),
        actions: ["play", "pause", "next", "previous", "seek"].map(String::from).to_vec(),
        art_key: art_key.clone(),
        art: art.clone(),
        rate_milli: None,
        age: None,
        art_full: None,
        icon: None,
        shuffle: None,
        repeat: None,
    };
    node.media_changed(vec![player(track, position, playing)]).await;
    println!("Playing \"{title}\". Paired devices can control it; Ctrl+C to stop.");
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                node.media_changed(Vec::new()).await;
                return Ok(());
            }
            Some((action, to)) = commands.recv() => {
                if playing {
                    position = (position + since.elapsed().as_millis() as u64).min(length);
                }
                since = std::time::Instant::now();
                match action {
                    MediaAction::Play => playing = true,
                    MediaAction::Pause => playing = false,
                    MediaAction::Next => { track += 1; position = 0; }
                    MediaAction::Previous => { track = track.saturating_sub(1).max(1); position = 0; }
                    MediaAction::Seek => position = to.unwrap_or(position).min(length),
                    MediaAction::Shuffle | MediaAction::Loop => {}
                }
                node.media_changed(vec![player(track, position, playing)]).await;
            }
        }
    }
}
