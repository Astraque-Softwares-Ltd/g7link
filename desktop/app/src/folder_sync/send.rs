// SPDX-License-Identifier: GPL-3.0-or-later
//! Replacing and removing files on the phone. Either is done only while the phone still
//! has what the pass was planned against.

use std::path::Path;

use g7link_core::{DeviceId, Error, Node, StorageExpect};

use super::{FolderSyncRule, listing::join_phone_path, receive::check_planned};

/// Sends the PC's file `rel_path` to the phone, over what was `planned` to be there. What
/// the phone has then, or `None` when it wasn't sent.
pub(super) async fn push_to_phone(
    node: &Node,
    peer: DeviceId,
    rule: &FolderSyncRule,
    rel_path: &str,
    planned: Option<(u64, i64)>,
) -> Option<(u64, i64)> {
    let remote = join_phone_path(&rule.phone_folder, rel_path);
    if !phone_file_is(node, peer, &remote, planned).await {
        tracing::debug!(rule = %rule.id, "a file on the phone may have changed during the pass");
        return None;
    }
    // The phone makes the folder it goes into.
    let source = Path::new(&rule.pc_folder).join(rel_path);
    let done = node.storage_write_expecting(peer, remote, &source, expected(planned)).await.ok()?;
    Some((done.size, done.modified))
}

/// Removes `rel_path` from the phone if it's still as `planned` there and still gone from
/// the PC. Whether it did.
pub(super) async fn remove_from_phone(
    node: &Node,
    peer: DeviceId,
    rule: &FolderSyncRule,
    rel_path: &str,
    planned: Option<(u64, i64)>,
) -> g7link_core::Result<bool> {
    let remote = join_phone_path(&rule.phone_folder, rel_path);
    let on_pc = Path::new(&rule.pc_folder).join(rel_path);
    if !phone_file_is(node, peer, &remote, planned).await || check_planned(&on_pc, None).is_err() {
        tracing::debug!(rule = %rule.id, "a file to remove may have changed during the pass");
        return Ok(false);
    }
    // A photo or video goes to the phone's trash without confirming. Anything
    // else has to be confirmed, which turning on this folder's option did.
    let expect = expected(planned);
    let removed = match node.storage_delete_expecting(peer, remote.clone(), false, expect).await {
        Err(Error::Denied) => node.storage_delete_expecting(peer, remote, true, expect).await,
        other => other,
    };
    match removed {
        Ok(()) => Ok(true),
        Err(Error::Conflict) => Ok(false),
        Err(error) => Err(error),
    }
}

/// `planned` for the phone to check itself, right as it replaces or removes the file.
fn expected(planned: Option<(u64, i64)>) -> StorageExpect {
    planned.map_or(StorageExpect::NOTHING, |(size, modified)| StorageExpect::file(size, modified))
}

/// Whether the phone has what was `planned` at `remote` right now. One from before
/// [`StorageExpect`] doesn't check that itself.
async fn phone_file_is(node: &Node, peer: DeviceId, remote: &str, planned: Option<(u64, i64)>) -> bool {
    let found = node.storage_read_stream(peer, remote, 0, Some(0)).await;
    is_as_planned(found.map(|(now, _)| (now.size, now.modified)), planned)
}

/// A phone that can't say what it has may have something new.
pub(super) fn is_as_planned(found: g7link_core::Result<(u64, i64)>, planned: Option<(u64, i64)>) -> bool {
    match found {
        Ok(now) => planned == Some(now),
        Err(Error::NotFound) => planned.is_none(),
        Err(_) => false,
    }
}
