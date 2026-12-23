// SPDX-License-Identifier: GPL-3.0-or-later
//! Files, recordings, the clipboard, and a phone's photos and storage.

use std::{io::Write, path::PathBuf};

use anyhow::{Context, Result, bail};
use g7link_core::{DeviceId, Node, NodeEvent, TransferState};
use tokio::sync::broadcast::error::RecvError;

use crate::action_args::{PhotosArg, StorageArg};
use crate::args::{Cli, Command};
use crate::events::{clock, watch};
use crate::sound::sample_m4a;
use crate::targets::{resolve, resolve_send_target, wait_until_online};
use crate::{node_power, with_base_caps};

/// A temporary name of our own: a new file or folder never takes over
/// something already there (such as a link someone else planted).
fn temp_name(prefix: &str, n: u32) -> String {
    let nanos =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{prefix}-{}-{nanos}-{n}", std::process::id())
}

pub(super) fn write_new_temp(prefix: &str, extension: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    for n in 0.. {
        let path = std::env::temp_dir().join(format!("{}.{extension}", temp_name(prefix, n)));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 16 => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub(super) fn new_temp_dir(prefix: &str) -> std::io::Result<PathBuf> {
    for n in 0.. {
        let path = std::env::temp_dir().join(temp_name(prefix, n));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 16 => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub(super) async fn run_files(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Send { device, files, open } => {
            let (id, is_localsend) = resolve_send_target(node, device, cli.localsend_port).await?;
            if !is_localsend {
                wait_until_online(node, id).await?;
            }
            send_files(node, id, files, *open).await?;
        }
        Command::Record { device, duration, file, markers } => {
            if !cli.as_phone {
                bail!("voice recordings are sent by phones: add --as-phone");
            }
            let parsed_markers: Vec<g7link_core::RecordingMarker> =
                markers.iter().map(|s| parse_recording_marker(s)).collect::<Result<Vec<_>>>()?;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            send_recording(node, id, *duration, file.as_deref(), parsed_markers).await?;
        }
        Command::Clip { device, text, image } => {
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            match (text, image) {
                (_, Some(path)) => {
                    let mime = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) {
                        Some(e) if e == "png" => "image/png",
                        Some(e) if e == "jpg" || e == "jpeg" => "image/jpeg",
                        _ => anyhow::bail!("only PNG and JPEG images can go on the clipboard"),
                    };
                    let bytes =
                        std::fs::read(path).with_context(|| format!("can't read {}", path.display()))?;
                    node.send_clipboard_image(id, mime.into(), bytes).await.context("clipboard failed")?;
                }
                (Some(text), None) => {
                    node.send_clipboard(id, text.clone()).await.context("clipboard failed")?
                }
                (None, None) => unreachable!("clap requires text or --image"),
            }
            println!("Sent.");
        }
        Command::Photos { device: None, .. } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::PHOTOS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            watch(node, true).await?;
        }
        Command::Photos { device: Some(device), action } => {
            let mut offers = cli.offers.clone();
            offers.push(g7link_core::PHOTOS_SHOW.into());
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let id = resolve(node, device)?;
            wait_until_online(node, id).await?;
            match action.as_ref().unwrap_or(&PhotosArg::List { album: None, before: None, limit: 30 }) {
                PhotosArg::Albums => {
                    for a in node.photo_albums(id).await.context("can't list albums")? {
                        println!(
                            "{:<24} {:>5}  {} (cover {})",
                            a.id,
                            a.count,
                            a.name,
                            a.cover.as_deref().unwrap_or("-")
                        );
                    }
                }
                PhotosArg::List { album, before, limit } => {
                    for item in node
                        .photo_list(id, album.clone(), before.clone(), *limit)
                        .await
                        .context("can't list photos")?
                    {
                        let dim = if item.width > 0 && item.height > 0 {
                            format!(" {}x{}", item.width, item.height)
                        } else {
                            String::new()
                        };
                        let dur = item
                            .duration
                            .map(|ms| format!(" video {}", clock(u64::from(ms))))
                            .unwrap_or_default();
                        let alb = item.album.map(|a| format!(" [{a}]")).unwrap_or_default();
                        println!(
                            "{:<18} {:>9} B  {}  {}{}{}{}",
                            item.id, item.size, item.date, item.name, dim, dur, alb
                        );
                    }
                }
                PhotosArg::Thumbs { ids, out } => {
                    let dir = out.clone().unwrap_or_else(|| PathBuf::from("."));
                    std::fs::create_dir_all(&dir).context("can't create output directory")?;
                    let thumbs =
                        node.photo_thumbs(id, ids.clone()).await.context("can't fetch thumbnails")?;
                    for t in thumbs {
                        let safe = t.id.replace([':', '/', '\\'], "-");
                        let path = dir.join(format!("{safe}.jpg"));
                        std::fs::write(&path, &t.data).context("can't write thumbnail")?;
                        println!("{} ({} B) -> {}", t.id, t.data.len(), path.display());
                    }
                }
                PhotosArg::Get { ids } => {
                    let mut events = node.events();
                    let transfer_id =
                        node.fetch_photos(id, ids.clone()).await.context("can't download photos")?;
                    loop {
                        match events.recv().await {
                            Ok(NodeEvent::Transfer(t)) if t.id == transfer_id => match t.state {
                                TransferState::Done { saved } => {
                                    for path in saved {
                                        println!("{}", path.display());
                                    }
                                    break;
                                }
                                TransferState::Failed(why) => bail!("download failed: {why:?}"),
                                TransferState::Cancelled => bail!("download cancelled"),
                                _ => {}
                            },
                            Ok(_) | Err(RecvError::Lagged(_)) => {}
                            Err(RecvError::Closed) => bail!("node stopped"),
                        }
                    }
                }
            }
        }
        Command::Storage { device, at, action } => {
            let id = resolve(node, device)?;
            if !at.is_empty() {
                node.add_known_addrs(id, at);
            }
            wait_until_online(node, id).await?;
            match action {
                StorageArg::Ls { path } => {
                    let entries = node
                        .storage_list(id, path.clone())
                        .await
                        .with_context(|| format!("failed to list {path:?}"))?;
                    if entries.is_empty() {
                        println!("(empty)");
                    }
                    for e in entries {
                        if e.is_dir {
                            println!("dir        {:>10}  {}/", "-", e.name);
                        } else {
                            println!("file  {:>10} B  {}", e.size, e.name);
                        }
                    }
                }
                StorageArg::Get { remote, local, offset, length } => {
                    let out = match local {
                        Some(p) => p.clone(),
                        None => {
                            let file_name = remote.rsplit('/').next().unwrap_or(remote.as_str());
                            if file_name.is_empty() {
                                bail!("specify a file path on the phone");
                            }
                            PathBuf::from(file_name)
                        }
                    };
                    let (_meta, bytes) = node
                        .storage_read(id, remote.clone(), *offset, *length)
                        .await
                        .with_context(|| format!("failed to read {remote:?}"))?;
                    std::fs::write(&out, &bytes)
                        .with_context(|| format!("failed to write {}", out.display()))?;
                    println!("Saved {} ({} bytes).", out.display(), bytes.len());
                }
                StorageArg::Put { local, remote } => {
                    let done = node
                        .storage_write(id, remote.clone(), local)
                        .await
                        .with_context(|| format!("failed to upload {} -> {remote}", local.display()))?;
                    println!("Uploaded {remote} ({} bytes).", done.size);
                }
                StorageArg::Mkdir { path } => {
                    node.storage_mkdir(id, path.clone())
                        .await
                        .with_context(|| format!("failed to create folder {path:?}"))?;
                    println!("Created {path}/");
                }
                StorageArg::Rm { path, unconfirmed } => {
                    node.storage_delete(id, path.clone(), !*unconfirmed)
                        .await
                        .with_context(|| format!("failed to delete {path:?}"))?;
                    println!("Deleted {path}");
                }
                StorageArg::Mv { from, to } => {
                    node.storage_rename(id, from.clone(), to.clone())
                        .await
                        .with_context(|| format!("failed to rename {from:?} -> {to:?}"))?;
                    println!("Renamed {from} -> {to}");
                }
            }
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}

/// Sends files and shows progress until they've arrived.
async fn send_files(node: &Node, device: DeviceId, paths: &[PathBuf], open: bool) -> Result<()> {
    let mut events = node.events();
    let files = g7link_core::outgoing_paths(paths).context("can't read what to send")?;
    let id = if open {
        node.send_handoff_files(device, files).await.context("can't send")?
    } else {
        node.send_files(device, files).await.context("can't send")?
    };
    wait_for_outgoing_transfer(&mut events, &id).await
}

fn parse_recording_marker(s: &str) -> Result<g7link_core::RecordingMarker> {
    let (ms_str, label) = match s.split_once(':') {
        Some((ms, l)) => (ms, Some(l.trim()).filter(|l| !l.is_empty()).map(str::to_owned)),
        None => (s, None),
    };
    let at_ms: u64 =
        ms_str.trim().parse().with_context(|| format!("invalid marker timestamp in ms: {ms_str:?}"))?;
    Ok(g7link_core::RecordingMarker { at_ms, label })
}

async fn send_recording(
    node: &Node,
    device: DeviceId,
    duration_secs: u32,
    file: Option<&std::path::Path>,
    markers: Vec<g7link_core::RecordingMarker>,
) -> Result<()> {
    let mut events = node.events();
    let (name, path, cleanup) = match file {
        Some(p) => (g7link_core::safe_file_name(&p.to_string_lossy()), p.to_path_buf(), false),
        None => {
            let tmp = write_new_temp("g7link-recording", "m4a", &sample_m4a(duration_secs))
                .context("can't write temporary M4A recording")?;
            ("Recording.m4a".to_owned(), tmp, true)
        }
    };
    let outgoing =
        g7link_core::OutgoingFile { name, folder: None, source: g7link_core::FileSource::Path(path.clone()) };
    let marker_count = markers.len();
    let id = node.send_recording(device, outgoing, markers).await.context("can't send recording")?;
    let res = wait_for_outgoing_transfer(&mut events, &id).await;
    if cleanup {
        let _ = std::fs::remove_file(&path);
    }
    res?;
    if marker_count > 0 {
        println!("Sent voice recording with {marker_count} marker(s).");
    } else {
        println!("Sent voice recording.");
    }
    Ok(())
}

async fn wait_for_outgoing_transfer(
    events: &mut tokio::sync::broadcast::Receiver<NodeEvent>,
    id: &str,
) -> Result<()> {
    loop {
        match events.recv().await {
            Ok(NodeEvent::Transfer(t)) if t.id == id => match t.state {
                TransferState::Done { .. } => {
                    println!("\rSent {} file(s), {} bytes.          ", t.files, t.total);
                    return Ok(());
                }
                TransferState::Failed(why) => bail!("transfer failed: {why:?}"),
                TransferState::Cancelled => bail!("transfer cancelled"),
                TransferState::Requested | TransferState::Waiting => {
                    print!("\rWaiting for the device…          ")
                }
                TransferState::Paused => {
                    let percent = (t.done * 100).checked_div(t.total).unwrap_or(100);
                    print!("\rPaused at {percent}%…          ");
                }
                TransferState::Running => {
                    let percent = (t.done * 100).checked_div(t.total).unwrap_or(100);
                    print!("\rSending… {percent}%          ");
                }
            },
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => bail!("node stopped"),
        }
        std::io::stdout().flush()?;
    }
}
