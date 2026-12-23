// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing a file from the phone into a rule's folder on the PC, and moving the PC's own
//! copy aside for it.

use std::{
    collections::BTreeSet,
    fs::File,
    io::{Error, ErrorKind},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, UNIX_EPOCH},
};

use g7link_core::{DeviceId, Node};

use super::{
    listing::pc_file_now,
    plan::{MAX_NAME_BYTES, shortened},
};
use crate::sys::confined::ConfinedDir;

const STREAM_CHUNK_SIZE: usize = 64 * 1024;

/// Conflict copies of one file made in one day. After that many, both sides stay as they are.
const MAX_CONFLICT_COPIES: u32 = 100;

/// `rel_path`'s folders, outermost first, and its file name.
fn split_rel_path(rel_path: &str) -> (Vec<&str>, &str) {
    match rel_path.rsplit_once('/') {
        Some((dirs, name)) => (dirs.split('/').collect(), name),
        None => (Vec::new(), rel_path),
    }
}

/// A `.g7link.part` file a received file is written to, opened inside its sync
/// folder. Nothing below the folder may be a link: one there could lead outside it.
#[derive(Debug)]
pub(super) struct PartFile {
    dir: ConfinedDir,
    part_name: String,
    name: String,
    path: PathBuf,
}

impl PartFile {
    /// Opens a new part for `rel_path` under `root`, making its folders.
    pub(super) fn create(root: &Path, rel_path: &str) -> std::io::Result<(Self, std::fs::File)> {
        let (dirs, name) = split_rel_path(rel_path);
        let dir = ConfinedDir::open(root, &dirs, true)?;
        let part_name = format!(".{}.g7link.part", shortened(name, MAX_NAME_BYTES - "..g7link.part".len()));
        // One left by a pass that was cut short.
        let _ = dir.remove_file(&part_name);
        let file = dir.create_new(&part_name)?;
        Ok((Self { dir, part_name, name: name.to_owned(), path: root.join(rel_path) }, file))
    }

    /// Checks `file` holds `len` bytes hashing to `hash` and that the PC still has what
    /// was `planned` under its name, then gives it that name and the phone's date. The
    /// part is removed otherwise.
    pub(super) fn place(
        &self,
        mut file: std::fs::File,
        len: u64,
        hash: blake3::Hash,
        modified_ms: i64,
        planned: Option<(u64, i64)>,
    ) -> std::io::Result<()> {
        let placed = verify_part(&mut file, len, hash)
            .and_then(|()| self.check_part(&file))
            .and_then(|()| check_planned(&self.path, planned))
            .and_then(|()| self.dir.rename(&self.part_name, &self.name));
        match placed {
            Ok(()) => keep_phone_date(&file, modified_ms),
            Err(_) => self.discard(&file),
        }
        placed
    }

    /// Fails unless the part is still `file`. Another rule with the same PC folder may
    /// have started one for a file of the same name.
    fn check_part(&self, file: &File) -> std::io::Result<()> {
        if is_file_at(file, &self.path.with_file_name(&self.part_name)) {
            Ok(())
        } else {
            Err(Error::other("another rule is writing a file with its name"))
        }
    }

    fn discard(&self, file: &File) {
        if self.check_part(file).is_ok() {
            let _ = self.dir.remove_file(&self.part_name);
        }
    }
}

/// Whether `file` holds `len` bytes that hash to `hash`, as read back from disk.
fn verify_part(file: &mut std::fs::File, len: u64, hash: blake3::Hash) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};

    file.seek(SeekFrom::Start(0))?;
    let on_disk = file.metadata()?.len();
    let mut hasher = blake3::Hasher::new();
    std::io::copy(file, &mut hasher)?;
    if on_disk != len || hasher.finalize() != hash {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "staged file size or BLAKE3 hash mismatch",
        ));
    }
    Ok(())
}

/// Streams a chunked reader to a `.g7link.part` temporary file, verifies
/// that the byte count and BLAKE3 digest match the written file on disk, and
/// atomically renames the temporary file to `rel_path` under `root`.
#[cfg(test)]
pub async fn write_verified_part_file<R>(
    mut reader: R,
    expected_len: u64,
    root: &Path,
    rel_path: &str,
) -> std::io::Result<blake3::Hash>
where
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (part, file) = PartFile::create(root, rel_path)?;
    let mut file = tokio::fs::File::from_std(file);
    let mut stream_hasher = blake3::Hasher::new();
    let mut written = 0u64;
    let mut buf = vec![0u8; STREAM_CHUNK_SIZE];

    let write_res: std::io::Result<()> = async {
        loop {
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > expected_len {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stream exceeded expected length",
                ));
            }
            stream_hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).await?;
        }
        if written != expected_len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "stream ended before expected length",
            ));
        }
        file.flush().await?;
        file.sync_all().await?;
        Ok(())
    }
    .await;

    let file = file.into_std().await;
    if let Err(err) = write_res {
        part.discard(&file);
        return Err(err);
    }
    let streamed_hash = stream_hasher.finalize();
    part.place(file, expected_len, streamed_hash, 0, None)?;
    Ok(streamed_hash)
}

pub(super) async fn pull_phone_file_streaming(
    node: &Node,
    peer: DeviceId,
    remote: String,
    root: &Path,
    rel_path: &str,
    planned: Option<(u64, i64)>,
    keep_as: Option<String>,
) -> std::io::Result<Option<(u64, i64)>> {
    use tokio::io::AsyncWriteExt;

    let planned = match keep_as {
        None => planned,
        Some(keep_as) => {
            let (root, rel_path) = (root.to_owned(), rel_path.to_owned());
            tokio::task::spawn_blocking(move || move_aside(&root, &rel_path, planned, &keep_as))
                .await
                .map_err(Error::other)??;
            // Nothing has its name now.
            None
        }
    };
    let Ok((meta, mut recv)) = node.storage_read_stream(peer, remote, 0, None).await else {
        return Ok(None);
    };
    if meta.length != meta.size {
        return Ok(None);
    }
    let created = tokio::task::spawn_blocking({
        let (root, rel_path) = (root.to_owned(), rel_path.to_owned());
        move || PartFile::create(&root, &rel_path)
    })
    .await;
    let (part, file) = match created {
        Ok(Ok(created)) => created,
        Ok(Err(error)) => {
            tracing::warn!(%error, "can't write a synced file inside its folder");
            return Ok(None);
        }
        Err(_) => return Ok(None),
    };
    let mut file = tokio::fs::File::from_std(file);
    let mut stream_hasher = blake3::Hasher::new();
    let mut written = 0u64;

    let ok = async {
        while let Some(chunk) = recv.read_chunk(STREAM_CHUNK_SIZE).await.ok()? {
            if chunk.is_empty() {
                break;
            }
            written = written.saturating_add(chunk.len() as u64);
            if written > meta.length {
                return None;
            }
            stream_hasher.update(&chunk);
            file.write_all(&chunk).await.ok()?;
        }
        if written != meta.length {
            return None;
        }
        file.flush().await.ok()?;
        file.sync_all().await.ok()?;
        Some(())
    }
    .await;

    let file = file.into_std().await;
    let streamed_hash = stream_hasher.finalize();
    let (length, modified) = (meta.length, meta.modified);
    let placed = tokio::task::spawn_blocking(move || match ok {
        Some(()) => part.place(file, length, streamed_hash, modified, planned).map(|()| true),
        None => {
            part.discard(&file);
            Ok(false)
        }
    })
    .await
    .unwrap_or(Ok(false))?;
    Ok(placed.then_some((meta.size, meta.modified)))
}

/// Fails unless the file at `path` is still what the pass was `planned` against (`None`:
/// there was none), so a change made since is left for the next pass to find.
pub(super) fn check_planned(path: &Path, planned: Option<(u64, i64)>) -> std::io::Result<()> {
    if pc_file_now(path)? == planned { Ok(()) } else { Err(Error::other("it changed during the pass")) }
}

/// Moves the PC's copy of `rel_path`, as `planned`, aside to `conflict_rel_path` in the
/// same folder. When that's another conflict's copy already, a number is added.
pub(super) fn move_aside(
    root: &Path,
    rel_path: &str,
    planned: Option<(u64, i64)>,
    conflict_rel_path: &str,
) -> std::io::Result<()> {
    let (dirs, name) = split_rel_path(rel_path);
    let (_, conflict_name) = split_rel_path(conflict_rel_path);
    let dir = ConfinedDir::open(root, &dirs, false)?;
    let path = root.join(rel_path);
    check_planned(&path, planned)?;
    for copy in 1..=MAX_CONFLICT_COPIES {
        let free_name = numbered_name(conflict_name, copy);
        // A name is free if it can be made. The empty file holds it until the move.
        let held = match dir.create_new(&free_name) {
            Ok(held) => held,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let moved = dir.rename(name, &free_name);
        // A move can take place and still be reported as failed.
        if moved.is_err() && is_untouched(&held, &path.with_file_name(&free_name)) {
            let _ = dir.remove_file(&free_name);
        }
        return moved;
    }
    Err(Error::new(ErrorKind::AlreadyExists, "it has too many conflict copies"))
}

/// `name` for the first copy. The others have their number before the extension.
fn numbered_name(name: &str, copy: u32) -> String {
    match name.rfind('.') {
        _ if copy == 1 => name.to_owned(),
        Some(dot) if dot > 0 => format!("{} {copy}{}", &name[..dot], &name[dot..]),
        _ => format!("{name} {copy}"),
    }
}

/// Whether `path` is still the empty file `made`, so that nothing is lost with it.
fn is_untouched(made: &File, path: &Path) -> bool {
    is_file_at(made, path) && made.metadata().is_ok_and(|made| made.len() == 0)
}

/// Whether `path` names `file` itself.
fn is_file_at(file: &File, path: &Path) -> bool {
    let (Ok(file), Ok(found)) = (file.metadata(), std::fs::symlink_metadata(path)) else { return false };
    (file.dev(), file.ino()) == (found.dev(), found.ino())
}

/// Says why a file on the PC wasn't replaced, once for each reason a rule meets while
/// the app runs.
pub(super) fn warn_kept(rule_id: &str, error: &Error) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{rule_id} {error}")) {
        tracing::warn!(rule = rule_id, %error, "left a synced file on the PC as it was");
    }
}

/// Gives the copy the phone's date. That's what later passes compare to tell
/// whether the file changed on the PC since it was synced.
pub(super) fn keep_phone_date(file: &std::fs::File, modified_ms: i64) {
    let Ok(ms) = u64::try_from(modified_ms) else { return };
    let date = UNIX_EPOCH + Duration::from_millis(ms);
    if let Err(error) = file.set_modified(date) {
        tracing::debug!(%error, "can't keep a synced file's date");
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs, io::Write};

    use super::super::plan::conflict_file_name;
    use super::*;

    const COPY: &str = "a (conflict-20260420-MYPC).txt";

    /// Everything in `dir`, by name.
    fn contents(dir: &Path) -> BTreeMap<String, String> {
        let read = |item: std::io::Result<fs::DirEntry>| {
            let item = item.unwrap();
            (item.file_name().into_string().unwrap(), fs::read_to_string(item.path()).unwrap())
        };
        fs::read_dir(dir).unwrap().map(read).collect()
    }

    fn files(expected: &[(&str, &str)]) -> BTreeMap<String, String> {
        expected.iter().map(|(name, text)| ((*name).to_owned(), (*text).to_owned())).collect()
    }

    /// Puts a file with `text` in it from the phone at `a.txt`, `planned` being there.
    fn receive(dir: &Path, text: &str, planned: Option<(u64, i64)>) -> std::io::Result<()> {
        let (part, mut file) = PartFile::create(dir, "a.txt")?;
        file.write_all(text.as_bytes())?;
        part.place(file, text.len() as u64, blake3::hash(text.as_bytes()), 1_700_000_000_000, planned)
    }

    #[test]
    fn a_file_that_changed_during_the_pass_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "the PC's edit").unwrap();
        let planned = pc_file_now(&path).unwrap();

        fs::write(&path, "the PC's newer edit").unwrap();
        assert!(receive(dir.path(), "from the phone", planned).is_err());
        assert_eq!(contents(dir.path()), files(&[("a.txt", "the PC's newer edit")]));

        // As long as before, with only another date.
        fs::write(&path, "the PC's EDIT").unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH).unwrap();
        assert!(receive(dir.path(), "from the phone", planned).is_err());
        assert!(move_aside(dir.path(), "a.txt", planned, COPY).is_err());
        // Made during the pass.
        assert!(receive(dir.path(), "from the phone", None).is_err());
        assert_eq!(contents(dir.path()), files(&[("a.txt", "the PC's EDIT")]));

        // Deleted during the pass.
        let planned = pc_file_now(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(receive(dir.path(), "from the phone", planned).is_err());
        assert_eq!(contents(dir.path()), files(&[]));
    }

    #[test]
    fn a_file_that_is_still_as_planned_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        receive(dir.path(), "from the phone", None).unwrap();
        let planned = pc_file_now(&path).unwrap();
        assert_eq!(planned, Some((14, 1_700_000_000_000)));
        receive(dir.path(), "again", planned).unwrap();
        assert_eq!(contents(dir.path()), files(&[("a.txt", "again")]));
    }

    #[test]
    fn an_edit_that_cannot_be_moved_aside_stays() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "the PC's edit").unwrap();
        let planned = pc_file_now(&path).unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let locked = fs::write(dir.path().join("new.txt"), "").is_err();
        let moved = move_aside(dir.path(), "a.txt", planned, COPY);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        // Root can write there all the same.
        if locked {
            assert!(moved.is_err());
            assert_eq!(contents(dir.path()), files(&[("a.txt", "the PC's edit")]));
        }
    }

    #[test]
    fn each_conflict_of_a_day_keeps_its_own_copy() {
        let dir = tempfile::tempdir().unwrap();
        for (name, copy) in [("a.txt", COPY), ("README", "README (conflict-20260420-MYPC)")] {
            for text in ["first", "second", "third"] {
                let path = dir.path().join(name);
                fs::write(&path, text).unwrap();
                move_aside(dir.path(), name, pc_file_now(&path).unwrap(), copy).unwrap();
            }
        }
        let kept = files(&[
            ("a (conflict-20260420-MYPC).txt", "first"),
            ("a (conflict-20260420-MYPC) 2.txt", "second"),
            ("a (conflict-20260420-MYPC) 3.txt", "third"),
            ("README (conflict-20260420-MYPC)", "first"),
            ("README (conflict-20260420-MYPC) 2", "second"),
            ("README (conflict-20260420-MYPC) 3", "third"),
        ]);
        assert_eq!(contents(dir.path()), kept);
    }

    #[test]
    fn conflicts_at_the_same_time_do_not_take_each_others_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut edits: Vec<String> = (10..26).map(|i| format!("edit {i}")).collect();
        std::thread::scope(|scope| {
            for edit in &edits {
                scope.spawn(move || {
                    let path = root.join(edit);
                    fs::write(&path, edit).unwrap();
                    move_aside(root, edit, pc_file_now(&path).unwrap(), COPY).unwrap();
                });
            }
        });
        let mut kept: Vec<String> = contents(root).into_values().collect();
        kept.sort();
        edits.sort();
        assert_eq!(kept, edits);
    }

    #[test]
    fn a_file_with_the_longest_name_is_kept_and_received() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{}.txt", "a".repeat(MAX_NAME_BYTES - 4));
        let path = dir.path().join(&name);
        let copy = conflict_file_name(&name, "20260420", "MYPC");
        for text in ["first", "second"] {
            fs::write(&path, text).unwrap();
            move_aside(dir.path(), &name, pc_file_now(&path).unwrap(), &copy).unwrap();
        }
        let second = numbered_name(&copy, 2);
        let kept = files(&[(copy.as_str(), "first"), (second.as_str(), "second")]);
        assert_eq!(contents(dir.path()), kept);
        assert!(numbered_name(&copy, MAX_CONFLICT_COPIES).len() <= MAX_NAME_BYTES);

        let (part, mut file) = PartFile::create(dir.path(), &name).unwrap();
        file.write_all(b"new").unwrap();
        part.place(file, 3, blake3::hash(b"new"), 1_700_000_000_000, None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(contents(dir.path()).len(), 3);
    }

    #[test]
    fn two_rules_receiving_the_same_name_do_not_mix_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let hash = |text: &str| blake3::hash(text.as_bytes());
        let (first, mut first_file) = PartFile::create(dir.path(), "a.txt").unwrap();
        first_file.write_all(b"whole").unwrap();
        // The other rule's takes its place, and has only just begun.
        let (second, mut second_file) = PartFile::create(dir.path(), "a.txt").unwrap();
        second_file.write_all(b"ha").unwrap();
        assert!(first.place(first_file, 5, hash("whole"), 1_700_000_000_000, None).is_err());
        assert_eq!(contents(dir.path()), files(&[(".a.txt.g7link.part", "ha")]));

        second_file.write_all(b"lf").unwrap();
        second.place(second_file, 4, hash("half"), 1_700_000_000_000, None).unwrap();
        assert_eq!(contents(dir.path()), files(&[("a.txt", "half")]));
    }

    #[test]
    fn a_file_with_too_many_conflict_copies_stays() {
        let dir = tempfile::tempdir().unwrap();
        for copy in 1..=MAX_CONFLICT_COPIES {
            fs::write(dir.path().join(numbered_name(COPY, copy)), copy.to_string()).unwrap();
        }
        let path = dir.path().join("a.txt");
        fs::write(&path, "the PC's edit").unwrap();
        let before = contents(dir.path());
        assert_eq!(before.len(), MAX_CONFLICT_COPIES as usize + 1);
        assert!(move_aside(dir.path(), "a.txt", pc_file_now(&path).unwrap(), COPY).is_err());
        assert_eq!(contents(dir.path()), before);
    }

    #[test]
    fn only_the_empty_file_that_held_a_name_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("held");
        let held = File::create(&path).unwrap();
        assert!(is_untouched(&held, &path));
        fs::write(&path, "someone else's").unwrap();
        assert!(!is_untouched(&held, &path));

        // The move took place, whatever it reported.
        let held = File::create(&path).unwrap();
        fs::write(dir.path().join("a.txt"), "").unwrap();
        fs::rename(dir.path().join("a.txt"), &path).unwrap();
        assert!(!is_untouched(&held, &path));
        fs::remove_file(&path).unwrap();
        assert!(!is_untouched(&held, &path));
    }
}
