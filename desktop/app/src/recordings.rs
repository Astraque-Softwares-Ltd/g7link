// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice recordings received from a paired phone (docs/protocol/recorder.md):
//! naming by date and time without overwriting, optional Media Foundation
//! conversion (`M4A` kept as recorded, `MP3`, `WAV`, or `FLAC`), marker sidecar
//! files (`<stem>.markers.txt`), and the desktop notification on completion.

#![allow(unsafe_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Instant, SystemTime},
};

use g7link_core::{RecordingMarker, Transfer, TransferState};

use crate::{
    core_host,
    i18n::tr,
    settings::{RecordingFormat, Settings},
    sys::toast::{self, Toast},
    transfers::{ACTION_OPEN, ACTION_SHOW, TOAST_GROUP},
};

mod convert;
mod m4a;
#[cfg(test)]
mod tests;

use convert::convert_audio;

#[derive(Debug, Default)]
struct RuntimeConfig {
    folder: Option<PathBuf>,
    format: RecordingFormat,
    updated_at: Option<SystemTime>,
}

static CONFIG: Mutex<RuntimeConfig> =
    Mutex::new(RuntimeConfig { folder: None, format: RecordingFormat::M4a, updated_at: None });

/// Initializes the in-memory recording preferences from loaded settings.
pub fn init(settings: &Settings) {
    let mut cfg = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    cfg.folder = settings.recordings_folder.clone();
    cfg.format = settings.recordings_format;
    cfg.updated_at = Some(SystemTime::now());
}

pub fn set_folder(folder: Option<PathBuf>) {
    let mut cfg = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    cfg.folder = folder;
    cfg.updated_at = Some(SystemTime::now());
}

pub fn set_format(format: RecordingFormat) {
    let mut cfg = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    cfg.format = format;
    cfg.updated_at = Some(SystemTime::now());
}

/// Default folder: `Documents\G7Link Recordings`.
pub fn default_folder() -> PathBuf {
    dirs::document_dir()
        .unwrap_or_else(|| core_host::host().data_dir.join("recordings"))
        .join("G7Link Recordings")
}

/// The folder where recordings go right now (`configured` if set, otherwise
/// `Documents\G7Link Recordings`).
pub fn effective_folder(configured: Option<&Path>) -> PathBuf {
    configured.filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(default_folder)
}

fn active_config() -> (PathBuf, RecordingFormat) {
    let data_dir = &core_host::host().data_dir;
    let settings_path = data_dir.join("desktop-settings.json");
    let disk_mtime = fs::metadata(&settings_path).and_then(|m| m.modified()).ok();
    let cfg = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    let disk_is_newer = match (disk_mtime, cfg.updated_at) {
        (Some(m), Some(u)) => m > u,
        (Some(_), None) => true,
        _ => false,
    };
    let (folder, format) = (cfg.folder.clone(), cfg.format);
    drop(cfg);
    if disk_is_newer && let Ok(saved) = Settings::read(data_dir) {
        return (effective_folder(saved.recordings_folder.as_deref()), saved.recordings_format);
    }
    (effective_folder(folder.as_deref()), format)
}

/// Formats a recording's base name (`Recording 2026-10-07 14.32`).
pub fn format_recording_stem(year: u16, month: u16, day: u16, hour: u16, minute: u16) -> String {
    format!("Recording {year:04}-{month:02}-{day:02} {hour:02}.{minute:02}")
}

pub fn current_recording_stem() -> String {
    // SAFETY: `libc::time` and `libc::localtime_r` are thread-safe POSIX calls
    // operating on stack-allocated `time_t` and `tm` values.
    unsafe {
        let mut t: libc::time_t = 0;
        libc::time(&mut t);
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&t, &mut tm);
        format_recording_stem(
            (tm.tm_year + 1900) as u16,
            (tm.tm_mon + 1) as u16,
            tm.tm_mday as u16,
            tm.tm_hour as u16,
            tm.tm_min as u16,
        )
    }
}

/// The name the phone gave a recording (`Recording 2026-10-07 14.32`, from
/// when it started), so one that waited for the PC keeps its own time.
/// `None` for anything else.
pub fn stem_from_phone(name: &str) -> Option<String> {
    let stem = Path::new(name).file_stem()?.to_str()?;
    // The phone's own " (2)" for two in a minute goes; this folder numbers its own.
    let stem = stem.rsplit_once(" (").filter(|(_, n)| n.ends_with(')')).map_or(stem, |(s, _)| s);
    let time = stem.strip_prefix("Recording ")?;
    let ok = time.len() == "2026-10-07 14.32".len()
        && time.chars().enumerate().all(|(i, c)| match i {
            4 | 7 => c == '-',
            10 => c == ' ',
            13 => c == '.',
            _ => c.is_ascii_digit(),
        });
    ok.then(|| stem.to_owned())
}

/// Picks `dir/<stem>.<ext>`, or `dir/<stem> (2).<ext>` and so on if either the
/// audio file or its `.markers.txt` companion already exists. Never overwrites.
pub fn unique_recording_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let ext = ext.trim_start_matches('.');
    let first = dir.join(format!("{stem}.{ext}"));
    let first_markers = dir.join(format!("{stem}.markers.txt"));
    if !first.exists() && !first_markers.exists() {
        return first;
    }
    (2..)
        .map(|n| {
            let candidate_stem = format!("{stem} ({n})");
            (dir.join(format!("{candidate_stem}.{ext}")), dir.join(format!("{candidate_stem}.markers.txt")))
        })
        .find(|(audio, markers)| !audio.exists() && !markers.exists())
        .map(|(audio, _)| audio)
        .unwrap_or_else(|| first)
}

/// Companion marker file path next to `audio_path` (`<stem>.markers.txt`).
pub fn markers_path_for(audio_path: &Path) -> PathBuf {
    let stem = audio_path.file_stem().and_then(|s| s.to_str()).unwrap_or("Recording");
    audio_path.with_file_name(format!("{stem}.markers.txt"))
}

/// Formats recording markers as human-readable lines (`MM:SS.mmm  <label>`).
pub fn format_markers(markers: &[RecordingMarker]) -> String {
    let mut out = String::new();
    for (i, m) in markers.iter().enumerate() {
        let ts = format_timestamp_ms(m.at_ms);
        match m.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            Some(label) => out.push_str(&format!("{ts}  {label}\n")),
            None => out.push_str(&format!("{ts}  Marker {}\n", i + 1)),
        }
    }
    out
}

fn format_timestamp_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let millis = ms % 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}.{millis:03}")
    } else {
        format!("{mins:02}:{secs:02}.{millis:03}")
    }
}

/// Moves or converts a received `.m4a` recording into `dest_dir` under `stem`
/// in `format`, falling back to keeping the original `.m4a` if conversion
/// fails, and writes `<stem>.markers.txt` when `markers` is non-empty.
pub fn save_received_recording(
    src_m4a: &Path,
    dest_dir: &Path,
    stem: &str,
    format: RecordingFormat,
    markers: &[RecordingMarker],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dest_dir)?;

    let final_path = match format {
        RecordingFormat::M4a => {
            let dest = unique_recording_path(dest_dir, stem, "m4a");
            move_file(src_m4a, &dest)?;
            dest
        }
        RecordingFormat::Mp3 | RecordingFormat::Wav | RecordingFormat::Flac => {
            let dest = unique_recording_path(dest_dir, stem, format.as_str());
            match convert_audio(src_m4a, &dest, format) {
                Ok(()) if dest.exists() && fs::metadata(&dest).is_ok_and(|m| m.len() > 0) => {
                    let _ = fs::remove_file(src_m4a);
                    dest
                }
                Ok(()) => {
                    let _ = fs::remove_file(&dest);
                    tracing::warn!(format = %format.as_str(), "converted audio was empty; keeping original .m4a");
                    let fallback = unique_recording_path(dest_dir, stem, "m4a");
                    move_file(src_m4a, &fallback)?;
                    fallback
                }
                Err(e) => {
                    let _ = fs::remove_file(&dest);
                    tracing::warn!(error = %e, format = %format.as_str(), "audio conversion failed; keeping original .m4a");
                    let fallback = unique_recording_path(dest_dir, stem, "m4a");
                    move_file(src_m4a, &fallback)?;
                    fallback
                }
            }
        }
    };

    if !markers.is_empty() {
        let markers_file = markers_path_for(&final_path);
        if let Err(e) = fs::write(&markers_file, format_markers(markers)) {
            tracing::warn!(error = %e, "can't write recording markers file");
        }
    }

    Ok(final_path)
}

fn move_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    fs::copy(src, dest)?;
    let _ = fs::remove_file(src);
    Ok(())
}

/// Handles a completed incoming voice recording transfer off the UI thread:
/// moves/converts the file into the Recordings folder, writes markers when
/// present, updates the transfer entry in Home, and posts the notification.
pub fn on_done(transfer: Transfer) {
    let TransferState::Done { ref saved } = transfer.state else { return };
    let Some(src) = saved.first().cloned() else { return };
    let (dest_dir, format) = active_config();
    let stem = transfer.names.first().and_then(|n| stem_from_phone(n)).unwrap_or_else(current_recording_stem);

    core_host::spawn(async move {
        let markers = transfer.markers.clone();
        let src_for_job = src.clone();
        let dir_for_job = dest_dir.clone();
        let result = tokio::task::spawn_blocking(move || {
            save_received_recording(&src_for_job, &dir_for_job, &stem, format, &markers)
        })
        .await;

        let final_path = match result {
            Ok(Ok(path)) => path,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "couldn't move or convert recording; keeping received path");
                src
            }
            Err(e) => {
                tracing::warn!(error = %e, "recording task panicked");
                src
            }
        };

        let file_name = final_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "Recording.m4a".into());

        let mut updated = transfer.clone();
        updated.names = vec![file_name.clone()];
        if let Ok(meta) = fs::metadata(&final_path) {
            updated.total = meta.len();
            updated.done = meta.len();
        }
        updated.state = TransferState::Done { saved: vec![final_path.clone()] };
        let total_bytes = updated.total;
        core_host::host().hub.update(|s| s.update_transfer(updated, Instant::now()));
        if let Some(node) = core_host::node() {
            let final_path_str = final_path.to_string_lossy();
            let detail = match transfer.markers.len() {
                0 => String::new(),
                1 => "1 marker".to_owned(),
                n => format!("{n} markers"),
            };
            node.update_timeline_by_ref(
                &transfer.id,
                g7link_core::TimelineKind::Recording,
                &file_name,
                &detail,
                &final_path_str,
                total_bytes,
            );
        }

        let device = core_host::host()
            .hub
            .read(|s| s.name_of(&transfer.device))
            .unwrap_or_else(|| "your phone".into());

        let body = if transfer.markers.is_empty() {
            file_name
        } else if transfer.markers.len() == 1 {
            format!("{file_name} · 1 marker")
        } else {
            format!("{file_name} · {} markers", transfer.markers.len())
        };

        toast::show(Toast {
            device: TOAST_GROUP.into(),
            key: final_path.to_string_lossy().into_owned(),
            title: tr!("Recordings", "Recording from %1 saved", device),
            body,
            attribution: "G7 Link".into(),
            icon: None,
            image: None,
            actions: vec![(ACTION_OPEN.into(), "Open".into()), (ACTION_SHOW.into(), "Show in folder".into())],
            reply: None,
            silent: false,
            progress: None,
            call: false,
        });
    });
}
