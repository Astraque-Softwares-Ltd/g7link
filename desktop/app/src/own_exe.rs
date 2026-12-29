// SPDX-License-Identifier: GPL-3.0-or-later
//! Where this program's own file is, also once an update has put a newer one
//! in its place: Linux then says the running one is at `… (deleted)`, a path
//! that can't be opened, started or written into a menu entry.

use std::{
    ffi::OsStr,
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

const REPLACED: &[u8] = b" (deleted)";

/// The path of this program's file.
pub fn path() -> io::Result<PathBuf> {
    std::env::current_exe().map(|exe| if exe.exists() { exe } else { without_mark(&exe) })
}

fn without_mark(exe: &Path) -> PathBuf {
    let bytes = exe.as_os_str().as_bytes();
    PathBuf::from(OsStr::from_bytes(bytes.strip_suffix(REPLACED).unwrap_or(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_programs_path_is_where_the_new_one_is() {
        let installed = Path::new("/usr/lib/g7link/g7link-desktop");
        assert_eq!(without_mark(Path::new("/usr/lib/g7link/g7link-desktop (deleted)")), installed);
        assert_eq!(without_mark(installed), installed);
        assert!(path().unwrap().is_file());
    }

    /// What Linux itself says once the file has been replaced, not what we think it says.
    #[test]
    fn linux_marks_a_replaced_program_as_we_expect() {
        let dir = tempfile::tempdir().unwrap();
        // Copied by another process: a file this one had open for writing may count as busy.
        let copy = |to: &Path| {
            assert!(std::process::Command::new("cp").arg("/bin/sleep").arg(to).status().unwrap().success());
        };
        // By its own name: where one program is all of coreutils, it goes by that.
        let program = dir.path().join("sleep");
        copy(&program);
        let mut child = std::process::Command::new(&program).arg("20").spawn().unwrap();
        let new = dir.path().join("new");
        copy(&new);
        std::fs::rename(&new, &program).unwrap();
        let said = std::fs::read_link(format!("/proc/{}/exe", child.id())).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!said.exists());
        assert_eq!(without_mark(&said), std::fs::canonicalize(&program).unwrap());
    }
}
