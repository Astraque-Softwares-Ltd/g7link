// SPDX-License-Identifier: MPL-2.0
//! The host's process, and whether it should give way to this build's.

use std::io::{self, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::paths::euid;
use super::{ClientError, DELETED, EXIT_POLL, HOST_EXE_NAME, MAX_STAT};

pub(super) fn is_not_running(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
}

// ---- Replacing an outdated host ----

/// `a` is an older version than `b`: dotted numbers compared in order,
/// anything after `-` or `+` ignored. `false` when either can't be read.
pub fn is_older(a: &str, b: &str) -> bool {
    fn parts(version: &str) -> Option<Vec<u64>> {
        let core = version.trim().split(['-', '+']).next()?;
        core.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u64>>>().filter(|p| !p.is_empty())
    }
    let (Some(mut a), Some(mut b)) = (parts(a), parts(b)) else { return false };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a < b
}

/// Why a running host should give way to this build's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outdated {
    /// It reports an older version.
    Older,
    /// Its program file was replaced or removed since it started, as a
    /// package upgrade does.
    Replaced,
}

/// The host process behind a connection, as `/proc` showed it right after
/// `hello`: a signal goes to it only while the same pid still has the same
/// start time and program, never to a process that reused the pid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostProcess {
    pub(super) pid: u32,
    /// Field 22 of `/proc/<pid>/stat`: clock ticks after boot.
    pub(super) start_ticks: u64,
    /// `/proc/<pid>/exe`, " (deleted)" included once the file is gone.
    pub(super) exe: PathBuf,
}

fn read_small(path: &Path, limit: u64) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(limit).read_to_string(&mut text).ok()?;
    Some(text)
}

impl HostProcess {
    /// `pid` under `proc_root` (`/proc`), when it is a live `g7-agents` run by
    /// this user.
    pub fn read(proc_root: &Path, pid: u32) -> Option<HostProcess> {
        if pid == 0 {
            return None;
        }
        let dir = proc_root.join(pid.to_string());
        if std::fs::metadata(&dir).ok()?.uid() != euid() {
            return None;
        }
        let stat = read_small(&dir.join("stat"), MAX_STAT)?;
        // Fields after the last `)`, so a `)` in the command name can't shift them.
        let fields: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
        if matches!(fields.first(), Some(&("Z" | "X" | "x"))) {
            return None;
        }
        let start_ticks = fields.get(19)?.parse().ok()?;
        let exe = std::fs::read_link(dir.join("exe")).ok()?;
        let bytes = exe.as_os_str().as_bytes();
        let file = Path::new(std::ffi::OsStr::from_bytes(bytes.strip_suffix(DELETED).unwrap_or(bytes)));
        (file.file_name()? == HOST_EXE_NAME).then_some(HostProcess { pid, start_ticks, exe })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Its program file was replaced or removed since it started.
    pub fn exe_replaced(&self) -> bool {
        self.exe.as_os_str().as_bytes().ends_with(DELETED)
    }

    /// Sends SIGTERM to this process if it is still the one that was read: a
    /// pidfd pins whatever has the pid now, its start time and program are
    /// checked again, and the signal goes through the pidfd, so it can't
    /// reach a process that reused the pid.
    pub(super) fn terminate(&self, proc_root: &Path) -> Result<(), ClientError> {
        let raw = i32::try_from(self.pid).map_err(|_| ClientError::NotStopped)?;
        let pid = rustix::process::Pid::from_raw(raw).ok_or(ClientError::NotStopped)?;
        let pidfd: OwnedFd = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
            .map_err(io::Error::from)?;
        if HostProcess::read(proc_root, self.pid).as_ref() != Some(self) {
            return Err(ClientError::NotStopped);
        }
        rustix::process::pidfd_send_signal(&pidfd, rustix::process::Signal::TERM).map_err(io::Error::from)?;
        Ok(())
    }

    /// Waits until this process has exited (gone, a zombie, or its pid
    /// taken by another), at most `limit`.
    pub(super) async fn exited(&self, proc_root: &Path, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if HostProcess::read(proc_root, self.pid).as_ref() != Some(self) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(EXIT_POLL).await;
        }
    }
}
