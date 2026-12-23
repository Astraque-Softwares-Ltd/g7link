// SPDX-License-Identifier: MPL-2.0
//! Capture (§U5.3; reconcile §1, §2, §4), the numbers of a turn, and keeping
//! and pruning restore points (§U5.6).
//!
//! A capture writes the thread's folder into a private index kept in G7's
//! repository (one per top level of the user's repositories, seeded from a
//! copy of the user's index when it is first made or older than the
//! user's), turns it into a commit on no branch and points a ref of G7's at
//! it. The user's index, `HEAD`, branches, stash and work tree are only read.
//! The commit's message records what later steps need: the top level, the
//! folder within it, `HEAD` as it was, and the files left out.

mod repo;
mod stats;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::run::{Call, GitError, Out};
use super::{
    MAX_CANDIDATES, MAX_CAPTURE_BYTES, MAX_FILE_BYTES, MAX_LEFT_OUT, Place, folder_path, hex, oid_ok, ref_ok,
};
use crate::api::{CheckpointWhy, TurnFile};
use repo::{literal, open_repo, user_head};

pub(crate) use repo::{Work, git_dir, hold, probe};
pub use stats::turn_stats;
pub(crate) use stats::{Meta, RawPair, metas, pair, parse_pairs, path_spec, spec_of};

/// G7's repository borrows the user's objects (an alternate) and its private
/// index starts from a copy of the user's. Off: G7's repository holds every
/// object itself and each private index starts empty (reconcile §1's
/// fallback; its background first capture is not built).
const SHARE_OBJECTS: bool = true;

const PROBE_LIMIT: Duration = Duration::from_secs(2);
const LIST_LIMIT: Duration = Duration::from_secs(5);
const DIFF_LIMIT: Duration = Duration::from_secs(5);
const REF_LIMIT: Duration = Duration::from_secs(5);
const STATS_BUDGET: Duration = Duration::from_secs(10);
const PRUNE_BUDGET: Duration = Duration::from_secs(15);
const GC_BUDGET: Duration = Duration::from_secs(60);
/// Alternates kept in G7's repository (one per user repository its folder's
/// threads have worked in); the oldest goes first.
const MAX_ALTERNATES: usize = 16;
/// The user's `info/exclude` copied, and the user's index seeded from.
const MAX_EXCLUDE: u64 = 1 << 20;
const MAX_INDEX: u64 = 64 << 20;
/// `for-each-ref` over G7's refs: two refs per turn, 100 turns per thread.
const MAX_REFS_OUT: usize = 32 << 20;
/// Two commit messages with up to [`MAX_LEFT_OUT`] paths each.
const MAX_META_OUT: usize = 8 << 20;

/// The tree with nothing in it.
pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const MESSAGE: &str = "G7 Agents restore point";
const WHO: &str = "G7 Agents";
const EMAIL: &str = "g7-agents@localhost";

/// What a capture made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capture {
    Ready {
        /// The commit (40 hex digits), now at the ref asked for.
        oid: String,
        /// The thread's folder in it (a tree id): equal trees, equal files.
        tree: String,
        /// `HEAD` of the user's repository: `"<symbolic ref or detached> <oid or unborn>"`.
        head: String,
        /// Files left out (too large), relative to the folder: `turns.skipped`.
        skipped: Vec<String>,
    },
    Missing(CheckpointWhy),
    /// The folder is not in a git work tree.
    NotGit,
}

/// What a turn changed, between its two restore points, inside the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnStats {
    /// Files changed (those left out of either restore point not counted).
    pub files: u32,
    pub adds: u32,
    pub dels: u32,
    /// At most [`MAX_TURN_FILES`]: changed files, then the ones left out
    /// (status `unrecorded`).
    pub rows: Vec<TurnFile>,
    /// Changed files that aren't in `rows`.
    pub more: bool,
    /// Files left out of either restore point.
    pub skipped: u32,
}

/// `checkpoints/` in the host's data folder: G7's repositories.
pub fn checkpoints_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("checkpoints")
}

/// Records the thread's folder and points `to_ref` (a ref under `refs/g7/`,
/// see [`super::pre_ref`]) at it, within `budget`. Never fails: what went
/// wrong is the reason of [`Capture::Missing`].
pub async fn capture(place: &Place, to_ref: &str, budget: Duration) -> Capture {
    let deadline = Instant::now() + budget;
    if !ref_ok(to_ref) {
        return Capture::Missing(CheckpointWhy::Refused);
    }
    if place.git.recently_not_git(&place.folder) {
        return Capture::NotGit;
    }
    let work = match probe(place, deadline).await {
        Ok(work) => work,
        Err(e) => return missing(place, e),
    };
    if work.in_progress() {
        return Capture::Missing(CheckpointWhy::Busy);
    }
    let held = match hold(place, &work, deadline).await {
        Ok(held) => held,
        Err(e) => return missing(place, e),
    };
    let made = record(place, &work, Some(to_ref), deadline).await;
    drop(held);
    match made {
        Ok(made) => {
            let skipped = made.skipped.iter().filter_map(|raw| folder_path(raw, &work.prefix)).collect();
            Capture::Ready { oid: made.commit, tree: made.tree, head: made.head, skipped }
        }
        Err(e) => missing(place, e),
    }
}

fn missing(place: &Place, e: GitError) -> Capture {
    match e {
        GitError::NotGit => {
            place.git.set_not_git(&place.folder);
            Capture::NotGit
        }
        GitError::Busy => Capture::Missing(CheckpointWhy::Busy),
        GitError::Slow => Capture::Missing(CheckpointWhy::Slow),
        GitError::Large => Capture::Missing(CheckpointWhy::Large),
        e => {
            if place.folder.symlink_metadata().is_err() {
                return Capture::NotGit;
            }
            tracing::info!("restore point not recorded: {e}");
            Capture::Missing(CheckpointWhy::Refused)
        }
    }
}

// ---- Recording ----

/// A restore point just made.
#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    pub commit: String,
    /// The folder's subtree.
    pub tree: String,
    pub head: String,
    /// Left out, from the top level.
    pub skipped: Vec<Vec<u8>>,
}

/// Removes what a killed git may leave behind, on every way out.
struct Leftovers(Vec<PathBuf>);

impl Drop for Leftovers {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Records the folder (the caller holds [`hold`]); with `to_ref`, points it
/// there.
pub(crate) async fn record(
    place: &Place,
    work: &Work,
    to_ref: Option<&str>,
    deadline: Instant,
) -> Result<Recorded, GitError> {
    let index = work.index(place);
    let index_lock = lock_of(&index);
    let mut leftovers = vec![index_lock.clone()];
    if let Some(name) = to_ref {
        leftovers.push(lock_of(&place.repo.join(name)));
    }
    let _leftovers = Leftovers(leftovers);
    // Only this host writes G7's repository, one operation at a time: a lock
    // there now was left by a git process that was killed.
    let _ = fs::remove_file(&index_lock);

    open_repo(place, work, deadline).await?;
    let candidates = match candidates(place, work, deadline).await {
        Ok(found) => found,
        Err(GitError::Failed(why)) if index.exists() => {
            // A copied index git can't read here (a split index, say): start afresh.
            tracing::info!("private index dropped: {why}");
            fs::remove_file(&index)?;
            candidates(place, work, deadline).await?
        }
        Err(e) => return Err(e),
    };
    let skipped =
        if candidates.is_empty() { Vec::new() } else { add(place, work, candidates, deadline).await? };

    let tree = oid_line(place.git.run(work.call(place, LIST_LIMIT).arg("write-tree"), deadline).await?)?;
    let sub = match work.prefix.is_empty() {
        true => tree.clone(),
        false => {
            let prefix = literal(b"--prefix=", &work.prefix);
            let out =
                place.git.run(work.call(place, LIST_LIMIT).arg("write-tree").arg(prefix), deadline).await?;
            // The folder holds nothing git keeps: no subtree.
            if out.ok() { oid_line(out)? } else { EMPTY_TREE.to_owned() }
        }
    };
    let head = user_head(place, deadline).await?;

    let mut message = format!(
        "{MESSAGE}\n\ng7-top {}\ng7-prefix {}\ng7-head {head}\n",
        hex(work.top.as_os_str().as_bytes()),
        hex(&work.prefix)
    );
    for path in &skipped {
        message.push_str(&format!("g7-skip {}\n", hex(path)));
    }
    let commit = place
        .git
        .run(
            work.call(place, LIST_LIMIT)
                .args(["commit-tree", "--no-gpg-sign", &tree])
                .env("GIT_AUTHOR_NAME", WHO)
                .env("GIT_AUTHOR_EMAIL", EMAIL)
                .env("GIT_COMMITTER_NAME", WHO)
                .env("GIT_COMMITTER_EMAIL", EMAIL)
                .input(message.into_bytes()),
            deadline,
        )
        .await?;
    let commit = oid_line(commit)?;
    if let Some(name) = to_ref {
        set_ref(place, name, &commit, deadline).await?;
    }
    Ok(Recorded { commit, tree: sub, head, skipped })
}

fn lock_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

fn oid_line(out: Out) -> Result<String, GitError> {
    let out = out.check()?;
    let line = String::from_utf8_lossy(out.line()).into_owned();
    if oid_ok(&line) { Ok(line) } else { Err(GitError::Failed("not an object id".into())) }
}

pub(crate) async fn set_ref(place: &Place, name: &str, oid: &str, deadline: Instant) -> Result<(), GitError> {
    let call = Call::new(&place.repo, REF_LIMIT).arg(git_dir(place)).args(["update-ref", name, oid]);
    place.git.run(call, deadline).await?.check().map(drop)
}

/// New files and tracked files whose stat differs from the private index,
/// inside the folder: what `add` will have to hash. From the top level.
async fn candidates(place: &Place, work: &Work, deadline: Instant) -> Result<Vec<Vec<u8>>, GitError> {
    let others = work
        .call(place, LIST_LIMIT)
        .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
        .args(work.spec());
    let others = place.git.run(others, deadline).await?;
    if others.over {
        return Err(GitError::Large);
    }
    let others = others.check()?;
    let dirty = work
        .call(place, LIST_LIMIT)
        .args(["diff-files", "--name-only", "-z", "--ignore-submodules=dirty", "--"])
        .args(work.spec());
    let dirty = place.git.run(dirty, deadline).await?;
    if dirty.over {
        return Err(GitError::Large);
    }
    let dirty = dirty.check()?;
    let found: Vec<Vec<u8>> =
        split_z(&others.stdout).chain(split_z(&dirty.stdout)).map(<[u8]>::to_vec).collect();
    if found.len() > MAX_CANDIDATES {
        return Err(GitError::Large);
    }
    Ok(found)
}

pub(crate) fn split_z(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|&b| b == 0).filter(|p| !p.is_empty())
}

/// Leaves out what is over the limits, then adds the rest of the folder to
/// the private index. Returns the paths left out.
async fn add(
    place: &Place,
    work: &Work,
    candidates: Vec<Vec<u8>>,
    deadline: Instant,
) -> Result<Vec<Vec<u8>>, GitError> {
    let top = work.top.clone();
    let sized = tokio::task::spawn_blocking(move || {
        candidates
            .into_iter()
            .map(|path| {
                let size = fs::symlink_metadata(top.join(OsStr::from_bytes(&path)))
                    .ok()
                    .filter(fs::Metadata::is_file)
                    .map(|m| m.len());
                (path, size)
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| GitError::Failed(e.to_string()))?;
    let left_out = leave_out(sized);
    if left_out.len() > MAX_LEFT_OUT {
        return Err(GitError::Large);
    }
    let mut specs = work.spec_line();
    specs.push(0);
    for path in &left_out {
        specs.extend_from_slice(b":(exclude,literal)");
        specs.extend_from_slice(path);
        specs.push(0);
    }
    let call = work
        .call(place, deadline.saturating_duration_since(Instant::now()))
        .args(["-c", "core.safecrlf=false", "add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"])
        .input(specs);
    let out = place.git.run(call, deadline).await?;
    // Exit 1 naming ignored paths: the folder itself is ignored; what could
    // be added was added.
    let ignored = out.code == Some(1) && out.stderr.contains("ignored by one of your .gitignore");
    if !out.ok() && !ignored {
        return Err(GitError::Failed(out.why()));
    }
    Ok(left_out)
}

/// Reconcile §2: a regular file over [`MAX_FILE_BYTES`] is left out; the
/// rest are taken smallest first until they total [`MAX_CAPTURE_BYTES`],
/// and everything after that is left out. Paths without a size (not a
/// regular file, or gone) cost nothing.
pub(crate) fn leave_out(sized: Vec<(Vec<u8>, Option<u64>)>) -> Vec<Vec<u8>> {
    let mut files: Vec<(u64, Vec<u8>)> =
        sized.into_iter().filter_map(|(path, size)| size.map(|size| (size, path))).collect();
    files.sort();
    let mut total = 0u64;
    let mut full = false;
    let mut out = Vec::new();
    for (size, path) in files {
        if size > MAX_FILE_BYTES || full || total + size > MAX_CAPTURE_BYTES {
            full |= size <= MAX_FILE_BYTES;
            out.push(path);
        } else {
            total += size;
        }
    }
    out
}

// ---- Keeping and pruning ----

/// Deletes every ref of G7's under `prefix` (see [`super::thread_refs`],
/// [`super::turn_refs`]) in the folder's G7 repository. Returns how many.
pub async fn delete_refs(place: &Place, prefix: &str) -> Result<u32, GitError> {
    if !ref_ok(prefix.trim_end_matches('/')) {
        return Err(GitError::Failed("not a ref prefix of G7's".into()));
    }
    let deadline = Instant::now() + PRUNE_BUDGET;
    if place.repo.join("HEAD").symlink_metadata().is_err() {
        return Ok(0);
    }
    let _held = place.git.lock(&place.repo, deadline).await?;
    let names = ref_names(place, prefix.trim_end_matches('/'), deadline).await?;
    if names.is_empty() {
        return Ok(0);
    }
    let mut leftovers = vec![place.repo.join("packed-refs.lock")];
    leftovers.extend(names.iter().map(|name| lock_of(&place.repo.join(name))));
    let _leftovers = Leftovers(leftovers);
    let input: Vec<u8> = names.iter().flat_map(|name| format!("delete {name}\0\0").into_bytes()).collect();
    let call = Call::new(&place.repo, REF_LIMIT)
        .arg(git_dir(place))
        .args(["update-ref", "--stdin", "-z"])
        .input(input);
    place.git.run(call, deadline).await?.check()?;
    Ok(u32::try_from(names.len()).unwrap_or(u32::MAX))
}

async fn ref_names(place: &Place, pattern: &str, deadline: Instant) -> Result<Vec<String>, GitError> {
    let call = Call::new(&place.repo, REF_LIMIT)
        .arg(git_dir(place))
        .args(["for-each-ref", "--format=%(refname)", pattern])
        .cap(MAX_REFS_OUT);
    let out = place.git.run(call, deadline).await?;
    if out.over {
        return Err(GitError::Large);
    }
    let out = out.check()?;
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter(|name| ref_ok(name)).map(str::to_owned).collect())
}

/// The threads that have refs in the folder's G7 repository (to sweep the
/// ones the database no longer has).
pub async fn thread_ids(place: &Place) -> Result<Vec<String>, GitError> {
    let deadline = Instant::now() + PRUNE_BUDGET;
    if place.repo.join("HEAD").symlink_metadata().is_err() {
        return Ok(Vec::new());
    }
    let names = ref_names(place, "refs/g7", deadline).await?;
    let mut ids: Vec<String> = names
        .iter()
        .filter_map(|name| name.strip_prefix("refs/g7/")?.split('/').next())
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// `git gc --prune=now` on G7's repository, after refs were deleted. Never
/// on the user's: G7's repository packs only its own objects.
pub async fn gc(place: &Place) -> Result<(), GitError> {
    let deadline = Instant::now() + GC_BUDGET;
    if place.repo.join("HEAD").symlink_metadata().is_err() {
        return Ok(());
    }
    let _held = place.git.lock(&place.repo, deadline).await?;
    let call = Call::new(&place.repo, GC_BUDGET).arg(git_dir(place)).args([
        "-c",
        "pack.threads=1",
        "gc",
        "--prune=now",
        "--quiet",
    ]);
    place.git.run(call, deadline).await?.check().map(drop)
}

/// Removes the folder's G7 repository (the folder left the agent folders).
pub async fn remove_repo(place: &Place) -> Result<(), GitError> {
    let deadline = Instant::now() + PRUNE_BUDGET;
    let _held = place.git.lock(&place.repo, deadline).await?;
    let repo = place.repo.clone();
    tokio::task::spawn_blocking(move || match fs::remove_dir_all(&repo) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    })
    .await
    .map_err(|e| GitError::Failed(e.to_string()))??;
    Ok(())
}

/// Bytes on disk under `checkpoints` (`store.info`'s `checkpoint_bytes`).
/// Blocking: call it off the async threads.
pub fn store_bytes(checkpoints: &Path) -> u64 {
    fn walk(dir: &Path, depth: u32) -> u64 {
        let Ok(entries) = fs::read_dir(dir) else { return 0 };
        entries
            .flatten()
            .map(|entry| match entry.metadata() {
                Ok(m) if m.is_dir() && depth < 8 => walk(&entry.path(), depth + 1),
                Ok(m) if m.is_file() => m.len(),
                _ => 0,
            })
            .sum()
    }
    walk(checkpoints, 0)
}

#[cfg(test)]
mod tests;
