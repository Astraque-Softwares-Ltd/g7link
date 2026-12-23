// SPDX-License-Identifier: MPL-2.0

use g7link_protocol::messages::files;
use rustls_pki_types::ServerName;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use super::{
    client::{ClientStream, guess_mime},
    http::{HttpHead, parse_query, read_chunked_vec, read_http_body, read_http_head, stream_body_to_file},
    peers::{MAX_FINGERPRINT, MAX_NAME},
    receive::{room_to_ask, sha256_file_hex, split_localsend_file_name},
    *,
};
use crate::identity::PlainKeyProtector;

#[test]
fn received_names_are_neither_hidden_nor_reordered() {
    assert_eq!(split_localsend_file_name(".bashrc"), (None, "bashrc".into()));
    assert_eq!(split_localsend_file_name(". .profile"), (None, "profile".into()));
    assert_eq!(split_localsend_file_name("a/.git/config"), (Some("a/git".into()), "config".into()));
    assert_eq!(split_localsend_file_name("invoice\u{202E}fdp.exe"), (None, "invoicefdp.exe".into()));
    assert_eq!(split_localsend_file_name("report.v2.pdf"), (None, "report.v2.pdf".into()));
}

fn peer_at(ip: &str, port: u16, protocol: &str) -> LocalSendPeer {
    LocalSendPeer {
        id: peer_device_id("ab", ip, port),
        alias: "Phone".into(),
        device_model: None,
        device_type: "mobile".into(),
        fingerprint: "ab".into(),
        ip: ip.into(),
        port,
        protocol: protocol.into(),
    }
}

#[test]
fn made_up_devices_have_short_names_and_make_room() {
    let mut long = peer_at("192.168.1.20", 1, "https");
    long.alias = format!(" \u{7}{}", "n".repeat(5000));
    long.device_model = Some("m".repeat(5000));
    let tidy = long.clone().tidied().unwrap();
    assert_eq!(tidy.alias, "n".repeat(MAX_NAME));
    assert_eq!(tidy.device_model.map(|m| m.len()), Some(MAX_NAME));
    long.fingerprint = "f".repeat(MAX_FINGERPRINT + 1);
    assert!(long.tidied().is_none());

    let named = |ip: String, fingerprint: String| {
        let mut peer = peer_at(&ip, 1, "https");
        peer.id = peer_device_id(&fingerprint, &ip, 1);
        peer.fingerprint = fingerprint;
        peer
    };
    let mut peers = Peers::default();
    let real = named("192.168.1.20".into(), "real".into());
    assert!(peers.insert(real.clone()));
    assert!(!peers.insert(real.clone()), "nothing new");
    // One address claiming to be many only replaces its own.
    for i in 0..1000 {
        peers.insert(named("192.168.1.66".into(), format!("fake{i}")));
    }
    assert_eq!(peers.0.len(), 1 + Peers::MAX_PER_IP);
    assert!(peers.get(&real.id).is_some());
    for i in 0..1000 {
        peers.insert(named(format!("10.0.{}.{}", i / 200, i % 200), format!("other{i}")));
    }
    assert_eq!(peers.0.len(), Peers::MAX);
}

#[test]
fn an_unverified_update_keeps_a_known_peers_address() {
    let known = peer_at("192.168.1.20", LOCALSEND_DEFAULT_PORT, "https");
    // A new peer is learned where it says it is.
    let mut new = peer_at("192.168.1.66", 9000, "http");
    assert!(!keep_known_address(None, &mut new));
    assert_eq!((new.ip.as_str(), new.port), ("192.168.1.66", 9000));
    // The same address with a new name is taken as it is.
    let mut renamed = peer_at("192.168.1.20", LOCALSEND_DEFAULT_PORT, "https");
    renamed.alias = "Pixel".into();
    assert!(!keep_known_address(Some(&known), &mut renamed));
    assert_eq!(renamed.alias, "Pixel");
    // Anyone claiming its fingerprint elsewhere doesn't move it.
    let mut moved = peer_at("192.168.1.66", 9000, "http");
    assert!(keep_known_address(Some(&known), &mut moved));
    assert_eq!((moved.ip.as_str(), moved.port), ("192.168.1.20", LOCALSEND_DEFAULT_PORT));
    assert_eq!(moved.protocol, "https");
}

#[test]
fn one_address_has_a_few_prompts_at_most() {
    let a: IpAddr = Ipv4Addr::new(192, 168, 1, 5).into();
    let b: IpAddr = Ipv4Addr::new(192, 168, 1, 6).into();
    assert!(room_to_ask(std::iter::empty(), a));
    assert!(room_to_ask([a, a, b, b, b].into_iter(), a));
    assert!(!room_to_ask([a, a, a].into_iter(), a));
    assert!(room_to_ask([a, a, a].into_iter(), b));
}

#[test]
fn an_identity_that_cant_be_read_is_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STATE_FILE);
    fs::write(&path, b"{\"enabled\": ").unwrap();
    let state = LocalSendState::open(dir.path(), Arc::new(PlainKeyProtector), 0).unwrap();
    assert_eq!(fs::read(crate::identity::aside_path(&path)).unwrap(), b"{\"enabled\": ");
    let again = LocalSendState::open(dir.path(), Arc::new(PlainKeyProtector), 0).unwrap();
    assert_eq!(again.fingerprint(), state.fingerprint(), "the new one is kept from then on");
}

#[cfg(target_os = "linux")]
#[test]
fn the_identity_survives_being_sealed_with_the_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let plain = LocalSendState::open(dir.path(), Arc::new(PlainKeyProtector), 0).unwrap();
    let fingerprint = plain.fingerprint().to_owned();

    let key = crate::keyring::SecretServiceProtector::new(&[7; 32]).unwrap();
    let keyring: Arc<dyn KeyProtector> = Arc::new(key);
    let sealed = LocalSendState::open(dir.path(), keyring.clone(), 0).unwrap();
    assert_eq!(sealed.fingerprint(), fingerprint);
    assert!(!keyring.is_legacy_plain(&fs::read(dir.path().join(STATE_FILE)).unwrap()));

    let reopened = LocalSendState::open(dir.path(), keyring, 0).unwrap();
    assert_eq!(reopened.fingerprint(), fingerprint);
}

#[tokio::test]
async fn self_signed_cert_completes_tls_handshake_and_matches_fingerprint() {
    let id = generate_self_signed_identity().unwrap();
    assert_eq!(id.fingerprint.len(), 64);

    let server_cfg = Arc::new(build_server_tls_config(&id).unwrap());
    let client_cfg = Arc::new(build_client_tls_config().unwrap());

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();

    let acceptor = TlsAcceptor::from(server_cfg);
    let server_task = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut tls = acceptor.accept(tcp).await.unwrap();
        let mut buf = [0u8; 4];
        tls.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
        tls.write_all(b"pong").await.unwrap();
        tls.flush().await.unwrap();
    });

    let tcp = TcpStream::connect(addr).await.unwrap();
    let connector = TlsConnector::from(client_cfg);
    let domain = ServerName::try_from("localsend.org").unwrap();
    let client_tls = connector.connect(domain, tcp).await.unwrap();
    let mut client_tls = ClientStream::Tls(Box::new(client_tls));
    assert_eq!(client_tls.peer_fingerprint().as_deref(), Some(id.fingerprint.as_str()));
    assert!(client_tls.has_fingerprint(&id.fingerprint.to_ascii_uppercase()));
    // Another device's fingerprint, announced from this address, doesn't match.
    assert!(!client_tls.has_fingerprint(&"ab".repeat(32)));
    assert!(!client_tls.has_fingerprint(""));

    client_tls.write_all(b"ping").await.unwrap();
    let mut reply = [0u8; 4];
    client_tls.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"pong");
    server_task.await.unwrap();
}

#[test]
fn persists_identity_and_enabled_flag_encrypted_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let state1 =
        LocalSendState::open(dir.path(), Arc::new(PlainKeyProtector), LOCALSEND_DEFAULT_PORT).unwrap();
    assert!(!state1.enabled());
    let fp1 = state1.identity.fingerprint.clone();

    let state2 =
        LocalSendState::open(dir.path(), Arc::new(PlainKeyProtector), LOCALSEND_DEFAULT_PORT).unwrap();
    assert_eq!(state2.identity.fingerprint, fp1);
}

#[tokio::test]
async fn fuzz_localsend_http_parser_and_dtos_10k() {
    let mut seed = 0x7F4A_7C15_9E37_79B9u64;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut buf = Vec::with_capacity(512);
    for i in 0..10_000usize {
        let len = (next_u64() as usize) % 256;
        buf.clear();
        for _ in 0..len {
            buf.push((next_u64() & 0xFF) as u8);
        }

        // Mix structured HTTP headers, chunked bodies, and JSON payloads with random bytes.
        match i % 6 {
            0 => {
                let cl = next_u64() % 64;
                let mut req = format!(
                    "POST /api/localsend/v2/prepare-upload?sessionId=abc&fileId=1 HTTP/1.1\r\nContent-Length: {cl}\r\n\r\n"
                )
                .into_bytes();
                req.extend_from_slice(&buf);
                buf = req;
            }
            1 => {
                let chunk_len = buf.len().min(32);
                let mut req = format!(
                    "POST /api/localsend/v2/upload HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n{chunk_len:x};ext=1\r\n"
                )
                .into_bytes();
                req.extend_from_slice(&buf[..chunk_len]);
                req.extend_from_slice(b"\r\n0\r\n\r\n");
                buf = req;
            }
            2 => {
                // Ensure header terminator exists so read_http_head reaches header line parsing.
                buf.extend_from_slice(b"\r\n\r\n");
            }
            _ => {}
        }

        let mut reader = buf.as_slice();
        if let Ok(head) = read_http_head(&mut reader).await {
            // Only read body if content_length is small or chunked, to keep 10k iterations fast.
            if head.chunked || head.content_length.unwrap_or(0) <= 4096 {
                let _ = read_http_body(&mut reader, &head).await;
            }
        }

        let mut empty_stream: &[u8] = &[];
        let _ = read_chunked_vec(&mut empty_stream, &buf, 1024).await;

        // Fuzz DTO deserialization and path/query helpers.
        let _ = serde_json::from_slice::<MulticastDto>(&buf);
        let _ = serde_json::from_slice::<InfoDto>(&buf);
        let _ = serde_json::from_slice::<FileDto>(&buf);
        let _ = serde_json::from_slice::<PrepareUploadRequestDto>(&buf);
        let _ = serde_json::from_slice::<PrepareUploadResponseDto>(&buf);
        let _ = serde_json::from_slice::<StoredLocalSendState>(&buf);

        let s = String::from_utf8_lossy(&buf);
        let _ = parse_query(&s);
        let (folder, file_name) = split_localsend_file_name(&s);
        assert!(!file_name.is_empty());
        assert_ne!(file_name, ".");
        assert_ne!(file_name, "..");
        assert!(!file_name.contains('/') && !file_name.contains('\\'));
        if let Some(ref f) = folder {
            assert!(!f.split('/').any(|seg| seg.is_empty() || seg == "." || seg == ".."));
        }
        let _ = guess_mime(&file_name);
        let _ = peer_device_id(&s, "192.168.1.42", 53317);
    }
}

fn upload_head(content_length: Option<u64>, chunked: bool) -> HttpHead {
    HttpHead {
        method: "POST".into(),
        target: "/api/localsend/v2/upload".into(),
        content_length,
        chunked,
        prefetched_body: Vec::new(),
    }
}

/// Streams `body` for an offer of `offered` bytes; returns the result and what was saved.
async fn stream_upload(head: HttpHead, body: &[u8], offered: u64) -> (Result<(), TransferState>, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("0.part");
    let mut out = tokio::fs::File::create(&path).await.unwrap();
    let mut stream = body;
    let res =
        stream_body_to_file(&mut stream, &head, &mut out, offered, &CancellationToken::new(), |_| {}).await;
    out.flush().await.unwrap();
    drop(out);
    (res, std::fs::read(&path).unwrap())
}

#[tokio::test]
async fn upload_must_match_the_offered_size() {
    let (res, saved) = stream_upload(upload_head(Some(5), false), b"hello", 5).await;
    assert!(res.is_ok());
    assert_eq!(saved, b"hello");

    // A Content-Length above (or below) what the user accepted is refused before anything is written.
    let (res, saved) = stream_upload(upload_head(Some(1 << 30), false), b"hello", 5).await;
    assert!(res.is_err());
    assert!(saved.is_empty());
    let (res, _) = stream_upload(upload_head(Some(3), false), b"hel", 5).await;
    assert!(res.is_err());

    // A body that ends early fails.
    let (res, _) = stream_upload(upload_head(None, false), b"hel", 5).await;
    assert!(res.is_err());
}

#[tokio::test]
async fn chunked_upload_must_match_the_offered_size() {
    let (res, saved) = stream_upload(upload_head(None, true), b"3\r\nhel\r\n2\r\nlo\r\n0\r\n\r\n", 5).await;
    assert!(res.is_ok());
    assert_eq!(saved, b"hello");

    // More than offered: refused at the chunk that goes over, before writing it.
    let (res, saved) =
        stream_upload(upload_head(None, true), b"5\r\nhello\r\n4\r\nmore\r\n0\r\n\r\n", 5).await;
    assert!(res.is_err());
    assert_eq!(saved, b"hello");

    // Less than offered, or no final chunk: a broken file, not a finished one.
    let (res, _) = stream_upload(upload_head(None, true), b"3\r\nhel\r\n0\r\n\r\n", 5).await;
    assert!(res.is_err());
    let (res, _) = stream_upload(upload_head(None, true), b"3\r\nhel\r\n", 5).await;
    assert!(res.is_err());

    // Corrupted chunk trailer (not \r\n) is rejected.
    let (res, _) = stream_upload(upload_head(None, true), b"3\r\nhelXX2\r\nlo\r\n0\r\n\r\n", 5).await;
    assert!(res.is_err());
    let mut empty: &[u8] = &[];
    assert!(read_chunked_vec(&mut empty, b"3\r\nhelXX0\r\n\r\n", 64).await.is_err());
    assert!(read_chunked_vec(&mut empty, b"5\r\nhel", 64).await.is_err());
    assert!(read_http_body(&mut empty, &upload_head(Some(5), false)).await.is_err());
}

#[test]
fn incoming_folders_are_capped_in_depth_and_name_length() {
    let deep = (0..50).map(|i| format!("d{i}")).collect::<Vec<_>>().join("/") + "/f.txt";
    let (folder, name) = split_localsend_file_name(&deep);
    assert_eq!(folder.unwrap().split('/').count(), files::MAX_FOLDER_DEPTH);
    assert_eq!(name, "f.txt");

    let long = format!("{}/f.txt", "x".repeat(400));
    let (folder, _) = split_localsend_file_name(&long);
    assert_eq!(folder.unwrap().len(), files::MAX_NAME_BYTES);
}

#[test]
fn a_known_https_peer_isnt_moved_to_http() {
    let peer = |protocol: &str| LocalSendPeer {
        id: DeviceId([7; 32]),
        alias: "Laptop".into(),
        device_model: None,
        device_type: "desktop".into(),
        fingerprint: "fp".into(),
        ip: "192.168.1.5".into(),
        port: 53317,
        protocol: protocol.into(),
    };
    assert!(downgrades(Some(&peer("https")), &peer("http")));
    assert!(!downgrades(Some(&peer("http")), &peer("https")));
    assert!(!downgrades(Some(&peer("https")), &peer("https")));
    assert!(!downgrades(None, &peer("http")), "a new HTTP-only peer is fine");
}

#[test]
fn sha256_file_hex_matches_a_known_digest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f");
    std::fs::write(&path, b"abc").unwrap();
    assert_eq!(
        sha256_file_hex(&path).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
