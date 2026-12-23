// SPDX-License-Identifier: MPL-2.0
//! The folders threads work in: listed, checked, added (from a place on a disk too), removed and
//! set.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Registry, emit_state, err, notify, random_hex, thread_dir};
use crate::api::*;
use crate::host::notify::Note;
use crate::host::store::now_ms;
use crate::host::{Host, env, places};

/// How long a listing or check of a place may take; a sleeping or network
/// disk answers `BUSY` instead of holding the request.
const PLACE_TIMEOUT: Duration = Duration::from_secs(3);

/// The folders as clients see them: whether each is there, holds a
/// repository of its own, and when a thread there was last started or moved.
fn listed_folders(reg: &Registry) -> Vec<Folder> {
    let mut used: HashMap<&str, u64> = HashMap::new();
    for entry in reg.threads.values() {
        let at = entry.info.created_ms.max(entry.info.updated_ms);
        let last = used.entry(entry.info.folder_id.as_str()).or_default();
        *last = (*last).max(at);
    }
    reg.folders
        .iter()
        .map(|f| {
            let path = Path::new(&f.path);
            Folder {
                exists: path.is_dir(),
                repo: std::fs::symlink_metadata(path.join(".git")).is_ok(),
                used_ms: used.get(f.id.as_str()).copied().unwrap_or(0).max(f.added_ms),
                ..f.clone()
            }
        })
        .collect()
}

impl Host {
    // ---- Folders ----

    pub fn folders_list(&self) -> Vec<Folder> {
        listed_folders(&self.lock_reg())
    }

    fn listed_folder(&self, id: &str) -> Option<Folder> {
        self.folders_list().into_iter().find(|f| f.id == id)
    }

    /// Sends `folders.changed` when a folder appeared or disappeared.
    pub fn check_folders(&self) {
        let changed = {
            let mut reg = self.lock_reg();
            let now: HashMap<String, bool> =
                reg.folders.iter().map(|f| (f.id.clone(), Path::new(&f.path).is_dir())).collect();
            let changed = now != reg.folder_exists;
            reg.folder_exists = now;
            changed
        };
        if changed {
            self.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: self.folders_list() }));
        }
    }

    pub async fn folders_add(&self, path: String, label: Option<String>) -> Result<Folder, RpcError> {
        let _serial = self.folders_lock.lock().await;
        if path.len() > MAX_PATH || label.as_ref().is_some_and(|l| l.len() > MAX_LABEL) {
            return Err(err(ErrorCode::BadRequest, "Too long."));
        }
        if !Path::new(&path).is_absolute() {
            return Err(err(ErrorCode::BadRequest, "The path must be absolute."));
        }
        let checked = tokio::task::spawn_blocking(move || -> Result<PathBuf, &'static str> {
            let canonical = std::fs::canonicalize(&path).map_err(|_| "That folder doesn't exist.")?;
            if !canonical.is_dir() {
                return Err("That isn't a folder.");
            }
            if canonical == Path::new("/") {
                return Err("Pick a folder other than the root.");
            }
            if canonical.components().any(|c| matches!(c, Component::ParentDir)) {
                return Err("That path isn't allowed.");
            }
            std::fs::read_dir(&canonical).map_err(|_| "That folder can't be read.")?;
            Ok(canonical)
        })
        .await
        .map_err(|_| err(ErrorCode::Internal, "The check failed."))?;
        let canonical = checked.map_err(|m| err(ErrorCode::BadRequest, m))?;
        self.add_checked(canonical, label).await.map(|(folder, _)| folder)
    }

    /// Adds a phone's choice (new thread §2.4): a place below a fixed root,
    /// never a root itself, hidden, a link or one of G7's own directories.
    /// The PC is told when `by` is a phone and the folder is new.
    pub async fn folders_add_place(
        &self,
        place: String,
        label: Option<String>,
        by: Option<Origin>,
    ) -> Result<Folder, RpcError> {
        if label.as_ref().is_some_and(|l| l.len() > MAX_LABEL) {
            return Err(err(ErrorCode::BadRequest, "Too long."));
        }
        let _serial = self.folders_lock.lock().await;
        let (home, media, refused) = self.place_inputs();
        let shown = place.clone();
        let job = tokio::task::spawn_blocking(move || {
            let roots = places::roots(home.as_deref(), &media);
            places::addable(&roots, &places::canonical_all(refused), &place)
        });
        let canonical = match tokio::time::timeout(PLACE_TIMEOUT, job).await {
            Err(_) => return Err(err(ErrorCode::Busy, "That disk is slow to answer. Try again.")),
            Ok(Err(_)) => return Err(err(ErrorCode::Internal, "The check failed.")),
            Ok(Ok(result)) => result.map_err(places::PlaceError::into_rpc)?,
        };
        let (folder, added) = self.add_checked(canonical, label).await?;
        if added && let Some(by) = by.filter(|o| o.kind == OriginKind::Phone) {
            let device = by.device_name.unwrap_or_default();
            notify(self, Note::PhoneAddedFolder { device, label: folder.label.clone(), place: shown });
        }
        Ok(folder)
    }

    /// The roots' folders in a place, or the roots for an empty one.
    pub async fn places_list(&self, params: PlacesListParams) -> Result<PlacesListResult, RpcError> {
        let (home, media, refused) = self.place_inputs();
        let folders: Vec<(String, String)> =
            self.lock_reg().folders.iter().map(|f| (f.path.clone(), f.id.clone())).collect();
        let job = tokio::task::spawn_blocking(move || {
            let roots = places::roots(home.as_deref(), &media);
            places::list(
                &roots,
                &places::canonical_all(refused),
                &folders,
                &params.place,
                params.offset.unwrap_or(0),
            )
        });
        match tokio::time::timeout(PLACE_TIMEOUT, job).await {
            Err(_) => Err(err(ErrorCode::Busy, "That disk is slow to answer. Try again.")),
            Ok(Err(_)) => Err(err(ErrorCode::Internal, "The listing failed.")),
            Ok(Ok(result)) => result.map_err(places::PlaceError::into_rpc),
        }
    }

    /// Home, the folders disks are mounted in, and the directories a place
    /// may never be in or hold: G7's own, the agents' and the user's keys.
    fn place_inputs(&self) -> (Option<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
        let env = &self.config.env;
        let home = env::lookup(env, "HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let user = env::lookup(env, "USER").and_then(|u| u.to_str()).filter(|u| places::plain_name(u));
        let media = user
            .map(|u| vec![Path::new("/run/media").join(u), Path::new("/media").join(u)])
            .unwrap_or_default();
        let mut refused = vec![
            self.config.data_dir.clone(),
            self.config.claude_home.clone(),
            self.config.codex_home.clone(),
        ];
        if let Some(config) =
            env::lookup(env, "XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        {
            refused.push(config);
        }
        if let Some(home) = &home {
            for hidden in [".config", ".local", ".ssh", ".gnupg", ".claude", ".codex"] {
                refused.push(home.join(hidden));
            }
        }
        (home, media, refused)
    }

    /// Adds a folder already checked and canonical; whether it is new. The
    /// caller holds `folders_lock`.
    async fn add_checked(
        &self,
        canonical: PathBuf,
        label: Option<String>,
    ) -> Result<(Folder, bool), RpcError> {
        let Some(canonical_str) = canonical.to_str().map(str::to_owned) else {
            return Err(err(ErrorCode::BadRequest, "That path isn't valid text."));
        };
        if canonical_str.len() > MAX_PATH {
            return Err(err(ErrorCode::BadRequest, "Too long."));
        }
        let label = label
            .map(|l| clean_cut(l.trim(), MAX_LABEL).0)
            .filter(|l| !l.is_empty())
            .or_else(|| canonical.file_name().map(|n| clean_cut(&n.to_string_lossy(), MAX_LABEL).0))
            .unwrap_or_else(|| canonical_str.clone());
        let (folder, list) = {
            let reg = self.lock_reg();
            if let Some(existing) = reg.folders.iter().find(|f| f.path == canonical_str) {
                let id = existing.id.clone();
                drop(reg);
                let folder = self.listed_folder(&id).ok_or_else(|| err(ErrorCode::Internal, "lost"))?;
                return Ok((folder, false));
            }
            if reg.folders.len() >= MAX_FOLDERS {
                return Err(err(ErrorCode::Limit, format!("You can list up to {MAX_FOLDERS} folders.")));
            }
            let mut id = format!("f{}", random_hex(6));
            while reg.folders.iter().any(|f| f.id == id) {
                id = format!("f{}", random_hex(6));
            }
            let added_ms = now_ms();
            let folder = Folder {
                id,
                label,
                repo: std::fs::symlink_metadata(canonical.join(".git")).is_ok(),
                path: canonical_str,
                exists: true,
                added_ms,
                used_ms: added_ms,
                mcp: true,
                mcp_seen: Vec::new(),
                checkpoints: true,
                follow_remote: false,
                scripts: Vec::new(),
                phone_scripts: false,
                last_modes: Vec::new(),
            };
            let mut list = reg.folders.clone();
            list.push(folder.clone());
            (folder, list)
        };
        self.store
            .save_folders(list.clone())
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't save the folder list."))?;
        {
            let mut reg = self.lock_reg();
            reg.folder_exists.insert(folder.id.clone(), true);
            reg.folders = list;
            self.free_brought_in(&mut reg);
        }
        self.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: self.folders_list() }));
        Ok((folder, true))
    }

    /// Threads brought in from outside every folder whose working directory
    /// a folder now holds: they can continue (§U4.2).
    fn free_brought_in(&self, reg: &mut Registry) {
        let folders: Vec<(String, String, PathBuf)> =
            reg.folders.iter().map(|f| (f.id.clone(), f.label.clone(), PathBuf::from(&f.path))).collect();
        for entry in reg.threads.values_mut().filter(|e| e.info.readonly == Some(Readonly::OutsideFolders)) {
            let (Some(at), label) = crate::host::sessions::import::place(entry.kept.cwd.as_deref(), &folders)
            else {
                continue;
            };
            let (folder_id, subdir) = at;
            let Some((_, _, path)) = folders.iter().find(|f| f.0 == folder_id) else { continue };
            entry.cwd = thread_dir(path, subdir.as_deref());
            entry.info.folder_id = folder_id;
            entry.info.folder_label = label;
            entry.info.subdir = subdir;
            entry.info.readonly = None;
            entry.kept.cwd = None;
            emit_state(self, entry);
        }
    }

    pub async fn folders_remove(&self, id: &str) -> Result<(), RpcError> {
        let _serial = self.folders_lock.lock().await;
        let list = {
            let reg = self.lock_reg();
            if !is_valid_folder_id(id) || !reg.folders.iter().any(|f| f.id == id) {
                return Err(err(ErrorCode::NotFound, "No such folder."));
            }
            reg.folders.iter().filter(|f| f.id != id).cloned().collect::<Vec<_>>()
        };
        let removed = self.lock_reg().folders.iter().find(|f| f.id == id).cloned();
        self.store
            .save_folders(list.clone())
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't save the folder list."))?;
        {
            let mut reg = self.lock_reg();
            reg.folder_exists.remove(id);
            reg.folders = list;
        }
        self.lock_commands().forget_folder(id);
        // Its scripts' runs stop with it.
        self.scripts.stop_folder(id);
        if let Some(place) = removed.as_ref().and_then(|f| self.folder_place(f)) {
            tokio::spawn(async move {
                let _ = crate::host::git::remove_repo(&place).await;
            });
        }
        self.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: self.folders_list() }));
        Ok(())
    }

    /// `folders.set`: the folder's MCP switch, used from each thread's next
    /// process, and its restore points switch, from the next turn; its
    /// scripts and "Phones can run these" (phase 6), which change no run.
    /// What is `None` is unchanged. Who may set what is the caller's check.
    pub async fn folders_set(&self, p: &FoldersSetParams) -> Result<Folder, RpcError> {
        let _serial = self.folders_lock.lock().await;
        let id = p.id.as_str();
        let scripts = {
            let reg = self.lock_reg();
            let Some(folder) = reg.folders.iter().find(|f| f.id == id).filter(|_| is_valid_folder_id(id))
            else {
                return Err(err(ErrorCode::NotFound, "No such folder."));
            };
            match &p.scripts {
                Some(wanted) => Some(
                    crate::host::scripts::wanted(wanted.clone(), &folder.scripts)
                        .map_err(crate::host::scripts::Bad::refusal)?,
                ),
                None => None,
            }
        };
        let set = |folder: &mut Folder| {
            if let Some(mcp) = p.mcp {
                folder.mcp = mcp;
            }
            if let Some(checkpoints) = p.checkpoints {
                folder.checkpoints = checkpoints;
            }
            if let Some(follow) = p.follow_remote {
                folder.follow_remote = follow;
            }
            if let Some(scripts) = &scripts {
                folder.scripts.clone_from(scripts);
            }
            if let Some(phones) = p.phone_scripts {
                folder.phone_scripts = phones;
            }
        };
        let list = {
            let reg = self.lock_reg();
            if !is_valid_folder_id(id) || !reg.folders.iter().any(|f| f.id == id) {
                return Err(err(ErrorCode::NotFound, "No such folder."));
            }
            let mut list = reg.folders.clone();
            list.iter_mut().filter(|f| f.id == id).for_each(set);
            list
        };
        self.store
            .save_folders(list.clone())
            .await
            .map_err(|_| err(ErrorCode::Internal, "Couldn't save the folder list."))?;
        let folder = {
            let mut reg = self.lock_reg();
            // Keep what threads reported meanwhile.
            reg.folders.iter_mut().filter(|f| f.id == id).for_each(set);
            reg.folders.iter().find(|f| f.id == id).cloned()
        };
        self.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: self.folders_list() }));
        let folder = folder.ok_or_else(|| err(ErrorCode::NotFound, "No such folder."))?;
        self.listed_folder(&folder.id).ok_or_else(|| err(ErrorCode::NotFound, "No such folder."))
    }

    /// Saves the folder list as it is when the save runs, then tells clients.
    pub(super) fn save_folders_soon(self: &Arc<Self>) {
        let host = self.clone();
        tokio::spawn(async move {
            let _serial = host.folders_lock.lock().await;
            let list = host.lock_reg().folders.clone();
            if host.store.save_folders(list).await.is_err() {
                tracing::warn!("couldn't save the folder list");
            }
            host.hub.broadcast(&Event::FoldersChanged(FoldersListResult { folders: host.folders_list() }));
        });
    }
}
