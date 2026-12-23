// SPDX-License-Identifier: GPL-3.0-or-later
//! What is done with the transcript: opening rows, copying, links and
//! exports.

use g7_agents::api::{ExportFormat, ThreadExportParams, ThreadExportResult};

use super::{
    CodePalette, LinkRef, OpenKind, PendingExport, Request, bridge, changed, lock, page_request, rerender,
    review, toggle_key,
};
use crate::{core_host, i18n::tr};

/// Opens or closes a row of the open view.
pub fn toggle(key: String) {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        open.toggle(&key);
    }
    rerender();
}

/// Wraps a code block's long lines, or stops.
pub fn toggle_wrap(key: String) {
    {
        let mut s = lock();
        let Some(open) = s.open.as_mut() else { return };
        toggle_key(&mut open.wraps, &key);
    }
    rerender();
}

/// What Copy takes from a row: a code block's source, a command, an output,
/// a message. `i:<item id>` is that item's whole text (an answer's "Copy").
pub fn copy_text(key: &str) -> Option<String> {
    let text = bridge().render().row(key).map(|r| r.copy_text().to_owned()).filter(|t| !t.is_empty());
    text.or_else(|| {
        let id = key.strip_prefix("i:")?;
        let s = lock();
        let entry = s.open.as_ref()?.entries.iter().find(|e| e.item.id == id)?.clone();
        Some(entry.text().to_owned()).filter(|t| !t.is_empty())
    })
}

/// The link numbered `index` in a row's markup.
pub fn link(key: &str, index: usize) -> Option<LinkRef> {
    // A pull request's description and comments keep their own.
    if key.starts_with("pr:") {
        return review::link(key, index);
    }
    bridge().render().row(key)?.link(index).cloned()
}

/// Opens a link the render crate validated, after the page showed where it
/// goes (or at once when its text is its target).
pub fn open_link(url: String) {
    let scheme = url.split(':').next().unwrap_or_default().to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto") {
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = crate::sys::shell::open_url(&url) {
            tracing::debug!(error = %e, "a link didn't open");
            crate::bridge::app::show_message(tr!("Agents", "Couldn't open the link"));
        }
    });
}

/// The page's colours for code changed (a theme): rows are coloured again.
pub fn set_code_colors(json: &str) {
    let palette = CodePalette::from_json(json);
    {
        let bridge = bridge();
        let mut render = bridge.render();
        if render.palette == palette {
            return;
        }
        render.palette = palette;
        render.built.clear();
    }
    rerender();
}

/// Puts text on this PC's clipboard.
pub fn copy(text: String) {
    crate::copy::copy_text(text);
}

/// The open thread or session, as `thread.export` names it.
fn export_params() -> Option<ThreadExportParams> {
    let s = lock();
    let open = s.open.as_ref()?;
    let (thread_id, session_id) = match open.kind {
        OpenKind::Thread => (Some(open.id.clone()), None),
        OpenKind::Session => (None, Some(open.id.clone())),
        OpenKind::Preview => return None,
    };
    Some(ThreadExportParams { thread_id, session_id, format: ExportFormat::Markdown })
}

/// Copies the open thread or session as Markdown.
pub fn copy_markdown() {
    let Some(params) = export_params() else { return };
    page_request(
        Request::Export,
        move |client| async move { client.thread_export(params).await },
        |result: ThreadExportResult| {
            crate::copy::copy_text(result.text);
            crate::bridge::app::show_message(tr!("Agents", "Copied as Markdown"));
        },
    );
}

/// Gets the open thread or session as Markdown for the page's save dialog,
/// which opens on [`View::export_path`].
pub fn export_markdown() {
    let Some(params) = export_params() else { return };
    page_request(
        Request::Export,
        move |client| async move { client.thread_export(params).await },
        |result: ThreadExportResult| {
            let folder = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
            let path = export_path(&folder, &result.file_name);
            lock().export = Some(PendingExport { path, text: result.text });
            changed();
        },
    );
}

/// `name` in `folder`, as a plain file name whatever the host sent.
pub(super) fn export_path(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    let name = std::path::Path::new(name)
        .file_name()
        .filter(|n| !n.to_string_lossy().starts_with('.'))
        .map_or_else(|| "transcript.md".into(), |n| n.to_os_string());
    folder.join(name)
}

/// Saves the waiting export where the user chose, written whole or not at all.
pub fn save_export(path: std::path::PathBuf) {
    let Some(export) = lock().export.take() else { return };
    changed();
    core_host::spawn(async move {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let target = path.clone();
        let written =
            tokio::task::spawn_blocking(move || crate::atomic_file::write(&target, export.text.as_bytes()))
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        match written {
            Ok(()) => crate::bridge::app::show_message(tr!("Agents", "Saved %1", name)),
            Err(error) => {
                tracing::warn!(%error, "can't save an agent export");
                crate::bridge::app::show_message(tr!("Agents", "Couldn't save it"));
            }
        }
    });
}

/// The save dialog was closed without saving.
pub fn drop_export() {
    if lock().export.take().is_some() {
        changed();
    }
}
