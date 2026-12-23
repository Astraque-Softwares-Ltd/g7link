// SPDX-License-Identifier: MPL-2.0
//! Where the socket, the host's program and its state are, and starting the host.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{BIN_ENV, ClientError, SOCKET_ENV};

// ---- Paths ----

fn absolute_env(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name)?;
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

/// This process's effective uid.
pub fn euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// The directory that holds the socket and the host's lock:
/// `$XDG_RUNTIME_DIR/g7-agents`, or `/tmp/g7-agents-<uid>` without it.
pub fn default_runtime_dir() -> PathBuf {
    match absolute_env("XDG_RUNTIME_DIR") {
        Some(dir) => dir.join("g7-agents"),
        None => PathBuf::from(format!("/tmp/g7-agents-{}", euid())),
    }
}

/// The socket path: `$G7_AGENTS_SOCKET`, else `host.sock` in
/// [`default_runtime_dir`].
pub fn socket_path() -> PathBuf {
    absolute_env(SOCKET_ENV).unwrap_or_else(|| default_runtime_dir().join("host.sock"))
}

/// Checks `dir` is a real directory owned by this user with no access for
/// anyone else. `Ok(false)` when it doesn't exist.
pub fn check_private_dir(dir: &Path) -> Result<bool, ClientError> {
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if !meta.file_type().is_dir() || meta.uid() != euid() || meta.permissions().mode() & 0o077 != 0 {
        return Err(ClientError::Insecure(dir.to_owned()));
    }
    Ok(true)
}

/// Creates `dir` (and its parents) with mode 0700 if missing, then checks
/// it is private.
pub fn ensure_private_dir(dir: &Path) -> Result<(), ClientError> {
    if !check_private_dir(dir)? {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        // The umask may have narrowed the mode; widen nothing, only fix ours.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        if !check_private_dir(dir)? {
            return Err(ClientError::Insecure(dir.to_owned()));
        }
    }
    Ok(())
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn search_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| is_executable_file(p))
}

/// Where the host binary is, first hit wins: `$G7_AGENTS_BIN`; `g7-agents`
/// beside the current executable; `/usr/lib/g7link/g7-agents`; `g7-agents`
/// on `PATH`; `$XDG_DATA_HOME/g7link-app/g7-agents`; `/opt/g7link/g7-agents`.
pub fn find_host_binary() -> Option<PathBuf> {
    let mut candidates = Vec::with_capacity(6);
    if let Some(path) = absolute_env(BIN_ENV) {
        candidates.push(path);
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        candidates.push(dir.join("g7-agents"));
    }
    candidates.push(PathBuf::from("/usr/lib/g7link/g7-agents"));
    if let Some(found) = candidates.iter().find(|p| is_executable_file(p)) {
        return Some(found.clone());
    }
    if let Some(found) = search_path("g7-agents") {
        return Some(found);
    }
    let data_home =
        absolute_env("XDG_DATA_HOME").or_else(|| absolute_env("HOME").map(|home| home.join(".local/share")));
    let mut rest = Vec::with_capacity(2);
    if let Some(data) = data_home {
        rest.push(data.join("g7link-app/g7-agents"));
    }
    rest.push(PathBuf::from("/opt/g7link/g7-agents"));
    rest.into_iter().find(|p| is_executable_file(p))
}

/// `$XDG_STATE_HOME/g7-agents`, where the host's log goes.
pub fn state_dir() -> Option<PathBuf> {
    absolute_env("XDG_STATE_HOME")
        .or_else(|| absolute_env("HOME").map(|home| home.join(".local/state")))
        .map(|dir| dir.join("g7-agents"))
}

/// Starts `<bin> serve` detached: its own process group, stdin and stdout
/// on `/dev/null`, stderr appended to `host.log` in [`state_dir`].
pub fn spawn_host(bin: &Path) -> io::Result<()> {
    let stderr = state_dir()
        .and_then(|dir| {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).ok()?;
            std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(dir.join("host.log")).ok()
        })
        .map_or_else(Stdio::null, Stdio::from);
    let mut child = Command::new(bin)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .process_group(0)
        .spawn()?;
    // Reap it when it exits so it never lingers as a zombie of ours.
    std::thread::Builder::new().name("g7-agents-reaper".into()).spawn(move || {
        let _ = child.wait();
    })?;
    Ok(())
}
