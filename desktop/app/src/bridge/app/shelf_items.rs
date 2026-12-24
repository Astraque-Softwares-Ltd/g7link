// SPDX-License-Identifier: GPL-3.0-or-later
//! What's on the Shelf: the latest files, pictures, links and texts, from everywhere
//! they're kept.

use super::{
    home::{home_store, refresh_shelf_photo_if_needed},
    shelf::resolve_shelf_device,
};
use crate::core_host;

/// A Unix time in milliseconds: the timeline keeps seconds, the phone's
/// photos and files' modified times milliseconds.
pub(super) fn unix_ms(ts: i64) -> i64 {
    // Seconds stay below this until the year 2286.
    if ts < 10_000_000_000 { ts.saturating_mul(1000) } else { ts }
}

pub(super) fn compute_shelf_items_json(current_device_idx: i32) -> String {
    use g7link_core::{ClipboardItemKind, Direction, TimelineKind, TimelineQuery, TransferState};

    let (device_opt, device_name, online) = resolve_shelf_device(current_device_idx);
    let node = core_host::node();

    let mut latest_photo: Option<serde_json::Value> = None;
    let mut latest_photo_ts: i64 = -1;
    let mut latest_screenshot: Option<serde_json::Value> = None;
    let mut latest_screenshot_ts: i64 = -1;

    // 1. Check HOME_SUMMARY for the active phone (and trigger a one-shot fetch if needed while Shelf is open).
    if let Some(dev) = device_opt {
        let summary = home_store(|s| s.devices.get(&dev).cloned());
        match summary {
            Some(d) if d.photo_loaded => {
                if !d.photo_id.is_empty() {
                    let thumb_p = crate::photos::thumb_path(dev, &d.photo_id);
                    let thumb_url = if !d.photo_thumb.is_empty() {
                        d.photo_thumb.clone()
                    } else if thumb_p.exists() {
                        crate::icons::file_url(&thumb_p)
                    } else {
                        String::new()
                    };
                    let obj = serde_json::json!({
                        "id": d.photo_id,
                        "name": d.photo_name,
                        "date": d.photo_date,
                        "thumbUrl": thumb_url,
                        "localPath": "",
                    });
                    if d.photo_is_screenshot {
                        latest_screenshot = Some(obj);
                        latest_screenshot_ts = unix_ms(d.photo_date);
                    } else {
                        latest_photo = Some(obj);
                        latest_photo_ts = unix_ms(d.photo_date);
                    }
                }
            }
            _ if online => {
                refresh_shelf_photo_if_needed(dev, false);
            }
            _ => {}
        }
    }

    // 2. Check Timeline photo entries (saved photos / screenshots on disk).
    if let Some(ref n) = node
        && let Ok(page) = n.timeline_page(&TimelineQuery {
            kind: Some(TimelineKind::Photo),
            device: device_opt,
            limit: 25,
            ..Default::default()
        })
    {
        for entry in page.entries {
            let first_target = entry.target.lines().next().unwrap_or("").trim();
            if first_target.is_empty() {
                continue;
            }
            let path = std::path::PathBuf::from(first_target);
            if !path.exists() {
                continue;
            }
            let name = path.file_name().and_then(|f| f.to_str()).unwrap_or(&entry.title).to_owned();
            let lower_title = entry.title.to_ascii_lowercase();
            let lower_name = name.to_ascii_lowercase();
            let is_shot = lower_title.contains("screenshot")
                || lower_name.contains("screenshot")
                || entry.detail.to_ascii_lowercase().contains("screenshot");
            let obj = serde_json::json!({
                "id": path.to_string_lossy(),
                "name": name,
                "date": entry.timestamp,
                "thumbUrl": crate::icons::file_url(&path),
                "localPath": path.to_string_lossy(),
            });
            let ts = unix_ms(entry.timestamp);
            if is_shot {
                if ts >= latest_screenshot_ts {
                    latest_screenshot_ts = ts;
                    latest_screenshot = Some(obj);
                }
            } else if ts >= latest_photo_ts {
                latest_photo_ts = ts;
                latest_photo = Some(obj);
            }
        }
    }

    // 3. Scan Downloads/G7Link for mirror screenshots ("Screenshot ...") and saved photos.
    let dl_dir = core_host::downloads_dir();
    let mut dl_files: Vec<(i64, u64, std::path::PathBuf, String)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dl_dir) {
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            let ts = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64);
            dl_files.push((ts, meta.len(), p, name));
        }
    }
    dl_files.sort_by_key(|f| std::cmp::Reverse(f.0));

    for (ts, _, p, name) in &dl_files {
        let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let is_shot = name.to_ascii_lowercase().contains("screenshot");
        if is_shot && *ts > latest_screenshot_ts {
            latest_screenshot_ts = *ts;
            latest_screenshot = Some(serde_json::json!({
                "id": p.to_string_lossy(),
                "name": name,
                "date": *ts,
                "thumbUrl": crate::icons::file_url(p),
                "localPath": p.to_string_lossy(),
            }));
        } else if !is_shot && *ts > latest_photo_ts {
            latest_photo_ts = *ts;
            latest_photo = Some(serde_json::json!({
                "id": p.to_string_lossy(),
                "name": name,
                "date": *ts,
                "thumbUrl": crate::icons::file_url(p),
                "localPath": p.to_string_lossy(),
            }));
        }
    }

    // 4. Current clip (from encrypted local clipboard history, or the live clipboard as a fallback).
    let current_clip = if let Some(entry) =
        node.as_ref().and_then(|n| n.clipboard_history(None).into_iter().next())
    {
        let (kind, image_data_url) = match entry.kind {
            ClipboardItemKind::Text => ("text", String::new()),
            ClipboardItemKind::Image => {
                ("image", crate::clipboard::thumb_for_clip(&entry.id).unwrap_or_default())
            }
        };
        serde_json::json!({
            "id": entry.id,
            "kind": kind,
            "text": entry.text,
            "imageDataUrl": image_data_url,
            "deviceName": entry.device_name,
            "localPath": "",
        })
    } else {
        match crate::sys::clipboard::read() {
            crate::sys::clipboard::Clip::Text { text: t, .. } if !t.trim().is_empty() => serde_json::json!({
                "id": "",
                "kind": "text",
                "text": t,
                "imageDataUrl": "",
                "deviceName": "This PC",
                "localPath": "",
            }),
            _ => serde_json::Value::Null,
        }
    };

    // 5. Recent received files (up to 5 existing files on disk).
    let mut recent_files: Vec<serde_json::Value> = Vec::new();
    let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut add_file =
        |recent_files: &mut Vec<serde_json::Value>, path: &std::path::Path, dev_label: &str| {
            if recent_files.len() >= 5 || !path.exists() || !path.is_file() {
                return;
            }
            let path_str = path.to_string_lossy().into_owned();
            let key = path_str.to_ascii_lowercase();
            if !seen_paths.insert(key) {
                return;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("File").to_owned();
            let size = std::fs::metadata(path).map_or(0, |m| m.len());
            recent_files.push(serde_json::json!({
                "name": name,
                "path": path_str,
                "size": size,
                "deviceName": dev_label,
            }));
        };

    let transfer_files: Vec<(std::path::PathBuf, String)> = core_host::host().hub.read(|s| {
        let mut out = Vec::new();
        for tv in &s.transfers {
            if tv.transfer.direction == Direction::Incoming
                && let TransferState::Done { ref saved } = tv.transfer.state
            {
                let dname = s.name_of(&tv.transfer.device).unwrap_or_else(|| "Phone".into());
                for p in saved {
                    out.push((p.clone(), dname.clone()));
                }
            }
        }
        out
    });
    for (p, dname) in &transfer_files {
        add_file(&mut recent_files, p, dname);
    }

    if recent_files.len() < 5
        && let Some(ref n) = node
        && let Ok(page) = n.timeline_page(&TimelineQuery {
            kind: Some(TimelineKind::File),
            limit: 20,
            ..Default::default()
        })
    {
        for entry in page.entries {
            for line in entry.target.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    add_file(&mut recent_files, std::path::Path::new(trimmed), &entry.device_name);
                }
            }
        }
    }

    for (_, _, p, _) in &dl_files {
        if recent_files.len() >= 5 {
            break;
        }
        add_file(&mut recent_files, p, if device_name.is_empty() { "Phone" } else { &device_name });
    }

    serde_json::json!({
        "hasDevice": device_opt.is_some(),
        "deviceId": device_opt.map(|d| d.to_string()).unwrap_or_default(),
        "deviceName": device_name,
        "online": online,
        "latestPhoto": latest_photo.unwrap_or(serde_json::Value::Null),
        "latestScreenshot": latest_screenshot.unwrap_or(serde_json::Value::Null),
        "currentClip": current_clip,
        "recentFiles": recent_files,
    })
    .to_string()
}
