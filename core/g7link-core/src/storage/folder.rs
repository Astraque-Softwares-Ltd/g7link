// SPDX-License-Identifier: MPL-2.0
//! A folder on disk served as a phone's storage, its paths kept inside it.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use g7link_protocol::messages::{
    StorageEntry, StorageWriteDone, is_valid_storage_dir_path, is_valid_storage_name, is_valid_storage_path,
};

use super::{StorageError, StorageReadFile};
use crate::transfer::FileSource;

/// Filesystem-backed storage root that enforces relative path validation,
/// blocks `/data` and private directories, and rejects symlinks resolving
/// outside the canonical root.
#[derive(Debug, Clone)]
pub struct FolderStorage {
    root: PathBuf,
    blocked_prefixes: Vec<PathBuf>,
    trash_dir: Option<PathBuf>,
}

impl FolderStorage {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            blocked_prefixes: vec![
                PathBuf::from("/data/data"),
                PathBuf::from("/data/user"),
                PathBuf::from("/data/system"),
                PathBuf::from("/data/app"),
                PathBuf::from("/data/misc"),
            ],
            trash_dir: None,
        }
    }

    /// Configures an optional trash directory where unconfirmed deletes of
    /// media files (`.jpg`, `.jpeg`, `.png`, `.webp`, `.gif`, `.mp4`, `.mov`,
    /// `.mp3`, `.m4a`, `.wav`, `.flac`) are moved, matching Android's
    /// `MediaStore` trash behavior.
    pub fn with_trash_dir(mut self, trash: impl Into<PathBuf>) -> Self {
        self.trash_dir = Some(trash.into());
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn canonical_root(&self) -> std::result::Result<PathBuf, StorageError> {
        let canon = std::fs::canonicalize(&self.root).map_err(|_| StorageError::NotFound)?;
        if self.is_blocked(&canon) {
            return Err(StorageError::Denied);
        }
        Ok(canon)
    }

    fn is_blocked(&self, canon: &Path) -> bool {
        if canon == Path::new("/data") {
            return true;
        }
        self.blocked_prefixes.iter().any(|p| canon.starts_with(p))
    }

    fn ensure_inside(&self, canon_root: &Path, candidate: &Path) -> std::result::Result<(), StorageError> {
        if !candidate.starts_with(canon_root) || self.is_blocked(candidate) {
            return Err(StorageError::Denied);
        }
        Ok(())
    }

    /// Resolves an existing directory or file relative to `root`, rejecting
    /// `..`, absolute paths, and any symlink pointing outside `canonical_root`.
    pub fn resolve_existing(
        &self,
        rel: &str,
        allow_root: bool,
    ) -> std::result::Result<PathBuf, StorageError> {
        let valid = if allow_root { is_valid_storage_dir_path(rel) } else { is_valid_storage_path(rel) };
        if !valid {
            return Err(StorageError::Invalid("invalid storage path".into()));
        }
        let canon_root = self.canonical_root()?;
        if rel.is_empty() {
            return Ok(canon_root);
        }
        let mut cur = canon_root.clone();
        for seg in rel.split('/') {
            cur.push(seg);
            if self.is_blocked(&cur) {
                return Err(StorageError::Denied);
            }
            let meta = std::fs::symlink_metadata(&cur).map_err(|_| StorageError::NotFound)?;
            if meta.file_type().is_symlink() {
                let target = std::fs::canonicalize(&cur).map_err(|_| StorageError::Denied)?;
                self.ensure_inside(&canon_root, &target)?;
            }
        }
        let canon = std::fs::canonicalize(&cur).map_err(|_| StorageError::NotFound)?;
        self.ensure_inside(&canon_root, &canon)?;
        Ok(canon)
    }

    /// Resolves a destination path (whose final segment or parent directories
    /// might not exist yet) inside `root`, rejecting any symlink along the
    /// existing prefix that points outside `canonical_root`.
    pub fn resolve_target(&self, rel: &str) -> std::result::Result<PathBuf, StorageError> {
        if !is_valid_storage_path(rel) {
            return Err(StorageError::Invalid("invalid storage path".into()));
        }
        let canon_root = self.canonical_root()?;
        let mut cur = canon_root.clone();
        for seg in rel.split('/') {
            cur.push(seg);
            if self.is_blocked(&cur) {
                return Err(StorageError::Denied);
            }
            if let Ok(meta) = std::fs::symlink_metadata(&cur)
                && meta.file_type().is_symlink()
            {
                let target = std::fs::canonicalize(&cur).map_err(|_| StorageError::Denied)?;
                self.ensure_inside(&canon_root, &target)?;
            }
        }
        Ok(cur)
    }

    pub fn list(&self, path: &str) -> std::result::Result<Vec<StorageEntry>, StorageError> {
        let dir = self.resolve_existing(path, true)?;
        let canon_root = self.canonical_root()?;
        let meta = std::fs::metadata(&dir).map_err(|_| StorageError::NotFound)?;
        if !meta.is_dir() {
            return Err(StorageError::NotFound);
        }
        let read_dir = std::fs::read_dir(&dir).map_err(|_| StorageError::Denied)?;
        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if !is_valid_storage_name(&name) || name.starts_with(".g7link") || name.ends_with(".g7link-part")
            {
                continue;
            }
            let item_path = item.path();
            if self.is_blocked(&item_path) {
                continue;
            }
            let Ok(ft) = item.file_type() else {
                continue;
            };
            let md = if ft.is_symlink() {
                let Ok(canon) = std::fs::canonicalize(&item_path) else {
                    continue;
                };
                if self.ensure_inside(&canon_root, &canon).is_err() {
                    continue;
                }
                let Ok(md) = std::fs::metadata(&canon) else {
                    continue;
                };
                md
            } else {
                let Ok(md) = item.metadata() else {
                    continue;
                };
                md
            };
            let is_dir = md.is_dir();
            if !is_dir && !md.is_file() {
                continue;
            }
            let modified = system_time_ms(md.modified().ok());
            entries.push(StorageEntry { name, size: if is_dir { 0 } else { md.len() }, modified, is_dir });
        }
        Ok(entries)
    }

    pub fn open_read(&self, path: &str) -> std::result::Result<StorageReadFile, StorageError> {
        let resolved = self.resolve_existing(path, false)?;
        let md = std::fs::metadata(&resolved).map_err(|_| StorageError::NotFound)?;
        if !md.is_file() {
            return Err(StorageError::NotFound);
        }
        Ok(StorageReadFile {
            source: FileSource::Path(resolved),
            size: md.len(),
            modified: system_time_ms(md.modified().ok()),
        })
    }

    pub fn write(
        &self,
        path: &str,
        staged: &Path,
        modified: Option<i64>,
    ) -> std::result::Result<StorageWriteDone, StorageError> {
        let dest = self.resolve_target(path)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StorageError::Failed(e.to_string()))?;
        }
        let canon_root = self.canonical_root()?;
        if let Some(parent) = dest.parent() {
            let canon_parent = std::fs::canonicalize(parent).map_err(|_| StorageError::Denied)?;
            self.ensure_inside(&canon_root, &canon_parent)?;
        }
        if std::fs::rename(staged, &dest).is_err() {
            // Another volume: copy beside the file, then swap it in, so a
            // failed copy leaves the file that was there untouched.
            let name = dest.file_name().unwrap_or_default().to_string_lossy();
            let temp = dest.with_file_name(format!(".g7link-part-{name}"));
            let _ = std::fs::remove_file(&temp);
            let swapped = std::fs::copy(staged, &temp).and_then(|_| std::fs::rename(&temp, &dest));
            if let Err(e) = swapped {
                let _ = std::fs::remove_file(&temp);
                return Err(StorageError::Failed(e.to_string()));
            }
        }
        if let Some(ms) = modified.filter(|m| *m >= 0)
            && let Some(st) = UNIX_EPOCH.checked_add(Duration::from_millis(ms as u64))
            && let Ok(f) = std::fs::OpenOptions::new().write(true).open(&dest)
        {
            let _ = f.set_modified(st);
        }
        let md = std::fs::metadata(&dest).map_err(|e| StorageError::Failed(e.to_string()))?;
        Ok(StorageWriteDone {
            size: md.len(),
            modified: modified.unwrap_or_else(|| system_time_ms(md.modified().ok())),
        })
    }

    pub fn mkdir(&self, path: &str) -> std::result::Result<(), StorageError> {
        let dest = self.resolve_target(path)?;
        std::fs::create_dir_all(&dest).map_err(|e| StorageError::Failed(e.to_string()))?;
        let canon_root = self.canonical_root()?;
        let canon = std::fs::canonicalize(&dest).map_err(|_| StorageError::Denied)?;
        self.ensure_inside(&canon_root, &canon)
    }

    pub fn rename(&self, from: &str, to: &str) -> std::result::Result<(), StorageError> {
        let src = self.resolve_existing(from, false)?;
        let dst = self.resolve_target(to)?;
        // Renaming never replaces another file (a case-only rename on a
        // case-insensitive disk finds itself, which is fine).
        if std::fs::symlink_metadata(&dst).is_ok() && std::fs::canonicalize(&dst).ok().as_ref() != Some(&src)
        {
            return Err(StorageError::Failed("a file or folder with that name already exists".into()));
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StorageError::Failed(e.to_string()))?;
            let canon_root = self.canonical_root()?;
            let canon_parent = std::fs::canonicalize(parent).map_err(|_| StorageError::Denied)?;
            self.ensure_inside(&canon_root, &canon_parent)?;
        }
        std::fs::rename(&src, &dst).map_err(|e| StorageError::Failed(e.to_string()))
    }

    pub fn delete(&self, path: &str, confirmed: bool) -> std::result::Result<(), StorageError> {
        let target = self.resolve_existing(path, false)?;
        let md = std::fs::metadata(&target).map_err(|_| StorageError::NotFound)?;
        if let Some(trash_dir) = &self.trash_dir
            && md.is_file()
            && is_media_extension(&target)
        {
            std::fs::create_dir_all(trash_dir).map_err(|e| StorageError::Failed(e.to_string()))?;
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "trashed".into());
            // Never over an earlier trashed file of the same name.
            let failed = |e: std::io::Error| StorageError::Failed(e.to_string());
            let (dest, claimed) = crate::transfer::claim_unique_file(trash_dir, &name).map_err(failed)?;
            crate::transfer::move_into_claimed(&target, &dest, claimed).map_err(failed)?;
            return Ok(());
        }
        if !confirmed {
            return Err(StorageError::Denied);
        }
        if md.is_dir() {
            std::fs::remove_dir_all(&target).map_err(|e| StorageError::Failed(e.to_string()))
        } else {
            std::fs::remove_file(&target).map_err(|e| StorageError::Failed(e.to_string()))
        }
    }
}

fn is_media_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "gif"
                | "heic"
                | "mp4"
                | "mov"
                | "mkv"
                | "mp3"
                | "m4a"
                | "wav"
                | "flac"
                | "ogg"
        )
    })
}

fn system_time_ms(t: Option<SystemTime>) -> i64 {
    t.and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
