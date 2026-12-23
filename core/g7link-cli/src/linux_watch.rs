// SPDX-License-Identifier: GPL-3.0-or-later
//! Processes watched by their ID, and the desktop app asked to do it when it runs.

use anyhow::{Context, Result, anyhow};
use g7link_core::{TaskNotify, instance::socket_path};
use serde::Serialize;
use std::{
    fs,
    io::Write,
    os::unix::{
        io::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        net::UnixStream,
    },
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum DesktopRequest<'a> {
    TaskNotify {
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<&'a str>,
        task: &'a TaskNotify,
    },
}

pub fn is_desktop_running(data_dir: &Path) -> bool {
    let lock_path = data_dir.join("instance.lock");
    if let Ok(file) = fs::File::open(&lock_path) {
        // SAFETY: `file.as_raw_fd()` is a valid open file descriptor for the duration of this block.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            // SAFETY: Releasing the non-blocking probe lock immediately before closing `file`.
            unsafe {
                let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
            }
        } else {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
                || err.kind() == std::io::ErrorKind::WouldBlock
            {
                return true;
            }
        }
    }
    UnixStream::connect(socket_path(data_dir)).is_ok()
}

pub fn queue_desktop_task_notify(data_dir: &Path, device: Option<&str>, task: &TaskNotify) -> Result<()> {
    let dir = data_dir.join("requests");
    fs::create_dir_all(&dir).context("can't create desktop requests directory")?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!("{nanos:024}-{}-{seq:04}", std::process::id());
    let partial = dir.join(format!("{name}.tmp"));
    let final_path = dir.join(format!("{name}.json"));
    let payload = serde_json::to_vec(&DesktopRequest::TaskNotify { device, task })?;
    let mut file = fs::File::create(&partial)?;
    file.write_all(&payload)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&partial, &final_path)?;

    if let Ok(mut stream) = UnixStream::connect(socket_path(data_dir)) {
        let _ = writeln!(stream, "{}", final_path.display());
        let _ = stream.flush();
    }
    Ok(())
}

#[derive(Debug)]
pub struct WatchedProcess {
    pub pid: u32,
    pub name: String,
    pub started_epoch_ms: u64,
    pidfd: Option<OwnedFd>,
}

fn parse_proc_stat_comm(stat_content: &str) -> Option<String> {
    let open = stat_content.find('(')?;
    let close = stat_content.rfind(')')?;
    if close <= open + 1 {
        return None;
    }
    let comm = stat_content[open + 1..close].trim();
    (!comm.is_empty()).then(|| comm.to_owned())
}

fn parse_started_epoch_ms(stat_content: &str) -> Option<u64> {
    let close = stat_content.rfind(')')?;
    let after_comm = stat_content.get(close + 1..)?;
    // Field 22 in `/proc/<pid>/stat` is `starttime` (19th 0-indexed token after `(comm)`).
    let starttime_ticks: u64 = after_comm.split_whitespace().nth(19)?.parse().ok()?;

    let proc_stat = fs::read_to_string("/proc/stat").ok()?;
    let btime_secs: u64 = proc_stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;

    // SAFETY: `sysconf(_SC_CLK_TCK)` is a thread-safe POSIX query with no pointer arguments.
    let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if clk_tck <= 0 {
        return None;
    }
    let offset_ms = (u128::from(starttime_ticks) * 1000) / (clk_tck as u128);
    Some(btime_secs.saturating_mul(1000).saturating_add(offset_ms as u64))
}

pub fn open_process(pid: u32) -> Result<WatchedProcess> {
    let stat_path = format!("/proc/{pid}/stat");
    let stat_content = fs::read_to_string(&stat_path)
        .map_err(|_| anyhow!("cannot open PID {pid}: process does not exist"))?;

    let name = fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| parse_proc_stat_comm(&stat_content))
        .unwrap_or_else(|| format!("PID {pid}"));

    let started_epoch_ms = parse_started_epoch_ms(&stat_content).unwrap_or(0);

    let pidfd = if (pid as libc::pid_t) > 0 {
        // SAFETY: `SYS_pidfd_open` with flags=0 returns a new file descriptor on success or -1 on error.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0 as libc::c_uint) };
        if raw >= 0 {
            // SAFETY: `raw` is a valid, freshly opened file descriptor returned by `pidfd_open`.
            Some(unsafe { OwnedFd::from_raw_fd(raw as RawFd) })
        } else {
            None
        }
    } else {
        None
    };

    Ok(WatchedProcess { pid, name, started_epoch_ms, pidfd })
}

fn proc_stat_alive(pid: u32) -> bool {
    let Ok(stat_content) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close) = stat_content.rfind(')') else {
        return false;
    };
    let state = stat_content.get(close + 1..).and_then(|s| s.split_whitespace().next()).unwrap_or("");
    !matches!(state, "Z" | "X" | "x")
}

pub fn wait_process(proc: WatchedProcess) -> Duration {
    let started_wait = Instant::now();
    if let Some(fd) = proc.pidfd.as_ref() {
        let mut pfd = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        loop {
            // SAFETY: `pfd` is a valid single-element `pollfd` referencing an open `pidfd`.
            let rc = unsafe { libc::poll(&mut pfd, 1, -1) };
            if rc >= 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EINTR) {
                break;
            }
        }
    } else {
        while proc_stat_alive(proc.pid) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let waited = started_wait.elapsed();
    if proc.started_epoch_ms == 0 {
        waited
    } else {
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Duration::from_millis(now_ms.saturating_sub(proc.started_epoch_ms)).max(waited)
    }
}
