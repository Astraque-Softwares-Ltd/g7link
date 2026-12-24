// SPDX-License-Identifier: MPL-2.0
//! The hello each side sends first, and the version check.

use std::time::Duration;

use g7link_protocol::messages::*;
use g7link_protocol::{Envelope, ErrorCode, PROTOCOL_VERSION, read_frame, write_frame};
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};

use super::HANDSHAKE_TIMEOUT;
use crate::{Error, Result, error::Side, node::Shared};

/// Builds this device's hello from the shared local state.
pub(crate) fn local_hello(shared: &Shared) -> Hello {
    let local = shared.local.read().unwrap_or_else(|e| e.into_inner());
    Hello {
        proto: PROTOCOL_VERSION,
        app: local.app_version.clone(),
        device: local.device.clone(),
        caps: local.capabilities(),
        power: local.power,
        // Public (LocalSend announces it), and only told to paired devices.
        localsend: Some(shared.localsend.fingerprint().to_owned()),
    }
}

/// Runs the dialer side of the handshake on a fresh connection.
pub(crate) async fn handshake_dialer(
    conn: &Connection,
    hello: &Hello,
) -> Result<(SendStream, RecvStream, Hello)> {
    let run = async {
        let (mut send, mut recv) = conn.open_bi().await.map_err(crate::error::net)?;
        write_frame(&mut send, &Envelope::new(types::HELLO, hello)?.to_cbor()).await?;
        let remote = read_hello(&mut recv).await?;
        check_versions(conn, &mut send, hello, &remote).await?;
        Ok((send, recv, remote))
    };
    tokio::time::timeout(HANDSHAKE_TIMEOUT, run).await.map_err(|_| Error::Timeout)?
}

/// Runs the listener side of the handshake on an accepted connection.
pub(crate) async fn handshake_listener(
    conn: &Connection,
    hello: &Hello,
) -> Result<(SendStream, RecvStream, Hello)> {
    let run = async {
        let (mut send, mut recv) = conn.accept_bi().await.map_err(crate::error::net)?;
        let remote = read_hello(&mut recv).await?;
        check_versions(conn, &mut send, hello, &remote).await?;
        write_frame(&mut send, &Envelope::new(types::HELLO, hello)?.to_cbor()).await?;
        Ok((send, recv, remote))
    };
    tokio::time::timeout(HANDSHAKE_TIMEOUT, run).await.map_err(|_| Error::Timeout)?
}

async fn read_hello(recv: &mut RecvStream) -> Result<Hello> {
    let frame = read_frame(recv).await?.ok_or(Error::Offline)?;
    Ok(Envelope::from_cbor(&frame)?.expect_body(types::HELLO)?)
}

async fn check_versions(
    conn: &Connection,
    send: &mut SendStream,
    local: &Hello,
    remote: &Hello,
) -> Result<()> {
    if remote.proto == local.proto {
        return Ok(());
    }
    // Tell the peer why before closing; best effort.
    let msg = format!("protocol {} is not compatible with {}", remote.proto, local.proto);
    let _ = write_frame(send, &Envelope::error(ErrorCode::VersionTooOld, msg).to_cbor()).await;
    // A moment for the reason to reach the peer before the close discards it.
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_millis(500), send.stopped()).await;
    let side = if remote.proto < local.proto { Side::Remote } else { Side::Local };
    conn.close(VarInt::from_u32(ErrorCode::VersionTooOld.close_code()), b"version");
    Err(Error::VersionTooOld { side })
}
