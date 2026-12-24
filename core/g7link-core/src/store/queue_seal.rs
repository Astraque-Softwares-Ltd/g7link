// SPDX-License-Identifier: MPL-2.0
//! Sealing of queued content with the key protector.

use std::sync::{Arc, OnceLock};

use rusqlite::{Connection, params};

use super::Store;
use super::queue_types::QueuePayload;
use crate::{Error, Result};

/// How a sealed `payload_json` starts: the rest is base64 of the sealed JSON.
pub(super) const SEALED_PREFIX: &str = "sealed1:";

/// Seals queued content with the platform's key protector, as the clipboard
/// history is, so a copied password waiting to send isn't readable in the
/// database. Without a protector (Linux with no keyring) this is only encoding.
#[derive(Default)]
pub(super) struct QueueSeal(OnceLock<Arc<dyn crate::identity::KeyProtector>>);

impl std::fmt::Debug for QueueSeal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QueueSeal")
    }
}

impl QueueSeal {
    pub(super) fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        match self.0.get() {
            Some(protector) => protector.protect(plain).map_err(|e| Error::Internal(e.to_string())),
            None => Ok(plain.to_vec()),
        }
    }

    pub(super) fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        match self.0.get() {
            Some(protector) => {
                crate::identity::open_stored(protector.as_ref(), sealed).ok().map(|(plain, _)| plain)
            }
            None => Some(sealed.to_vec()),
        }
    }

    pub(super) fn seal_json(&self, json: &str) -> Result<String> {
        let sealed = self.seal(json.as_bytes())?;
        Ok(format!("{SEALED_PREFIX}{}", data_encoding::BASE64.encode(&sealed)))
    }

    /// The payload in `stored`, sealed or from before sealing.
    pub(super) fn payload(&self, stored: &str) -> Option<QueuePayload> {
        match stored.strip_prefix(SEALED_PREFIX) {
            Some(encoded) => {
                let sealed = data_encoding::BASE64.decode(encoded.as_bytes()).ok()?;
                serde_json::from_slice(&self.open(&sealed)?).ok()
            }
            None => serde_json::from_str(stored).ok(),
        }
    }
}

/// Seals rows that only got the sealed prefix because there was nothing to
/// seal with yet, as on Linux before the keyring was used.
fn reseal_plain_rows(c: &Connection, seal: &QueueSeal) -> rusqlite::Result<usize> {
    let Some(protector) = seal.0.get() else { return Ok(0) };
    let rows: Vec<(String, String)> = {
        let mut stmt = c.prepare(
            "SELECT id, payload_json FROM send_queue
             WHERE payload_json LIKE 'sealed1:%'",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut resealed = 0;
    for (id, stored) in rows {
        let Some(encoded) = stored.strip_prefix(SEALED_PREFIX) else { continue };
        let Ok(plain) = data_encoding::BASE64.decode(encoded.as_bytes()) else { continue };
        if !protector.is_legacy_plain(&plain) {
            continue;
        }
        let blob: Option<Vec<u8>> =
            c.query_row("SELECT payload_blob FROM send_queue WHERE id = ?1", params![id], |r| r.get(0))?;
        let Ok(sealed) = seal.seal(&plain) else { continue };
        let Ok(blob) = blob.map(|b| seal.seal(&b)).transpose() else { continue };
        let payload = format!("{SEALED_PREFIX}{}", data_encoding::BASE64.encode(&sealed));
        c.execute(
            "UPDATE send_queue SET payload_json = ?1, payload_blob = ?2 WHERE id = ?3",
            params![payload, blob, id],
        )?;
        resealed += 1;
    }
    Ok(resealed)
}

impl Store {
    /// Seals queued content with `protector` from now on, and seals what
    /// earlier versions left in the queue unsealed. Call once, at startup.
    pub fn seal_queue_with(&self, protector: Arc<dyn crate::identity::KeyProtector>) -> Result<usize> {
        let _ = self.queue_seal.0.set(protector);
        self.with(|c| {
            let rows: Vec<(String, String, Option<Vec<u8>>)> = {
                let mut stmt = c.prepare(
                    "SELECT id, payload_json, payload_blob FROM send_queue
                     WHERE kind IN ('clipboard', 'clipboard_image', 'link', 'task_notify')
                       AND payload_json NOT LIKE 'sealed1:%'",
                )?;
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            let mut sealed = 0;
            for (id, json, blob) in rows {
                let Some(payload) = serde_json::from_str::<QueuePayload>(&json).ok() else { continue };
                let (title, detail) = payload.stored_title_and_detail();
                let Ok(stored) = self.queue_seal.seal_json(&json) else { continue };
                let blob = match blob.map(|b| self.queue_seal.seal(&b)).transpose() {
                    Ok(blob) => blob,
                    Err(_) => continue,
                };
                c.execute(
                    "UPDATE send_queue SET title = ?1, detail = ?2, payload_json = ?3, payload_blob = ?4
                     WHERE id = ?5",
                    params![title, detail, stored, blob, id],
                )?;
                sealed += 1;
            }
            sealed += reseal_plain_rows(c, &self.queue_seal)?;
            if sealed > 0 {
                // The old rows shouldn't linger in the log or in free pages.
                let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
            }
            Ok(sealed)
        })
    }
}
