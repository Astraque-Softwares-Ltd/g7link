// SPDX-License-Identifier: MPL-2.0
//! G7's worktrees: their records, and making, listing and removing them (§SC3.8).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::rules::{Ask, check_may};
use super::{
    LIMIT, Measured, RECORDS_FILE, RECORDS_VERSION, THREAD_BUSY, Work, name_ok, reason_of, refusal,
    scm_refusal,
};
use crate::api::*;
use crate::host::Host;
use crate::host::scm;
use crate::host::store::{atomic_write, now_ms};
use crate::host::threads::{emit_state, err, random_hex, title_of};

// ---- Worktree records ----

/// A G7 worktree as `worktrees.json` keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub folder_id: String,
    /// The work tree's top level, under G7's worktrees folder.
    pub path: String,
    /// Where its thread works: `path`, and the agent folder's sub-folder of
    /// its repository when the agent folder is one.
    pub dir: String,
    pub branch: String,
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}

impl Record {
    pub fn tag(&self) -> WorktreeTag {
        WorktreeTag {
            id: self.id.clone(),
            branch: self.branch.clone(),
            label: label_of(Path::new(&self.path)),
            missing: !Path::new(&self.dir).is_dir(),
        }
    }
}

fn label_of(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    clean_cut(&name, MAX_LABEL).0
}

#[derive(Serialize, Deserialize)]
struct RecordsFile {
    version: u32,
    worktrees: Vec<Record>,
}

/// The records in `data_dir`, those that make sense, at most [`MAX_WORKTREES`].
pub(super) fn load_records(data_dir: &Path) -> Vec<Record> {
    let root = data_dir.join("worktrees");
    let Ok(bytes) = std::fs::read(data_dir.join(RECORDS_FILE)) else { return Vec::new() };
    let Ok(file) = serde_json::from_slice::<RecordsFile>(&bytes) else {
        tracing::warn!("couldn't read the worktree list; it is kept aside");
        let _ = std::fs::rename(data_dir.join(RECORDS_FILE), data_dir.join("worktrees.json.unreadable"));
        return Vec::new();
    };
    let mut seen = HashSet::new();
    file.worktrees
        .into_iter()
        .filter(|r| {
            is_valid_worktree_id(&r.id)
                && is_valid_folder_id(&r.folder_id)
                && Path::new(&r.path).starts_with(&root)
                && Path::new(&r.dir).starts_with(&r.path)
                && r.branch.len() <= MAX_BRANCH_NAME
                && r.thread_id.as_deref().is_none_or(is_valid_thread_id)
                && seen.insert(r.id.clone())
        })
        .take(MAX_WORKTREES)
        .collect()
}

pub(super) fn save_records(data_dir: &Path, records: &[Record]) -> std::io::Result<()> {
    let file = RecordsFile { version: RECORDS_VERSION, worktrees: records.to_vec() };
    let bytes = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
    atomic_write(&data_dir.join(RECORDS_FILE), &bytes)
}

impl Host {
    // ---- Worktrees (§SC3.8) ----

    pub(super) async fn worktree_list(&self, folder_id: Option<&str>) -> Result<Vec<Worktree>, RpcError> {
        if folder_id.is_some_and(|f| !is_valid_folder_id(f)) {
            return Err(err(ErrorCode::NotFound, "No such folder."));
        }
        let records: Vec<Record> = self
            .source
            .lock_records()
            .iter()
            .filter(|r| folder_id.is_none_or(|f| r.folder_id == f))
            .cloned()
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for (n, record) in records.iter().enumerate() {
            let dir = PathBuf::from(&record.path);
            let scm = self.scm.clone();
            tasks.spawn(async move {
                if !dir.is_dir() {
                    return (n, None, None);
                }
                let size = scm::worktree_size(dir.clone()).await;
                let unpushed = match scm {
                    Some(scm) => scm.unpushed(&dir).await.ok().map(|u| u.commits),
                    None => None,
                };
                (n, Some(size), unpushed)
            });
        }
        let mut found: HashMap<usize, Measured> = HashMap::new();
        while let Some(Ok((n, size, unpushed))) = tasks.join_next().await {
            found.insert(n, (size, unpushed));
        }
        let mut list: Vec<Worktree> = records
            .into_iter()
            .enumerate()
            .map(|(n, r)| {
                let (size, unpushed) = found.remove(&n).unwrap_or((None, None));
                let tag = r.tag();
                Worktree {
                    id: r.id,
                    folder_id: r.folder_id,
                    label: tag.label,
                    branch: r.branch,
                    thread_id: r.thread_id,
                    created_ms: r.created_ms,
                    missing: !Path::new(&r.path).is_dir(),
                    bytes: size.map(|s| s.0),
                    bytes_over: size.is_some_and(|s| s.1),
                    unpushed,
                    path: r.path,
                }
            })
            .collect();
        list.sort_by_key(|w| std::cmp::Reverse(w.created_ms));
        list.truncate(MAX_WORKTREES);
        Ok(list)
    }

    async fn save_worktrees(&self) -> Result<(), RpcError> {
        match self.source.save().await {
            Ok(Ok(())) => Ok(()),
            _ => Err(err(ErrorCode::Internal, "Couldn't save the worktree list.")),
        }
    }

    /// `worktree.remove`: its folder goes when nothing in it is uncommitted;
    /// the branch stays; its thread stays, read-only. `forget`: a missing
    /// one's record goes.
    pub(crate) async fn worktree_remove(
        self: &Arc<Self>,
        id: &str,
        forget: bool,
    ) -> Result<WorktreeRemoveResult, RpcError> {
        if !is_valid_worktree_id(id) {
            return Err(refusal(ErrorCode::NotFound, "not_found"));
        }
        let record = self.source.record(id).ok_or_else(|| refusal(ErrorCode::NotFound, "not_found"))?;
        let path = PathBuf::from(&record.path);
        if forget {
            if path.is_dir() {
                return Err(err(ErrorCode::BadRequest, "It is still there: remove it instead."));
            }
            self.source.lock_records().retain(|r| r.id != id);
            self.save_worktrees().await?;
            return Ok(WorktreeRemoveResult::default());
        }
        if !path.is_dir() {
            return Err(refusal(ErrorCode::NotFound, "not_found"));
        }
        if let Some(thread) = &record.thread_id {
            let running = self.lock_reg().threads.get(thread).is_some_and(|e| e.info.state.is_running());
            if running {
                return Err(refusal(ErrorCode::Busy, THREAD_BUSY));
            }
        }
        if self.source.lock_jobs().values().any(|s| s.running() && s.tree == path) {
            return Err(refusal(ErrorCode::Busy, "git_busy"));
        }
        let spot = self.folder_spot(&record.folder_id).await?;
        let unpushed = self.scm()?.worktree_remove(&spot, &path).await.map_err(scm_refusal)?;
        self.source.lock_records().retain(|r| r.id != id);
        let saved = self.save_worktrees().await;
        if let Some(thread) = &record.thread_id {
            self.source.lock_known().remove(thread);
            let mut reg = self.lock_reg();
            if let Some(entry) = reg.threads.get_mut(thread) {
                if let Some(tag) = entry.info.worktree.as_mut() {
                    tag.missing = true;
                }
                entry.info.readonly = Some(Readonly::FolderMissing);
                entry.info.branch = None;
                entry.info.changed = None;
                entry.cwd = None;
                emit_state(self, entry);
            }
        }
        saved?;
        Ok(WorktreeRemoveResult { unpushed: Some(unpushed.commits) })
    }

    /// `thread.start` in a new worktree (§SC3.8): the worktree first, as a
    /// job the reply carries; the thread only once it is made; the
    /// worktree removed again when the thread can't then be started.
    pub(crate) async fn thread_start_worktree(
        self: &Arc<Self>,
        kind: ClientKind,
        mut p: ThreadStartParams,
        owner: &str,
    ) -> Result<ThreadStartResult, RpcError> {
        let wanted = p.worktree.take().unwrap_or_default();
        check_may(kind, Some(&p.origin), Ask::NewWorktree)?;
        if p.prompt.is_empty() || p.prompt.len() > MAX_PROMPT {
            return Err(err(ErrorCode::BadRequest, "The prompt must be 1 to 16384 bytes."));
        }
        if let Some(key) = &p.key {
            if !is_valid_send_key(key) {
                return Err(err(ErrorCode::BadRequest, "Bad message key."));
            }
            if let Some(info) = self.lock_reg().started_by_key(key, now_ms()) {
                return Ok(ThreadStartResult { thread: info, duplicate: true, job: None });
            }
        }
        if !is_valid_folder_id(&p.folder_id) {
            return Err(err(ErrorCode::NotFound, "No such folder."));
        }
        let spot = self.folder_spot(&p.folder_id).await?;
        {
            let records = self.source.lock_records();
            let here = records.iter().filter(|r| r.folder_id == p.folder_id).count();
            if here >= MAX_WORKTREES_PER_FOLDER || records.len() >= MAX_WORKTREES {
                return Err(refusal(ErrorCode::Limit, LIMIT));
            }
        }
        let branch = match wanted.branch {
            Some(branch) if branch.len() > MAX_BRANCH_NAME || !scm::new_name_ok(&branch) => {
                return Err(refusal(ErrorCode::BadRequest, "bad_name"));
            }
            Some(branch) => branch,
            None => scm::worktree_branch_name(&title_of(&p.prompt), &random_hex(3)),
        };
        if wanted.base.as_deref().is_some_and(|b| !name_ok(b, MAX_BRANCH_NAME)) {
            return Err(refusal(ErrorCode::BadRequest, "not_found"));
        }
        let thread_id = {
            let reg = self.lock_reg();
            let mut id = random_hex(16);
            while reg.threads.contains_key(&id) {
                id = random_hex(16);
            }
            id
        };
        let (job_id, lines, _stop) =
            self.open_job(&thread_id, JobKind::Worktree, p.origin.clone(), spot.top())?;
        let scm = self.scm()?.clone();
        let made: Arc<Mutex<Option<PathBuf>>> = Arc::default();
        let work: Work = {
            let (scm, spot, made, branch) = (scm.clone(), spot.clone(), made.clone(), branch.clone());
            let root = self.source.root().join(&p.folder_id);
            let base = wanted.base;
            Box::pin(async move {
                let path = scm.worktree_add(&spot, &root, &branch, base.as_deref(), &lines).await?;
                *made.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
                Ok(JobResult { branch: Some(branch), ..JobResult::default() })
            })
        };
        let (_, task) = self.run_job(job_id.clone(), work);
        let _ = task.await;
        let job = self.job_of(&job_id)?;
        let path = made.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(path) = path.filter(|_| job.phase == JobPhase::Done) else {
            let reason = job.error.as_ref().map_or("failed", |e| e.reason.as_str());
            let mut refused = refusal(ErrorCode::Unavailable, reason);
            refused.message = "The worktree couldn't be created.".to_owned();
            refused.data = Some(json!({ "reason": reason, "job": job }));
            return Err(refused);
        };
        let prefix = String::from_utf8_lossy(spot.prefix()).into_owned();
        let dir = Some(path.join(&prefix))
            .filter(|d| !prefix.is_empty() && d.is_dir())
            .unwrap_or_else(|| path.clone());
        let record = Record {
            id: random_hex(WORKTREE_ID_LEN / 2),
            folder_id: p.folder_id.clone(),
            path: path.to_string_lossy().into_owned(),
            dir: dir.to_string_lossy().into_owned(),
            branch,
            created_ms: now_ms(),
            thread_id: Some(thread_id.clone()),
        };
        let prepared = crate::host::threads::Prepared { id: thread_id, dir, worktree: record.tag() };
        let key = p.key.clone();
        match self.thread_start_as(p, owner, Some(prepared)).await {
            Ok(info) => {
                self.source.lock_records().push(record);
                if self.save_worktrees().await.is_err() {
                    tracing::warn!("couldn't save the worktree list");
                }
                if let Some(key) = key {
                    self.lock_reg().keep_start_key(key, &info.id, now_ms());
                }
                Ok(ThreadStartResult { thread: info, duplicate: false, job: Some(job) })
            }
            Err(e) => {
                // Clean by construction: nothing was written in it yet.
                if scm.worktree_remove(&spot, &path).await.is_err() {
                    tracing::warn!("couldn't remove a worktree whose thread didn't start");
                }
                Err(e)
            }
        }
    }

    /// `thread.delete`, and its worktree when the box was ticked (G7 Link
    /// on this PC only). A worktree that can't go stays listed in Setup.
    pub(crate) async fn thread_delete_git(
        self: &Arc<Self>,
        kind: ClientKind,
        p: ThreadDeleteParams,
    ) -> Result<ThreadDeleteResult, RpcError> {
        if p.remove_worktree {
            check_may(kind, None, Ask::RemoveWorktree)?;
        }
        let tag = self.lock_reg().threads.get(&p.thread_id).and_then(|e| e.info.worktree.clone());
        self.thread_delete(&p.thread_id)?;
        let Some(tag) = tag.filter(|_| p.remove_worktree) else { return Ok(ThreadDeleteResult::default()) };
        let left = match self.worktree_remove(&tag.id, false).await {
            Ok(_) => None,
            Err(e) => Some(reason_of(&e).unwrap_or("failed").to_owned()),
        };
        Ok(ThreadDeleteResult { worktree_left: left })
    }
}
