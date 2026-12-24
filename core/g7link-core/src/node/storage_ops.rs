// SPDX-License-Identifier: MPL-2.0
//! `Node`: phone storage.

use g7link_protocol::DeviceId;

use super::Node;
use crate::Result;

impl Node {
    // ---- Phone storage (PC file manager) ----

    /// Lists a directory on a connected phone (`storage.list`), as far as the
    /// phone could read it. To tell what was deleted, ask
    /// [`storage_listing`](Self::storage_listing).
    pub async fn storage_list(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
    ) -> Result<Vec<crate::StorageEntry>> {
        Ok(self.storage_listing(peer, path).await?.entries)
    }

    /// Lists a directory on a connected phone (`storage.list`), and says
    /// whether something in it couldn't be read.
    pub async fn storage_listing(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
    ) -> Result<crate::StorageListing> {
        let session = self.connected(&peer)?;
        crate::storage::list(&self.shared, &session, path.into()).await
    }

    /// Convenience alias for [`Node::storage_list`] taking `&DeviceId` and `&str`.
    pub async fn list_storage(&self, peer: &DeviceId, path: &str) -> Result<Vec<crate::StorageEntry>> {
        self.storage_list(*peer, path).await
    }

    /// Reads a byte range `[offset, offset + length)` (or to end of file if
    /// `length` is `None`) from `path` on a connected phone (`storage.read`).
    pub async fn storage_read(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        offset: u64,
        length: Option<u64>,
    ) -> Result<(crate::StorageReadMeta, Vec<u8>)> {
        let (meta, mut recv) = self.storage_read_stream(peer, path, offset, length).await?;
        let mut buf = Vec::with_capacity((meta.length.min(16 * 1024 * 1024)) as usize);
        while let Some(chunk) = recv.read_chunk(64 * 1024).await.map_err(|_| crate::Error::Offline)? {
            if (buf.len() + chunk.len()) as u64 > meta.length {
                return Err(crate::Error::Protocol("phone sent more bytes than length".into()));
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.len() as u64 != meta.length {
            return Err(crate::Error::Offline);
        }
        Ok((meta, buf))
    }

    /// Convenience alias for [`Node::storage_read`] taking `&DeviceId`, `&str`,
    /// `offset`, and `length`.
    pub async fn read_storage(
        &self,
        peer: &DeviceId,
        path: &str,
        offset: u64,
        length: u64,
    ) -> Result<Vec<u8>> {
        let (_meta, bytes) = self.storage_read(*peer, path, offset, Some(length)).await?;
        Ok(bytes)
    }

    /// Opens a ranged read stream from `path` on a connected phone
    /// (`storage.read`), returning the metadata and raw QUIC receive stream.
    pub async fn storage_read_stream(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        offset: u64,
        length: Option<u64>,
    ) -> Result<(crate::StorageReadMeta, iroh::endpoint::RecvStream)> {
        let session = self.connected(&peer)?;
        crate::storage::open_read_stream(&self.shared, &session, path.into(), offset, length).await
    }

    /// Uploads a local file to `path` on a connected phone (`storage.write`).
    pub async fn storage_write(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        source: &std::path::Path,
    ) -> Result<crate::StorageWriteDone> {
        self.storage_write_with_id(peer, path, source, None, None).await
    }

    /// Uploads a local file to `path` on a connected phone (`storage.write`),
    /// reusing `id` when resuming an interrupted upload.
    pub async fn storage_write_with_id(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        source: &std::path::Path,
        id: Option<String>,
        stop_after: Option<u64>,
    ) -> Result<crate::StorageWriteDone> {
        let session = self.connected(&peer)?;
        let id = id.unwrap_or_else(crate::storage::new_upload_id);
        crate::storage::write_with_id(
            &self.shared,
            &session,
            id,
            path.into(),
            crate::FileSource::Path(source.to_path_buf()),
            None,
            stop_after,
        )
        .await
    }

    /// [`storage_write`](Self::storage_write), only if `path` is still what
    /// `expect` says when the whole upload has arrived. Otherwise what's there
    /// stays, the upload is dropped, and this is [`Error::Conflict`].
    /// A phone from before this check writes it as `storage_write` does.
    ///
    /// [`Error::Conflict`]: crate::Error::Conflict
    pub async fn storage_write_expecting(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        source: &std::path::Path,
        expect: crate::StorageExpect,
    ) -> Result<crate::StorageWriteDone> {
        let session = self.connected(&peer)?;
        let source = crate::FileSource::Path(source.to_path_buf());
        let id = crate::storage::new_upload_id();
        crate::storage::write_with_id(&self.shared, &session, id, path.into(), source, Some(expect), None)
            .await
    }

    /// Creates a directory at `path` on a connected phone (`storage.mkdir`).
    pub async fn storage_mkdir(&self, peer: DeviceId, path: impl Into<String>) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::storage::mkdir(&self.shared, &session, path.into()).await
    }

    /// Renames or moves `from` to `to` on a connected phone (`storage.rename`).
    pub async fn storage_rename(
        &self,
        peer: DeviceId,
        from: impl Into<String>,
        to: impl Into<String>,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::storage::rename(&self.shared, &session, from.into(), to.into()).await
    }

    /// Deletes `path` on a connected phone (`storage.delete`).
    pub async fn storage_delete(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        confirmed: bool,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::storage::delete(&self.shared, &session, path.into(), confirmed, None).await
    }

    /// [`storage_delete`](Self::storage_delete), only if `path` is still what
    /// `expect` says. Otherwise it stays, and this is [`Error::Conflict`], or
    /// [`Error::NotFound`] when nothing is there anymore. A phone from before
    /// this check deletes it as `storage_delete` does.
    ///
    /// [`Error::Conflict`]: crate::Error::Conflict
    /// [`Error::NotFound`]: crate::Error::NotFound
    pub async fn storage_delete_expecting(
        &self,
        peer: DeviceId,
        path: impl Into<String>,
        confirmed: bool,
        expect: crate::StorageExpect,
    ) -> Result<()> {
        let session = self.connected(&peer)?;
        crate::storage::delete(&self.shared, &session, path.into(), confirmed, Some(expect)).await
    }

    /// Notifies connected PCs that have `path` open in their file manager that its
    /// contents changed (`storage.changed`, debounced to at most once per second).
    pub async fn storage_changed(&self, path: impl Into<String>) {
        crate::storage::notify_changed(&self.shared, path.into()).await;
    }

    /// Directory paths currently watched by any connected PC (most recently
    /// listed folders).
    pub fn storage_open_folders(&self) -> Vec<String> {
        self.shared.storage.lock().unwrap_or_else(|e| e.into_inner()).open_folders_all()
    }
}
