// SPDX-License-Identifier: MPL-2.0
//! The user's repository, and G7's own beside it.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::OwnedMutexGuard;

use super::{LIST_LIMIT, MAX_ALTERNATES, MAX_EXCLUDE, MAX_INDEX, PROBE_LIMIT, SHARE_OBJECTS};
use crate::host::git::run::{Call, GitError, Out};
use crate::host::git::{Place, path_parts_ok};

// ---- The user's repository ----

/// Where the thread's folder sits in the user's repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Work {
    pub top: PathBuf,
    /// The folder from the top level: empty, or ending in `/`.
    pub prefix: Vec<u8>,
    user_index: PathBuf,
    objects: PathBuf,
    exclude: PathBuf,
    index_lock: PathBuf,
    /// Present while a rebase, merge, cherry-pick, revert or bisect is in progress.
    states: Vec<PathBuf>,
}

const STATES: [&str; 6] =
    ["rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG"];

impl Work {
    /// Another git command holds the user's index (a commit waiting on its
    /// editor, say).
    pub fn locked(&self) -> bool {
        self.index_lock.symlink_metadata().is_ok()
    }

    pub fn in_progress(&self) -> bool {
        self.states.iter().any(|p| p.symlink_metadata().is_ok())
    }

    /// Either of the above.
    pub fn busy(&self) -> bool {
        self.locked() || self.in_progress()
    }

    /// The pathspec that limits a command to the folder; none at the top level.
    pub fn spec(&self) -> Vec<OsString> {
        match self.prefix.strip_suffix(b"/") {
            Some(folder) => vec![literal(b":(literal)", folder)],
            None => Vec::new(),
        }
    }

    /// The folder as one pathspec read from a file (`.` at the top level).
    pub fn spec_line(&self) -> Vec<u8> {
        let mut line = b":(literal)".to_vec();
        match self.prefix.strip_suffix(b"/") {
            Some(folder) => line.extend_from_slice(folder),
            None => line.push(b'.'),
        }
        line
    }

    /// `--git-dir` and `--work-tree` for G7's repository on this work tree.
    pub fn dirs(&self, place: &Place) -> [OsString; 2] {
        [
            literal(b"--git-dir=", place.repo.as_os_str().as_bytes()),
            literal(b"--work-tree=", self.top.as_os_str().as_bytes()),
        ]
    }

    /// The private index for this top level.
    pub fn index(&self, place: &Place) -> PathBuf {
        place.repo.join(format!("index-{:016x}", fnv1a(self.top.as_os_str().as_bytes())))
    }

    /// A call in G7's repository with this work tree and the private index.
    pub fn call(&self, place: &Place, limit: Duration) -> Call {
        Call::new(&self.top, limit).env("GIT_INDEX_FILE", self.index(place)).args(self.dirs(place))
    }
}

pub(super) fn literal(head: &[u8], tail: &[u8]) -> OsString {
    let mut bytes = head.to_vec();
    bytes.extend_from_slice(tail);
    OsStr::from_bytes(&bytes).to_owned()
}

/// A stable 64-bit hash (FNV-1a) for file names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Finds the folder's repository: [`GitError::NotGit`] when it isn't in a
/// work tree (git refuses it for its owner, too), [`GitError::Failed`] for a
/// repository G7 can't keep restore points for (SHA-256).
pub(crate) async fn probe(place: &Place, deadline: Instant) -> Result<Work, GitError> {
    let mut args: Vec<&str> = vec![
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--show-prefix",
        "--show-object-format",
    ];
    for path in ["index", "objects", "info/exclude", "index.lock"].iter().chain(STATES.iter()) {
        args.extend(["--git-path", path]);
    }
    let out = match place.git.run(Call::new(&place.folder, PROBE_LIMIT).args(args), deadline).await {
        Ok(out) => out,
        Err(GitError::Io(_)) => return Err(GitError::NotGit),
        Err(e) => return Err(e),
    };
    if !out.ok() {
        return Err(GitError::NotGit);
    }
    let lines: Vec<&[u8]> = out.stdout.split(|&b| b == b'\n').collect();
    let [top, prefix, format, index, objects, exclude, lock, states @ .., end] = lines.as_slice() else {
        return Err(GitError::NotGit);
    };
    if !end.is_empty() || states.len() != STATES.len() {
        return Err(GitError::NotGit);
    }
    if *format != b"sha1" {
        return Err(GitError::Failed("not a SHA-1 repository".into()));
    }
    let path = |raw: &[u8]| PathBuf::from(OsStr::from_bytes(raw));
    let top = path(top);
    let prefix_ok = prefix.is_empty() || prefix.strip_suffix(b"/").is_some_and(path_parts_ok);
    if !top.is_absolute() || !prefix_ok {
        return Err(GitError::NotGit);
    }
    Ok(Work {
        top,
        prefix: prefix.to_vec(),
        user_index: path(index),
        objects: path(objects),
        exclude: path(exclude),
        index_lock: path(lock),
        states: states.iter().map(|raw| path(raw)).collect(),
    })
}

/// The two locks an operation on a folder holds: G7's repository, then the
/// user's top level.
pub(crate) async fn hold(
    place: &Place,
    work: &Work,
    deadline: Instant,
) -> Result<(OwnedMutexGuard<()>, OwnedMutexGuard<()>), GitError> {
    let repo = place.git.lock(&place.repo, deadline).await?;
    let top = place.git.lock(&work.top, deadline).await?;
    Ok((repo, top))
}

/// `--git-dir` for calls that need no work tree.
pub(crate) fn git_dir(place: &Place) -> OsString {
    literal(b"--git-dir=", place.repo.as_os_str().as_bytes())
}

/// `HEAD` of the user's repository, read where the folder is.
pub(super) async fn user_head(place: &Place, deadline: Instant) -> Result<String, GitError> {
    let call = |args: &[&str]| Call::new(&place.folder, PROBE_LIMIT).args(args);
    let symbolic = place.git.run(call(&["symbolic-ref", "-q", "HEAD"]), deadline).await?;
    let name = match symbolic.code {
        Some(0) => String::from_utf8_lossy(symbolic.line()).into_owned(),
        Some(1) => "detached".to_owned(),
        _ => return Err(GitError::Failed(symbolic.why())),
    };
    let oid = place.git.run(call(&["rev-parse", "-q", "--verify", "HEAD^{commit}"]), deadline).await?;
    let oid = match oid.code {
        Some(0) => String::from_utf8_lossy(oid.line()).into_owned(),
        _ => "unborn".to_owned(),
    };
    let ok = |s: &str| !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic());
    if ok(&name) && ok(&oid) { Ok(format!("{name} {oid}")) } else { Err(GitError::Failed("odd HEAD".into())) }
}

/// Makes G7's repository when it isn't there; names the user's objects as
/// an alternate; copies the user's `info/exclude`; seeds the private index.
pub(super) async fn open_repo(place: &Place, work: &Work, deadline: Instant) -> Result<(), GitError> {
    let repo = &place.repo;
    if repo.join("HEAD").symlink_metadata().is_err() {
        let parent = repo.parent().ok_or_else(|| GitError::Failed("no checkpoints folder".into()))?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
        let name = repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fresh = parent.join(format!(".{name}.new-{}", stamp()));
        let init = Call::new(parent, LIST_LIMIT)
            .args(["init", "--bare", "--quiet", "--template=", "--object-format=sha1"])
            .arg(&fresh);
        let made = place.git.run(init, deadline).await.and_then(Out::check);
        let made = made.and_then(|_| -> Result<(), GitError> {
            fs::set_permissions(&fresh, fs::Permissions::from_mode(0o700))?;
            fs::rename(&fresh, repo).or_else(|e| if repo.join("HEAD").exists() { Ok(()) } else { Err(e) })?;
            Ok(())
        });
        let _ = fs::remove_dir_all(&fresh);
        made?;
    }
    let (repo, work, index) = (repo.clone(), work.clone(), work.index(place));
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        if SHARE_OBJECTS {
            borrow_objects(&repo, &work.objects)?;
            seed_index(&work.user_index, &index)?;
        }
        copy_exclude(&work.exclude, &repo.join("info").join("exclude"))
    })
    .await
    .map_err(|e| GitError::Failed(e.to_string()))??;
    Ok(())
}

fn stamp() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

/// Names `objects` in G7's repository's alternates, once.
fn borrow_objects(repo: &Path, objects: &Path) -> io::Result<()> {
    let want = objects.as_os_str().as_bytes();
    if !objects.is_absolute() || want.contains(&b'\n') {
        return Err(io::Error::other("an object directory G7 can't name"));
    }
    let file = repo.join("objects").join("info").join("alternates");
    let now = read_small(&file, 64 << 10)?.unwrap_or_default();
    let mut lines: Vec<&[u8]> = now.split(|&b| b == b'\n').filter(|l| !l.is_empty()).collect();
    if lines.contains(&want) {
        return Ok(());
    }
    let drop = (lines.len() + 1).saturating_sub(MAX_ALTERNATES);
    lines.drain(..drop);
    lines.push(want);
    let mut body = lines.join(&b'\n');
    body.push(b'\n');
    fs::create_dir_all(file.parent().unwrap_or(repo))?;
    replace(&file, &body, None)
}

/// Copies the user's index over the private one when the private one is
/// missing or older, keeping its mtime so git's racy-entry check works the
/// same on the copy.
fn seed_index(user: &Path, ours: &Path) -> io::Result<()> {
    let Ok(theirs) = fs::symlink_metadata(user) else { return Ok(()) };
    if !theirs.is_file() || theirs.len() > MAX_INDEX {
        return Ok(());
    }
    let stale = match fs::symlink_metadata(ours) {
        Ok(mine) => mine.modified()? < theirs.modified()?,
        Err(_) => true,
    };
    if !stale {
        return Ok(());
    }
    let Some(body) = read_small(user, MAX_INDEX)? else { return Ok(()) };
    replace(ours, &body, Some(theirs.modified()?))
}

/// The user's `info/exclude` (rules the user keeps out of `.gitignore`)
/// as G7's own, so the same files are ignored.
fn copy_exclude(user: &Path, ours: &Path) -> io::Result<()> {
    let body = read_small(user, MAX_EXCLUDE)?.unwrap_or_default();
    if read_small(ours, MAX_EXCLUDE)?.as_deref() == Some(&body[..]) {
        return Ok(());
    }
    fs::create_dir_all(ours.parent().unwrap_or(Path::new("/")))?;
    replace(ours, &body, None)
}

/// A regular file's bytes, read without following a link and at most
/// `max`; `None` when it isn't there. A link, another kind of file or a
/// longer one is an error.
pub(crate) fn read_small(path: &Path, max: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match open_nofollow(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max {
        return Err(io::Error::other("not a small regular file"));
    }
    let mut body = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take(max + 1).read_to_end(&mut body)?;
    if body.len() as u64 > max {
        return Err(io::Error::other("grew past its limit"));
    }
    Ok(Some(body))
}

fn open_nofollow(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )?;
    Ok(File::from(fd))
}

/// Writes `path` whole through a new file beside it.
fn replace(path: &Path, body: &[u8], mtime: Option<SystemTime>) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".new-{}", stamp()));
    let fresh = PathBuf::from(name);
    let written = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&fresh)?;
        file.write_all(body)?;
        if let Some(mtime) = mtime {
            file.set_modified(mtime)?;
        }
        drop(file);
        fs::rename(&fresh, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    written
}
