// SPDX-License-Identifier: MPL-2.0
//! Where the running desktop app listens for other launches and the CLI.

use std::{
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
};

const SOCKET_FILE: &str = "instance.sock";
/// A Unix socket's path has to fit in 108 bytes.
const MAX_PATH_LEN: usize = 100;
const MAX_RUNTIME_DIR_LEN: usize = 64;

/// The socket of the app running on `data_dir`: in it, or in a private folder
/// of its own under the runtime folder when that path is too long for a socket.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.as_os_str().as_bytes().len() <= MAX_RUNTIME_DIR_LEN)
        .unwrap_or_else(std::env::temp_dir);
    socket_path_in(data_dir, &runtime)
}

fn socket_path_in(data_dir: &Path, runtime: &Path) -> PathBuf {
    let direct = data_dir.join(SOCKET_FILE);
    if direct.as_os_str().as_bytes().len() <= MAX_PATH_LEN {
        return direct;
    }
    let canonical = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let hash = fnv1a_64(canonical.as_os_str().as_bytes());
    let uid = user_id();
    let dir = runtime.join(format!("nl-{uid}-{hash:016x}"));
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    let ours = fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir() && meta.uid() == uid);
    if ours { dir.join(SOCKET_FILE) } else { direct }
}

#[allow(unsafe_code)]
fn user_id() -> u32 {
    // SAFETY: takes nothing and can't fail.
    unsafe { libc::geteuid() }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn a_long_data_folder_still_gets_a_socket() {
        let root = tempfile::tempdir().unwrap();
        let runtime = tempfile::tempdir().unwrap();
        assert_eq!(socket_path_in(root.path(), runtime.path()), root.path().join(SOCKET_FILE));

        let long = root.path().join("a-long-folder-name".repeat(8));
        fs::create_dir_all(&long).unwrap();
        let socket = socket_path_in(&long, runtime.path());
        assert!(socket.starts_with(runtime.path()));
        assert_eq!(socket, socket_path_in(&long, runtime.path()), "both sides find the same one");
        UnixListener::bind(&socket).unwrap();
    }
}
