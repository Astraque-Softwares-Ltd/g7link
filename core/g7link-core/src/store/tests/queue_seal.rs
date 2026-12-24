// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::ble::LINK_SECRET_LEN;
use rusqlite::params;

use super::super::queue_seal::SEALED_PREFIX;
use super::*;

/// A protector that visibly changes the bytes, so a test can tell sealed from plain.
pub(super) struct Flip;
impl crate::identity::KeyProtector for Flip {
    fn id(&self) -> u8 {
        9
    }
    fn protect(&self, plain: &[u8]) -> std::io::Result<Vec<u8>> {
        Ok(plain.iter().map(|b| b ^ 0x5a).collect())
    }
    fn unprotect(&self, sealed: &[u8]) -> std::io::Result<Vec<u8>> {
        self.protect(sealed)
    }
}

fn raw_queue_columns(store: &Store) -> Vec<(String, String, String, Option<Vec<u8>>)> {
    store
        .with(|c| {
            let mut stmt = c.prepare("SELECT title, detail, payload_json, payload_blob FROM send_queue")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        })
        .unwrap()
}

#[test]
fn a_link_secret_is_sealed_kept_with_its_device_and_goes_with_it() {
    let store = Store::in_memory().unwrap();
    store.seal_queue_with(Arc::new(Flip)).unwrap();
    let peer = DeviceId([7; 32]);
    let secret = [0x11u8; LINK_SECRET_LEN];
    assert!(!store.set_link_secret(&peer, &secret).unwrap(), "not paired");
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    assert_eq!(store.link_secret(&peer).unwrap(), None);
    assert!(store.set_link_secret(&peer, &secret).unwrap());
    assert!(!store.set_link_secret(&peer, &secret).unwrap(), "unchanged");
    assert_eq!(store.link_secret(&peer).unwrap(), Some(secret));

    let raw: Vec<u8> =
        store.with(|c| c.query_row("SELECT link_secret FROM peers", [], |r| r.get(0))).unwrap();
    assert!(!raw.windows(LINK_SECRET_LEN).any(|w| w == secret), "kept in the clear");

    // Updating the device keeps it; unpairing drops it.
    store.upsert_peer(&peer, &info("Phone renamed"), 1).unwrap();
    assert_eq!(store.link_secret(&peer).unwrap(), Some(secret));
    store.remove_peer_with_queue(&peer).unwrap();
    store.upsert_peer(&peer, &info("Phone"), 2).unwrap();
    assert_eq!(store.link_secret(&peer).unwrap(), None);
}

#[test]
fn queued_clips_are_sealed_on_disk_and_read_back_whole() {
    let store = Store::in_memory().unwrap();
    store.seal_queue_with(Arc::new(Flip)).unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let secret = "hunter2-the-password";
    let payload = QueuePayload::Clipboard { text: secret.into(), html: None, rtf: None };
    let item = store.enqueue_send_item("c1", &peer, &payload, None, 1000).unwrap();
    assert_eq!(item.title, secret, "the caller still sees what it queued");

    let (title, detail, json, _) = raw_queue_columns(&store).remove(0);
    assert!(json.starts_with(SEALED_PREFIX));
    for column in [&title, &detail, &json] {
        assert!(!column.contains(secret), "the clip leaked into {column}");
    }

    let listed = store.list_send_queue(None).unwrap();
    assert_eq!(listed[0].title, secret, "the queue shows it after opening it");
    let (_, back, _, _) = store.get_queue_item("c1").unwrap().unwrap();
    assert_eq!(back, payload);
}

#[test]
fn queued_images_are_sealed_and_files_are_left_alone() {
    let store = Store::in_memory().unwrap();
    store.seal_queue_with(Arc::new(Flip)).unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let bytes = b"not really a png".to_vec();
    let image = QueuePayload::ClipboardImage { mime: "image/png".into(), width: 1, height: 1 };
    store.enqueue_send_item("i1", &peer, &image, Some(&bytes), 1000).unwrap();
    assert_ne!(raw_queue_columns(&store)[0].3.as_deref(), Some(bytes.as_slice()));
    let (_, _, blob, _) = store.get_queue_item("i1").unwrap().unwrap();
    assert_eq!(blob.as_deref(), Some(bytes.as_slice()));
}

#[test]
fn clips_queued_before_sealing_are_sealed_at_startup() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let secret = "from-an-older-version";
    let payload = QueuePayload::Clipboard { text: secret.into(), html: None, rtf: None };
    // No protector yet, and written the way an older version did.
    store.enqueue_send_item("old", &peer, &payload, None, 1000).unwrap();
    store
        .with(|c| {
            let json = serde_json::to_string(&payload).unwrap();
            c.execute(
                "UPDATE send_queue SET title = ?1, payload_json = ?2 WHERE id = 'old'",
                params![secret, json],
            )
        })
        .unwrap();
    assert_eq!(store.seal_queue_with(Arc::new(Flip)).unwrap(), 1);
    let (title, _, json, _) = raw_queue_columns(&store).remove(0);
    assert!(!title.contains(secret) && !json.contains(secret));
    assert_eq!(store.list_send_queue(None).unwrap()[0].title, secret);
}

#[cfg(target_os = "linux")]
#[test]
fn clips_saved_without_a_keyring_are_sealed_once_there_is_one() {
    let store = Store::in_memory().unwrap();
    let peer = DeviceId([7; 32]);
    store.upsert_peer(&peer, &info("Phone"), 1).unwrap();
    let secret = "copied-before-the-keyring";
    let payload = QueuePayload::Clipboard { text: secret.into(), html: None, rtf: None };
    store.enqueue_send_item("old", &peer, &payload, Some(b"image bytes".as_slice()), 1000).unwrap();
    let (_, _, before, _) = raw_queue_columns(&store).remove(0);
    let encoded = before.strip_prefix(SEALED_PREFIX).unwrap();
    let unsealed = data_encoding::BASE64.decode(encoded.as_bytes()).unwrap();
    assert!(unsealed.windows(secret.len()).any(|w| w == secret.as_bytes()), "only encoded so far");

    let keyring = crate::keyring::SecretServiceProtector::new(&[7; 32]).unwrap();
    assert_eq!(store.seal_queue_with(Arc::new(keyring)).unwrap(), 1);

    let (_, _, json, blob) = raw_queue_columns(&store).remove(0);
    let encoded = json.strip_prefix(SEALED_PREFIX).unwrap();
    let sealed = data_encoding::BASE64.decode(encoded.as_bytes()).unwrap();
    assert!(!sealed.windows(secret.len()).any(|w| w == secret.as_bytes()));
    assert!(!blob.unwrap().windows(11).any(|w| w == b"image bytes"));
    assert_eq!(store.list_send_queue(None).unwrap()[0].title, secret);
}
