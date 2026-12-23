// SPDX-License-Identifier: GPL-3.0-or-later
//! As a phone: a notification with its live parts, and what the PC does with it.

use std::time::Duration;

use crate::args::{Cli, Command};
use crate::events::watch;
use crate::targets::wait_until_online;
use crate::{node_power, with_base_caps};
use anyhow::{Context, Result, bail};
use g7link_core::{
    LivePoint, LiveSegment, Node, Notification, NotificationAction, NotificationLive, notify_limits,
};

pub(super) async fn run_notify(cli: &Cli, node: &Node) -> Result<()> {
    match &cli.command {
        Command::Notify {
            title,
            text,
            app,
            key,
            reply,
            silent,
            ongoing,
            image,
            also,
            progress,
            indeterminate,
            chip,
            segments,
            points,
            chronometer,
            countdown,
            updates,
            remove,
        } => {
            let image = image.as_deref().map(std::fs::read).transpose().context("can't read the picture")?;
            if !cli.as_phone {
                bail!("notifications come from phones: add --as-phone");
            }
            let live = build_cli_live(
                progress.as_deref(),
                *indeterminate,
                chip.as_deref(),
                segments.as_deref(),
                points.as_deref(),
                *chronometer,
                *countdown,
                updates,
            )?;
            let update_steps: Vec<(u64, u32)> =
                updates.iter().map(|s| parse_update_step(s)).collect::<Result<_>>()?;
            let mut offers = cli.offers.clone();
            offers.extend(["notify.mirror".to_owned(), "notify.reply".to_owned(), "notify.live".to_owned()]);
            node.update_power(node_power(cli), with_base_caps(offers)).await;
            let now_ms =
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
            let when = match countdown {
                Some(secs) => now_ms + (*secs as i64) * 1000,
                None => now_ms,
            };
            let note_key = key.clone().unwrap_or_else(|| {
                if live.is_some() || *remove { "cli|live".to_owned() } else { format!("cli|{now_ms}") }
            });
            if let Some(first) = node.paired_devices()?.first() {
                let _ = tokio::time::timeout(Duration::from_secs(3), wait_until_online(node, first.id)).await;
            }
            if *remove && title.is_none() && text.is_none() && update_steps.is_empty() {
                node.notification_removed(note_key.clone()).await;
                tokio::time::sleep(Duration::from_millis(300)).await;
                println!("Removed notification {note_key}.");
                return Ok(());
            }
            let mut actions =
                vec![NotificationAction { id: "read".into(), title: "Mark as read".into(), reply: false }];
            if *reply {
                actions
                    .insert(0, NotificationAction { id: "reply".into(), title: "Reply".into(), reply: true });
            }
            let base_note = Notification {
                key: note_key.clone(),
                app: "dev.g7link.cli".into(),
                app_name: app.clone(),
                title: title.clone(),
                text: text.clone(),
                sub: None,
                when,
                actions,
                silent: *silent,
                ongoing: *ongoing,
                icon: None,
                image,
                live: live.clone(),
                conversation: None,
            };
            node.notification_posted(base_note.clone()).await;
            for (i, extra) in also.iter().enumerate() {
                let mut parts = extra.splitn(3, '|');
                let (Some(app), Some(title), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
                    bail!("--also takes \"App|Title|Text\"");
                };
                node.notification_posted(Notification {
                    key: format!("cli|{now_ms}|{i}"),
                    app: format!("dev.g7link.cli.{i}"),
                    app_name: app.into(),
                    title: Some(title.into()),
                    text: Some(text.into()),
                    sub: None,
                    when: now_ms - 60_000 * (i as i64 + 1),
                    actions: Vec::new(),
                    silent: true,
                    ongoing: false,
                    icon: None,
                    image: None,
                    live: None,
                    conversation: None,
                })
                .await;
            }
            if !update_steps.is_empty() || *remove {
                let updater = node.clone();
                let remove_after = *remove;
                let base_live = live.unwrap_or_else(|| NotificationLive {
                    v: notify_limits::LIVE_VERSION,
                    progress: Some(0),
                    max: Some(100),
                    indeterminate: false,
                    chip: None,
                    segments: Vec::new(),
                    points: Vec::new(),
                    chronometer: false,
                    countdown: false,
                });
                tokio::spawn(async move {
                    let mut prev_ms = 0u64;
                    for (delay_ms, prog) in update_steps {
                        // Each delay counts from the start, so one no later than the last is due now.
                        let wait_ms = delay_ms.saturating_sub(prev_ms);
                        prev_ms = delay_ms;
                        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                        let mut next_note = base_note.clone();
                        let mut next_live = base_live.clone();
                        next_live.progress = Some(prog);
                        if next_live.max.is_none() {
                            next_live.max = Some(100);
                        }
                        next_live.indeterminate = false;
                        next_note.live = next_live.sanitized();
                        updater.notification_posted(next_note).await;
                    }
                    if remove_after {
                        if prev_ms > 0 {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                        }
                        updater.notification_removed(note_key).await;
                    }
                });
            }
            println!("Notification sent to connected PCs (and to others when they connect).");
            watch(node, false).await?;
        }
        _ => unreachable!("handled in run"),
    }
    Ok(())
}

pub(super) fn parse_progress(s: &str) -> Result<(u32, u32)> {
    let (cur, max) = s.split_once('/').with_context(|| format!("--progress takes <cur>/<max>, got {s:?}"))?;
    let cur: u32 = cur.trim().parse().with_context(|| format!("invalid progress value: {cur:?}"))?;
    let max: u32 = max.trim().parse().with_context(|| format!("invalid progress max: {max:?}"))?;
    if max == 0 {
        bail!("--progress max must be at least 1");
    }
    Ok((cur.min(max), max))
}

pub(super) fn parse_hex_color(s: &str) -> Result<u32> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("color must be #RRGGBB (6 hex digits), got {s:?}");
    }
    Ok(u32::from_str_radix(hex, 16)?)
}

pub(super) fn parse_segments(s: &str) -> Result<Vec<LiveSegment>> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (len_str, color) = match part.split_once(':') {
            Some((l, c)) => (l, Some(parse_hex_color(c)?)),
            None => (part, None),
        };
        let length: u32 =
            len_str.trim().parse().with_context(|| format!("invalid segment length: {len_str:?}"))?;
        if length == 0 {
            bail!("segment length must be greater than 0");
        }
        out.push(LiveSegment { length, color });
    }
    if out.is_empty() {
        bail!("--segments requires at least one segment");
    }
    Ok(out)
}

pub(super) fn parse_points(s: &str) -> Result<Vec<LivePoint>> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (pos_str, color) = match part.split_once(':') {
            Some((p, c)) => (p, Some(parse_hex_color(c)?)),
            None => (part, None),
        };
        let position: u32 =
            pos_str.trim().parse().with_context(|| format!("invalid point position: {pos_str:?}"))?;
        out.push(LivePoint { position, color });
    }
    if out.is_empty() {
        bail!("--points requires at least one point");
    }
    Ok(out)
}

pub(super) fn parse_update_step(s: &str) -> Result<(u64, u32)> {
    let (delay_str, prog_str) =
        s.split_once(':').with_context(|| format!("--update takes <delay-ms>:<progress>, got {s:?}"))?;
    let delay_ms: u64 =
        delay_str.trim().parse().with_context(|| format!("invalid update delay in ms: {delay_str:?}"))?;
    let progress: u32 =
        prog_str.trim().parse().with_context(|| format!("invalid update progress: {prog_str:?}"))?;
    Ok((delay_ms, progress))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_cli_live(
    progress: Option<&str>,
    indeterminate: bool,
    chip: Option<&str>,
    segments: Option<&str>,
    points: Option<&str>,
    chronometer: bool,
    countdown: Option<u64>,
    updates: &[String],
) -> Result<Option<NotificationLive>> {
    let has_any = progress.is_some()
        || indeterminate
        || chip.is_some()
        || segments.is_some()
        || points.is_some()
        || chronometer
        || countdown.is_some()
        || !updates.is_empty();
    if !has_any {
        return Ok(None);
    }
    let segments = match segments {
        Some(s) => parse_segments(s)?,
        None => Vec::new(),
    };
    let points = match points {
        Some(p) => parse_points(p)?,
        None => Vec::new(),
    };
    let seg_total: u32 = segments.iter().map(|s| s.length).sum();
    let (prog, max) = if let Some(p) = progress {
        let (c, m) = parse_progress(p)?;
        (Some(c), Some(if seg_total > 0 { seg_total } else { m }))
    } else if seg_total > 0 {
        (Some(0), Some(seg_total))
    } else if !updates.is_empty() && !indeterminate {
        (Some(0), Some(100))
    } else {
        (None, None)
    };
    let chrono = chronometer || countdown.is_some();
    let cd = countdown.is_some();
    Ok(NotificationLive {
        v: notify_limits::LIVE_VERSION,
        progress: prog,
        max,
        indeterminate,
        chip: chip.map(str::to_owned),
        segments,
        points,
        chronometer: chrono,
        countdown: cd,
    }
    .sanitized())
}
