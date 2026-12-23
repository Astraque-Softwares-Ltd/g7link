// SPDX-License-Identifier: GPL-3.0-or-later
//! Mounting a folder with fusermount, and the thread that answers the kernel for it.

use std::{
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

use super::{
    MountedDevice, lock,
    protocol::{FuseInHeader, read_struct},
    requests::handle_fuse_request,
};

const MAX_FUSE_MSG_LEN: usize = 256 * 1024;

fn find_fusermount_binary() -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let extra = [Path::new("/usr/bin"), Path::new("/bin"), Path::new("/usr/sbin"), Path::new("/sbin")];
    for candidate_name in ["fusermount3", "fusermount"] {
        let found =
            std::env::split_paths(&path_var).chain(extra.into_iter().map(Path::to_path_buf)).any(|dir| {
                let p = dir.join(candidate_name);
                fs::metadata(p).is_ok_and(|m| m.is_file() && (m.mode() & 0o111 != 0))
            });
        if found {
            return Some(candidate_name);
        }
    }
    None
}

/// A mount left by a copy of the app that ended without unmounting (a crash,
/// `kill -9`) answers every access with "transport endpoint is not connected"
/// and blocks a new mount at the same place: detach it first.
pub(super) fn clear_stale_mount(mount_path: &Path) {
    let disconnected = fs::metadata(mount_path).err().and_then(|e| e.raw_os_error()) == Some(libc::ENOTCONN);
    let listed =
        fs::read_to_string("/proc/self/mounts").is_ok_and(|mounts| is_listed_mount(&mounts, mount_path));
    if disconnected || listed {
        tracing::info!("detaching a phone storage mount left by an earlier run");
        unmount_fuse_path(mount_path);
    }
}

/// Whether `/proc/self/mounts` text lists a G7 Link FUSE mount at `path`
/// (mount points there escape spaces, tabs, newlines and backslashes as octal).
pub(crate) fn is_listed_mount(mounts: &str, path: &Path) -> bool {
    fn unescape(field: &str) -> String {
        let mut out = String::with_capacity(field.len());
        let mut chars = field.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                let code: String = chars.by_ref().take(3).collect();
                match u8::from_str_radix(&code, 8) {
                    Ok(byte) => out.push(char::from(byte)),
                    Err(_) => {
                        out.push('\\');
                        out.push_str(&code);
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }
    let wanted = path.to_string_lossy();
    mounts.lines().any(|line| {
        let mut fields = line.split(' ');
        let (_source, Some(point), Some(kind)) = (fields.next(), fields.next(), fields.next()) else {
            return false;
        };
        kind == "fuse.g7link" && unescape(point) == wanted
    })
}

pub(super) fn unmount_fuse_path(mount_path: &Path) {
    for bin in ["fusermount3", "fusermount"] {
        if let Ok(status) = Command::new(bin)
            .args(["-u", "-z", "--"])
            .arg(mount_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            && status.success()
        {
            return;
        }
    }
}

#[repr(C)]
#[allow(dead_code)]
union CmsgAligned {
    cmsg: libc::cmsghdr,
    buf: [u8; 64],
}

fn recv_fd_via_scm_rights(sock_fd: i32) -> Option<OwnedFd> {
    let tv = libc::timeval { tv_sec: 5, tv_usec: 0 };
    // SAFETY: setting `SO_RCVTIMEO` on a valid socket fd.
    unsafe {
        let _ = libc::setsockopt(
            sock_fd,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const tv).cast(),
            std::mem::size_of::<libc::timeval>() as u32,
        );
    }

    let mut data_buf = [0u8; 1];
    let mut iov = libc::iovec { iov_base: data_buf.as_mut_ptr().cast(), iov_len: data_buf.len() };
    let mut cmsg_storage = CmsgAligned { buf: [0u8; 64] };
    // SAFETY: `CMSG_SPACE` is a pure size calculation macro.
    let cmsg_space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<i32>() as u32) as usize };

    // SAFETY: zero-initializing `msghdr` and setting pointers to live stack buffers.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &raw mut iov;
    msg.msg_iovlen = 1;
    // SAFETY: accessing the union byte buffer for `msg_control`.
    msg.msg_control = unsafe { cmsg_storage.buf.as_mut_ptr().cast() };
    msg.msg_controllen = cmsg_space as _;

    // SAFETY: `msg` references live stack buffers and `sock_fd` is open.
    let n = unsafe { libc::recvmsg(sock_fd, &mut msg, 0) };
    if n < 0 {
        return None;
    }

    // SAFETY: walking the kernel-populated control message headers.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let fd_ptr = libc::CMSG_DATA(cmsg).cast::<i32>();
                let received_fd = std::ptr::read_unaligned(fd_ptr);
                if received_fd >= 0 {
                    let _ = libc::fcntl(received_fd, libc::F_SETFD, libc::FD_CLOEXEC);
                    return Some(OwnedFd::from_raw_fd(received_fd));
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    None
}

fn open_fuse_mount(mount_path: &Path) -> Option<OwnedFd> {
    let fusermount_bin = find_fusermount_binary()?;
    unmount_fuse_path(mount_path);

    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::create_dir_all(mount_path);
        let _ = fs::set_permissions(mount_path, fs::Permissions::from_mode(0o700));
    }

    let mut sv = [0i32; 2];
    // SAFETY: creating a connected Unix stream socket pair.
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) }
        != 0
    {
        return None;
    }
    let parent_sock = sv[0];
    let child_sock = sv[1];

    // Clear FD_CLOEXEC on `child_sock` so `fusermount3` inherits `_FUSE_COMMFD`.
    // SAFETY: `child_sock` is a valid open descriptor from `socketpair`.
    unsafe {
        let _ = libc::fcntl(child_sock, libc::F_SETFD, 0);
    }

    let child_res = Command::new(fusermount_bin)
        .env("_FUSE_COMMFD", child_sock.to_string())
        .args(["-o", "rw,nosuid,nodev,default_permissions,fsname=g7link,subtype=g7link", "--"])
        .arg(mount_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    // SAFETY: parent no longer needs `child_sock` after spawning.
    unsafe {
        let _ = libc::close(child_sock);
    }

    let mut child = match child_res {
        Ok(c) => c,
        Err(_) => {
            // SAFETY: closing `parent_sock` on spawn error.
            unsafe {
                let _ = libc::close(parent_sock);
            }
            return None;
        }
    };

    let fuse_fd = recv_fd_via_scm_rights(parent_sock);
    // SAFETY: closing `parent_sock` after receiving the `/dev/fuse` fd.
    unsafe {
        let _ = libc::close(parent_sock);
    }
    let _ = child.wait();
    fuse_fd
}

pub(super) fn mount_worker(mounted: &Arc<MountedDevice>) {
    if mounted.stop.load(Ordering::Acquire) {
        return;
    }
    let Some(fuse_fd) = open_fuse_mount(&mounted.mount_path) else {
        tracing::warn!(
            path = %mounted.mount_path.display(),
            "FUSE mount unavailable (ensure /dev/fuse and fusermount3 are installed)"
        );
        *lock(&mounted.died_at) = Some(Instant::now());
        return;
    };

    let raw_fd = fuse_fd.as_raw_fd();
    let mut buf = vec![0u8; MAX_FUSE_MSG_LEN];
    let hdr_size = std::mem::size_of::<FuseInHeader>();

    while !mounted.stop.load(Ordering::Acquire) {
        let mut pfd = [libc::pollfd { fd: raw_fd, events: libc::POLLIN, revents: 0 }];
        // SAFETY: `pfd` is a valid 1-element `pollfd` array.
        let prc = unsafe { libc::poll(pfd.as_mut_ptr(), 1, 500) };
        if mounted.stop.load(Ordering::Acquire) {
            break;
        }
        if prc < 0 {
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EINTR {
                continue;
            }
            break;
        }
        if prc == 0 || (pfd[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
            if (pfd[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                break;
            }
            continue;
        }
        if (pfd[0].revents & libc::POLLIN) == 0 {
            continue;
        }

        // SAFETY: `buf` is a valid mutable heap buffer and `raw_fd` is our open `/dev/fuse` descriptor.
        let n = unsafe { libc::read(raw_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EINTR || err == libc::EAGAIN {
                continue;
            }
            // ENODEV means the filesystem was unmounted.
            break;
        }
        let n = n as usize;
        if n < hdr_size {
            continue;
        }
        let Some(hdr) = read_struct::<FuseInHeader>(&buf[..hdr_size]) else {
            continue;
        };
        let body = &buf[hdr_size..n];
        if !handle_fuse_request(raw_fd, &mounted.fuse_state, hdr, body) {
            break;
        }
    }

    drop(fuse_fd);
    unmount_fuse_path(&mounted.mount_path);
    *lock(&mounted.died_at) = Some(Instant::now());
}
