// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user means to say, to read while recording. It's kept on this
//! computer, for this user only, and no recording has any of it.

use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use crate::atomic_file;

use super::data_dir;

const NOTES: &str = "recorder-notes.txt";
/// More than anybody reads out. A longer text isn't taken.
const MOST: u64 = 1 << 20;

fn load(folder: &Path) -> io::Result<String> {
    let mut text = String::new();
    fs::File::open(folder.join(NOTES))?.take(MOST).read_to_string(&mut text)?;
    Ok(text)
}

fn save(folder: &Path, text: &str) -> io::Result<()> {
    let path = folder.join(NOTES);
    if text.is_empty() {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if text.len() as u64 > MOST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    atomic_file::write(&path, text.as_bytes())
}

pub(crate) fn text() -> String {
    load(data_dir()).unwrap_or_else(|error| {
        if error.kind() != io::ErrorKind::NotFound {
            tracing::warn!(%error, "can't read the speaker's notes");
        }
        String::new()
    })
}

/// Whether they're saved now.
pub(crate) fn keep(text: &str) -> bool {
    let saved = save(data_dir(), text);
    if let Err(error) = &saved {
        tracing::warn!(%error, "can't save the speaker's notes");
    }
    saved.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn notes_are_kept_for_this_user_only() {
        let folder = tempfile::tempdir().expect("a folder");
        assert_eq!(load(folder.path()).expect_err("none yet").kind(), io::ErrorKind::NotFound);
        save(folder.path(), "").expect("nothing to delete");
        save(folder.path(), "Hello, I'm…\nSecond line").expect("saved");
        assert_eq!(load(folder.path()).expect("read"), "Hello, I'm…\nSecond line");
        let mode = fs::metadata(folder.path().join(NOTES)).expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(save(folder.path(), &"x".repeat(MOST as usize + 1)).is_err());
        assert_eq!(load(folder.path()).expect("read"), "Hello, I'm…\nSecond line", "the old ones stay");
        save(folder.path(), "").expect("deleted");
        assert!(!folder.path().join(NOTES).exists(), "nothing is left of them");
    }
}
