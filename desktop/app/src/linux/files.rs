// SPDX-License-Identifier: GPL-3.0-or-later
//! What the standard library can't do with files.

use std::{ffi::CString, fs, io, os::unix::ffi::OsStrExt, path::Path};

/// Renames a file, but never over another one.
pub(crate) fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from_c, to_c) = (c(from)?, c(to)?);
    // SAFETY: both are NUL-terminated and live through the call.
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from_c.as_ptr(),
            libc::AT_FDCWD,
            to_c.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // A file system that can't do it in one step.
        Some(libc::EINVAL | libc::ENOSYS) => {
            if to.symlink_metadata().is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_never_moves_over_another_one() {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join(name);
        fs::write(at("a"), "a").expect("written");
        fs::write(at("b"), "b").expect("written");
        let error = move_file(&at("a"), &at("b")).expect_err("there's one already");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(at("b")).expect("still there"), b"b");
        move_file(&at("a"), &at("c")).expect("moved");
        assert!(!at("a").exists() && at("c").exists());
    }
}
