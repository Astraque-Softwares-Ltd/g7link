// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust client for the local ADB server (`127.0.0.1:5037`) used to detect
//! USB-attached Android devices and set up TCP port forwarding for G7 Link's
//! USB QUIC tunnel.

use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_util::sync::CancellationToken;

/// Default local ADB server address (`127.0.0.1:5037`).
pub const DEFAULT_ADB_ADDR: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 5037));

/// Per-operation timeout for ADB socket connects, commands, and replies.
#[cfg(not(test))]
const ADB_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(test)]
const ADB_TIMEOUT: Duration = Duration::from_millis(200);

/// For adb to say whether it connected to a phone: it waits 10 seconds for one
/// that doesn't answer.
#[cfg(not(test))]
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
#[cfg(test)]
const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);

/// For adb to pair with a phone, which takes a second or two. adb itself waits
/// for the phone's answer for good.
#[cfg(not(test))]
const PAIR_TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(test)]
const PAIR_TIMEOUT: Duration = Duration::from_millis(600);

/// Digits in the code Wireless debugging shows to pair with.
pub const PAIRING_CODE_DIGITS: usize = 6;

/// For a port to accept a connection, and then to answer like adbd.
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const PROBE_ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

async fn with_adb_timeout<F, T>(fut: F) -> Result<T, AdbError>
where
    F: std::future::Future<Output = Result<T, AdbError>>,
{
    within(ADB_TIMEOUT, fut).await
}

async fn within<F, T>(limit: Duration, fut: F) -> Result<T, AdbError>
where
    F: std::future::Future<Output = Result<T, AdbError>>,
{
    tokio::time::timeout(limit, fut).await.map_err(|_| {
        AdbError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "adb request timed out"))
    })?
}

async fn connect_adb(server: SocketAddr) -> Result<TcpStream, AdbError> {
    with_adb_timeout(async { Ok(TcpStream::connect(server).await?) }).await
}

/// Returns `true` if `serial` is non-empty, made only of the characters
/// serials use, and permitted by the optional `G7LINK_ADB_ONLY_SERIAL`
/// filter. A USB device names its own serial, and it goes into adb commands
/// as text, so anything else (`;`, spaces, control characters) is refused.
pub fn is_serial_allowed(serial: &str) -> bool {
    if serial != serial.trim() {
        return false;
    }
    if serial.is_empty()
        || serial.len() > 128
        || !serial
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'[' | b']'))
    {
        return false;
    }
    if serial.contains(':') || serial.contains('[') || serial.contains(']') {
        let valid_host_port = if let Some(rest) = serial.strip_prefix('[') {
            rest.split_once("]:").is_some_and(|(host, port)| {
                !host.is_empty()
                    && !host.contains(['[', ']'])
                    && !port.is_empty()
                    && port.bytes().all(|b| b.is_ascii_digit())
            })
        } else {
            serial.split_once(':').is_some_and(|(host, port)| {
                !host.is_empty()
                    && !host.contains(['[', ']'])
                    && !port.is_empty()
                    && port.bytes().all(|b| b.is_ascii_digit())
            })
        };
        if !valid_host_port {
            return false;
        }
    }
    if let Ok(only) = std::env::var("G7LINK_ADB_ONLY_SERIAL") {
        let only = only.trim();
        if !only.is_empty() && serial != only {
            return false;
        }
    }
    true
}

/// Whether adb reaches this device over the network rather than a cable:
/// `192.168.1.40:5555`, or `adb-XYZ._adb-tls-connect._tcp` from Wireless debugging.
/// A loopback address stays local (an emulator, or a forward on this PC).
pub fn is_network_serial(serial: &str) -> bool {
    let serial = serial.trim();
    if serial.contains("._adb-tls-connect.") || serial.contains("._adb._tcp") {
        return true;
    }
    let Some((host, port)) = serial.rsplit_once(':') else { return false };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => !ip.is_loopback(),
        Err(_) => !host.eq_ignore_ascii_case("localhost"),
    }
}

/// Errors returned by ADB server operations.
#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    #[error("ADB I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ADB server rejected command: {0}")]
    Remote(String),
    #[error("ADB protocol error: {0}")]
    Protocol(String),
    #[error("ADB serial {0} is blocked by safety guard")]
    BlockedSerial(String),
}

/// An Android device reported by the ADB server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
    pub transport_id: Option<String>,
}

impl AdbDevice {
    /// Whether the device is online and authorized (`state == "device"`).
    pub fn is_online(&self) -> bool {
        self.state == "device"
    }
}

/// Parses the output of `host:devices-l` or `host:track-devices`, filtering out
/// any serial rejected by [`is_serial_allowed`].
pub fn parse_devices_l(input: &str) -> Vec<AdbDevice> {
    let mut devices = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        if !is_serial_allowed(serial) {
            continue;
        }
        let mut model = None;
        let mut product = None;
        let mut transport_id = None;
        for token in parts {
            if let Some(v) = token.strip_prefix("model:") {
                model = Some(v.to_owned());
            } else if let Some(v) = token.strip_prefix("product:") {
                product = Some(v.to_owned());
            } else if let Some(v) = token.strip_prefix("transport_id:") {
                transport_id = Some(v.to_owned());
            }
        }
        devices.push(AdbDevice {
            serial: serial.to_owned(),
            state: state.to_owned(),
            model,
            product,
            transport_id,
        });
    }
    devices
}

/// Sends a length-prefixed command to the ADB server and reads the 4-byte status.
pub async fn send_command(stream: &mut TcpStream, cmd: &str) -> Result<(), AdbError> {
    send_command_within(ADB_TIMEOUT, stream, cmd).await
}

async fn send_command_within(limit: Duration, stream: &mut TcpStream, cmd: &str) -> Result<(), AdbError> {
    within(limit, async {
        let frame = format!("{:04x}{cmd}", cmd.len());
        stream.write_all(frame.as_bytes()).await?;
        stream.flush().await?;
        let mut status = [0u8; 4];
        stream.read_exact(&mut status).await?;
        match &status {
            b"OKAY" => Ok(()),
            b"FAIL" => {
                let reason = read_payload_inner(stream).await.unwrap_or_else(|_| "unknown failure".into());
                Err(AdbError::Remote(reason))
            }
            other => {
                Err(AdbError::Protocol(format!("unexpected ADB status: {}", String::from_utf8_lossy(other))))
            }
        }
    })
    .await
}

async fn read_payload_inner(stream: &mut TcpStream) -> Result<String, AdbError> {
    let mut len_hex = [0u8; 4];
    stream.read_exact(&mut len_hex).await?;
    read_payload_after_len(stream, &len_hex).await
}

async fn read_payload_after_len(stream: &mut TcpStream, len_hex: &[u8; 4]) -> Result<String, AdbError> {
    let len_str =
        std::str::from_utf8(len_hex).map_err(|_| AdbError::Protocol("invalid hex length".into()))?;
    let len = usize::from_str_radix(len_str, 16)
        .map_err(|_| AdbError::Protocol(format!("invalid hex length: {len_str}")))?;
    let mut buf = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut buf).await?;
    }
    String::from_utf8(buf).map_err(|_| AdbError::Protocol("invalid UTF-8 payload".into()))
}

/// Reads a 4-hex-digit length prefix followed by the UTF-8 payload.
pub async fn read_payload(stream: &mut TcpStream) -> Result<String, AdbError> {
    with_adb_timeout(read_payload_inner(stream)).await
}

/// Lists attached ADB devices via `host:devices-l`.
pub async fn list_devices(server: SocketAddr) -> Result<Vec<AdbDevice>, AdbError> {
    let mut stream = connect_adb(server).await?;
    send_command(&mut stream, "host:devices-l").await?;
    let payload = read_payload(&mut stream).await?;
    Ok(parse_devices_l(&payload))
}

/// Sets up TCP port forwarding (`adb -s <serial> forward tcp:<local> tcp:<remote>`)
/// and returns the bound local TCP port on `127.0.0.1`.
pub async fn forward_tcp(
    server: SocketAddr,
    serial: &str,
    local_port: u16,
    remote_port: u16,
) -> Result<u16, AdbError> {
    if !is_serial_allowed(serial) {
        return Err(AdbError::BlockedSerial(serial.to_owned()));
    }
    let mut port = if local_port == 0 { free_local_port().await? } else { local_port };
    let mut attempts = 0;
    loop {
        let mut stream = connect_adb(server).await?;
        let cmd = format!("host-serial:{serial}:forward:tcp:{port};tcp:{remote_port}");
        match send_command(&mut stream, &cmd).await {
            Ok(()) => return Ok(port),
            // A port that was free a moment ago can still be taken by the time
            // adb binds it. Only then is another port worth trying.
            Err(AdbError::Remote(reason))
                if local_port == 0 && attempts < BIND_RETRIES && is_bind_failure(&reason) =>
            {
                attempts += 1;
                port = free_local_port().await?;
            }
            Err(e) => return Err(e),
        }
    }
}

/// How many other ports [`forward_tcp`] tries when adb can't bind the one it picked.
const BIND_RETRIES: u32 = 4;

/// A local TCP port that is free right now.
async fn free_local_port() -> Result<u16, AdbError> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    Ok(listener.local_addr()?.port())
}

/// Whether an adb `FAIL` reason means the local port couldn't be bound,
/// for example "cannot bind listener: Address already in use".
fn is_bind_failure(reason: &str) -> bool {
    let reason = reason.to_ascii_lowercase();
    reason.contains("cannot bind") || reason.contains("already in use")
}

/// Runs `command` in a shell on `serial` (`adb -s <serial> shell <command>`)
/// and returns the connection carrying its output. The command runs as long
/// as the connection stays open; dropping it ends the command.
pub async fn shell(server: SocketAddr, serial: &str, command: &str) -> Result<TcpStream, AdbError> {
    if !is_serial_allowed(serial) {
        return Err(AdbError::BlockedSerial(serial.to_owned()));
    }
    let mut stream = connect_adb(server).await?;
    send_command(&mut stream, &format!("host:transport:{serial}")).await?;
    send_command(&mut stream, &format!("shell:{command}")).await?;
    Ok(stream)
}

/// A phone the adb server has a network connection to, after [`connect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// What adb knows it by.
    pub serial: String,
    /// adb just made it, rather than having it already.
    pub new: bool,
}

/// Connects the adb server to a phone's Wireless debugging (`adb connect
/// <device>`). The server signs in with its own key, so this works for a
/// phone that has paired this PC and fails for any other. A connection adb
/// already has counts even when the phone stopped answering on it
/// (`offline` in [`list_devices`]).
pub async fn connect(server: SocketAddr, device: SocketAddr) -> Result<Connection, AdbError> {
    let serial = device.to_string();
    let mut stream = connect_adb(server).await?;
    // adb answers OKAY either way, and says in words whether it connected.
    send_command_within(CONNECT_TIMEOUT, &mut stream, &format!("host:connect:{serial}")).await?;
    let said = within(CONNECT_TIMEOUT, read_payload_inner(&mut stream)).await?;
    if said.starts_with("already connected to") {
        Ok(Connection { serial, new: false })
    } else if said.starts_with("connected to") {
        Ok(Connection { serial, new: true })
    } else {
        Err(AdbError::Remote(said.trim().to_owned()))
    }
}

/// Whether `code` is one Wireless debugging could show: six digits, and nothing
/// else, since it goes into the server's command as text.
pub fn is_pairing_code(code: &str) -> bool {
    code.len() == PAIRING_CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit())
}

/// Pairs the adb server with a phone's Wireless debugging (`adb pair
/// <device>`), with the code the phone shows. From then on the phone lets the
/// server's key in. `device` has the port of the phone's code box, not the one
/// [`connect`] takes.
///
/// The code goes to the server over its own socket, as `adb pair` sends it,
/// and no process of this PC ever has it on its command line. An error never
/// repeats it.
pub async fn pair(server: SocketAddr, device: SocketAddr, code: &str) -> Result<(), AdbError> {
    if !is_pairing_code(code) {
        return Err(AdbError::Protocol(format!("a pairing code has {PAIRING_CODE_DIGITS} digits")));
    }
    let mut stream = connect_adb(server).await?;
    // adb answers OKAY first, and how it went in words.
    send_command(&mut stream, &format!("host:pair:{code}:{device}")).await?;
    let said = within(PAIR_TIMEOUT, read_payload_inner(&mut stream)).await?;
    if said.starts_with("Successfully paired") {
        Ok(())
    } else {
        Err(AdbError::Remote(said.trim().to_owned()))
    }
}

/// Makes the adb server forget a network device (`adb disconnect <serial>`),
/// which it otherwise connects to again every few seconds.
pub async fn disconnect(server: SocketAddr, serial: &str) -> Result<(), AdbError> {
    if !is_serial_allowed(serial) {
        return Err(AdbError::BlockedSerial(serial.to_owned()));
    }
    let mut stream = connect_adb(server).await?;
    send_command(&mut stream, &format!("host:disconnect:{serial}")).await
}

/// adb's opening message, as an adb server says it to a phone.
fn hello() -> Vec<u8> {
    const VERSION: u32 = 0x0100_0001;
    const MAX_DATA: u32 = 256 * 1024;
    let banner = b"host::\0";
    let sum: u32 = banner.iter().map(|b| u32::from(*b)).sum();
    let mut message = Vec::with_capacity(HEADER_BYTES + banner.len());
    for word in [A_CNXN, VERSION, MAX_DATA, banner.len() as u32, sum, !A_CNXN] {
        message.extend_from_slice(&word.to_le_bytes());
    }
    message.extend_from_slice(banner);
    message
}

const HEADER_BYTES: usize = 24;
const A_CNXN: u32 = u32::from_le_bytes(*b"CNXN");
const A_AUTH: u32 = u32::from_le_bytes(*b"AUTH");
const A_STLS: u32 = u32::from_le_bytes(*b"STLS");

/// Whether `header` is one adbd opens with: it connects, asks for a key or
/// (Wireless debugging) for TLS.
fn is_adbd_header(header: &[u8; HEADER_BYTES]) -> bool {
    let word = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    let command = word(0);
    matches!(command, A_CNXN | A_AUTH | A_STLS) && word(20) == !command
}

/// Whether adbd listens at `device`: it answers adb's hello as adbd does.
/// Other apps on a phone listen in the same port range, and an adb server
/// told to connect to one keeps trying it. An error when nothing accepts a
/// connection there.
///
/// The port of a code box ([`pair`]) counts anything but a pairing as a wrong
/// code, and stops after a few: check that `device` isn't one first.
pub async fn answers_like_adbd(device: SocketAddr) -> std::io::Result<bool> {
    let mut stream = tokio::time::timeout(PROBE_CONNECT_TIMEOUT, TcpStream::connect(device))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    let answer = async {
        stream.write_all(&hello()).await.ok()?;
        let mut header = [0u8; HEADER_BYTES];
        stream.read_exact(&mut header).await.ok()?;
        Some(is_adbd_header(&header))
    };
    Ok(tokio::time::timeout(PROBE_ANSWER_TIMEOUT, answer).await.ok().flatten().unwrap_or(false))
}

/// Makes sure an adb server answers at `server`, starting the usual one
/// (`adb start-server`) when none does. One that was asked for at another
/// address is somebody's own, and isn't started from here.
pub async fn ensure_server(server: SocketAddr) -> Result<(), AdbError> {
    if TcpStream::connect(server).await.is_ok() {
        return Ok(());
    }
    if server != DEFAULT_ADB_ADDR {
        return Err(AdbError::Protocol(format!("no adb server at {server}")));
    }
    let started = tokio::task::spawn_blocking(|| {
        std::process::Command::new("adb")
            .arg("start-server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
    })
    .await
    .map_err(|e| AdbError::Protocol(e.to_string()))??;
    if !started.success() {
        return Err(AdbError::Protocol(format!("adb start-server: {started}")));
    }
    TcpStream::connect(server).await?;
    Ok(())
}

/// Removes a TCP port forward (`adb -s <serial> forward --remove tcp:<local>`).
pub async fn kill_forward_tcp(server: SocketAddr, serial: &str, local_port: u16) -> Result<(), AdbError> {
    if !is_serial_allowed(serial) {
        return Err(AdbError::BlockedSerial(serial.to_owned()));
    }
    let mut stream = connect_adb(server).await?;
    let cmd = format!("host-serial:{serial}:killforward:tcp:{local_port}");
    send_command(&mut stream, &cmd).await?;
    Ok(())
}

/// Streams device list changes from `host:track-devices` until `cancel` is
/// triggered or the ADB server closes the connection.
pub async fn track_devices<F>(
    server: SocketAddr,
    cancel: CancellationToken,
    mut on_change: F,
) -> Result<(), AdbError>
where
    F: FnMut(Vec<AdbDevice>),
{
    let mut stream = tokio::select! {
        _ = cancel.cancelled() => return Ok(()),
        res = connect_adb(server) => res?,
    };
    send_command(&mut stream, "host:track-devices").await?;
    loop {
        let mut len_hex = [0u8; 4];
        tokio::select! {
            _ = cancel.cancelled() => return Ok(()),
            res = stream.read_exact(&mut len_hex) => { res?; }
        };
        let payload = tokio::select! {
            _ = cancel.cancelled() => return Ok(()),
            res = with_adb_timeout(read_payload_after_len(&mut stream, &len_hex)) => res?,
        };
        on_change(parse_devices_l(&payload));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(command: &[u8; 4], magic: Option<u32>) -> [u8; HEADER_BYTES] {
        let command = u32::from_le_bytes(*command);
        let mut header = [0u8; HEADER_BYTES];
        header[..4].copy_from_slice(&command.to_le_bytes());
        header[20..].copy_from_slice(&magic.unwrap_or(!command).to_le_bytes());
        header
    }

    /// A listener that answers whatever connects with `bytes`, then stays silent.
    async fn listener_saying(bytes: Vec<u8>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut said = [0u8; 31];
                let _ = socket.read_exact(&mut said).await;
                let _ = socket.write_all(&bytes).await;
                open.push(socket);
            }
        });
        addr
    }

    #[tokio::test]
    async fn adbd_is_told_from_whatever_else_listens_on_the_phone() {
        assert_eq!(hello().len(), 31);
        for command in [b"CNXN", b"AUTH", b"STLS"] {
            let addr = listener_saying(header(command, None).to_vec()).await;
            assert!(answers_like_adbd(addr).await.unwrap(), "{command:?}");
        }
        for other in [
            header(b"STLS", Some(7)).to_vec(),
            header(b"OPEN", None).to_vec(),
            b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(),
            b"STLS".to_vec(),
            Vec::new(),
        ] {
            let addr = listener_saying(other.clone()).await;
            assert!(!answers_like_adbd(addr).await.unwrap(), "{other:?}");
        }
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        assert_eq!(
            answers_like_adbd(closed).await.unwrap_err().kind(),
            std::io::ErrorKind::ConnectionRefused
        );
    }

    #[tokio::test]
    async fn adb_gets_longer_to_connect_to_a_phone_than_for_anything_else() {
        let phone: SocketAddr = "192.168.1.40:37123".parse().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_payload(&mut socket).await.unwrap();
            tokio::time::sleep(ADB_TIMEOUT * 2).await;
            let said = "connected to 192.168.1.40:37123";
            socket.write_all(format!("OKAY{:04x}{said}", said.len()).as_bytes()).await.unwrap();
        });
        assert!(connect(addr, phone).await.unwrap().new);
        assert!(matches!(disconnect(addr, "a;b").await, Err(AdbError::BlockedSerial(_))));
    }

    #[test]
    fn network_serials_are_told_from_cables_and_loopback() {
        for serial in [
            "192.168.1.40:5555",
            "[fe80::1]:5555",
            "pixel.lan:5555",
            "adb-1A2B3C4D-xYz._adb-tls-connect._tcp",
            "adb-1A2B3C4D-xYz._adb-tls-connect._tcp.",
        ] {
            assert!(is_network_serial(serial), "{serial}");
        }
        for serial in ["SYNTH_SERIAL_001", "emulator-5554", "127.0.0.1:5591", "localhost:5555", "[::1]:5555"]
        {
            assert!(!is_network_serial(serial), "{serial}");
        }
    }

    #[test]
    fn only_serials_made_of_serial_characters_are_allowed() {
        for serial in [
            "emulator-5554",
            "R5CT20ABCDE",
            "192.168.1.20:5555",
            "adb-R5CT20-abc._adb-tls-connect._tcp",
            "[fe80::1]:5555",
        ] {
            assert!(is_serial_allowed(serial), "{serial}");
        }
        for serial in [
            "",
            " emulator-5554",
            "emulator-5554 ",
            "a;b",
            "x:kill",
            "x:forward:tcp",
            "x:forward:tcp:1;tcp:2",
            "a b",
            "a
b",
            &"a".repeat(129),
        ] {
            assert!(!is_serial_allowed(serial), "{serial:?}");
        }
    }
    use std::sync::{Arc, Mutex};

    #[test]
    fn empty_serial_is_rejected_and_valid_serials_are_allowed() {
        assert!(!is_serial_allowed(""));
        assert!(!is_serial_allowed("   "));
        assert!(is_serial_allowed("emulator-5554"));
        assert!(is_serial_allowed("SYNTH_SERIAL_001"));
    }

    #[test]
    fn parse_devices_l_parses_metadata() {
        let sample = "\
List of devices attached
SYNTH_SERIAL_001       device product:dm1q model:Test_Phone device:dm1q transport_id:1
emulator-5554          device product:sdk_gphone64_x86_64 model:Pixel_9 device:emu64x transport_id:2
192.168.1.40:5555      offline transport_id:3
";
        let devices = parse_devices_l(sample);
        assert_eq!(devices.len(), 3);
        assert_eq!(
            devices[0],
            AdbDevice {
                serial: "SYNTH_SERIAL_001".into(),
                state: "device".into(),
                model: Some("Test_Phone".into()),
                product: Some("dm1q".into()),
                transport_id: Some("1".into()),
            }
        );
        assert!(devices[0].is_online());
        assert_eq!(
            devices[1],
            AdbDevice {
                serial: "emulator-5554".into(),
                state: "device".into(),
                model: Some("Pixel_9".into()),
                product: Some("sdk_gphone64_x86_64".into()),
                transport_id: Some("2".into()),
            }
        );
        assert!(devices[1].is_online());
        assert_eq!(
            devices[2],
            AdbDevice {
                serial: "192.168.1.40:5555".into(),
                state: "offline".into(),
                model: None,
                product: None,
                transport_id: Some("3".into()),
            }
        );
        assert!(!devices[2].is_online());
    }

    #[test]
    fn only_bind_failures_count_as_bind_failures() {
        assert!(is_bind_failure(
            "cannot bind listener: cannot bind to 127.0.0.1:5000: Address already in use (98)"
        ));
        assert!(is_bind_failure("Address already in use"));
        assert!(!is_bind_failure("device offline"));
        assert!(!is_bind_failure("device unauthorized."));
        assert!(!is_bind_failure("more than one device/emulator"));
    }

    /// A mock adb server that answers each `forward` with the next of
    /// `replies` (`None` = OKAY, `Some(reason)` = FAIL) and records the commands.
    async fn forward_server(replies: Vec<Option<&'static str>>) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let seen = commands.clone();
        tokio::spawn(async move {
            let mut replies = replies.into_iter();
            while let Ok((mut socket, _)) = listener.accept().await {
                let Ok(cmd) = read_payload(&mut socket).await else { continue };
                seen.lock().unwrap().push(cmd);
                match replies.next().flatten() {
                    None => {
                        let _ = socket.write_all(b"OKAY").await;
                    }
                    Some(reason) => {
                        let frame = format!("FAIL{:04x}{reason}", reason.len());
                        let _ = socket.write_all(frame.as_bytes()).await;
                    }
                }
                let _ = socket.flush().await;
            }
        });
        (addr, commands)
    }

    #[tokio::test]
    async fn forward_tries_another_port_only_when_adb_cannot_bind() {
        let (addr, commands) =
            forward_server(vec![Some("cannot bind listener: Address already in use"), None]).await;
        let port = forward_tcp(addr, "emulator-5554", 0, 53319).await.unwrap();
        let commands = commands.lock().unwrap().clone();
        assert_eq!(commands.len(), 2, "one retry after the bind failure");
        assert!(commands[1].contains(&format!("forward:tcp:{port};tcp:53319")));

        let (addr, commands) = forward_server(vec![Some("device offline")]).await;
        let err = forward_tcp(addr, "emulator-5554", 0, 53319).await.unwrap_err();
        assert!(matches!(err, AdbError::Remote(ref r) if r == "device offline"));
        assert_eq!(commands.lock().unwrap().len(), 1, "other errors are not retried");

        let (addr, commands) = forward_server(vec![Some("cannot bind listener"); 10]).await;
        assert!(forward_tcp(addr, "emulator-5554", 0, 53319).await.is_err());
        assert_eq!(commands.lock().unwrap().len(), 1 + BIND_RETRIES as usize, "retries are bounded");

        let (addr, commands) = forward_server(vec![Some("cannot bind listener")]).await;
        assert!(forward_tcp(addr, "emulator-5554", 5000, 53319).await.is_err());
        assert_eq!(commands.lock().unwrap().len(), 1, "a port the caller chose is not swapped");
    }

    /// A mock adb server that answers one `connect` with OKAY and `said`.
    async fn connect_server(said: &'static str) -> (SocketAddr, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let command = read_payload(&mut socket).await.unwrap();
            socket.write_all(format!("OKAY{:04x}{said}", said.len()).as_bytes()).await.unwrap();
            command
        });
        (addr, server)
    }

    #[tokio::test]
    async fn connect_tells_a_phone_that_let_adb_in_from_one_that_did_not() {
        let phone: SocketAddr = "192.168.1.40:37123".parse().unwrap();

        let (addr, server) = connect_server("connected to 192.168.1.40:37123").await;
        assert_eq!(connect(addr, phone).await.unwrap(), Connection { serial: phone.to_string(), new: true });
        assert_eq!(server.await.unwrap(), "host:connect:192.168.1.40:37123");

        let (addr, _server) = connect_server("already connected to 192.168.1.40:37123").await;
        assert_eq!(connect(addr, phone).await.unwrap(), Connection { serial: phone.to_string(), new: false });

        // A phone that hasn't paired this PC: adb says so in words, after OKAY.
        let (addr, _server) = connect_server("failed to authenticate to 192.168.1.40:37123\n").await;
        let err = connect(addr, phone).await.unwrap_err();
        assert!(matches!(err, AdbError::Remote(ref why) if why.starts_with("failed to authenticate")));

        // The serial is one the USB watcher leaves alone, and adb commands accept.
        assert!(is_network_serial("192.168.1.40:37123") && is_serial_allowed("192.168.1.40:37123"));
    }

    #[tokio::test]
    async fn pair_sends_the_code_to_the_server_and_tells_whether_the_phone_took_it() {
        let phone: SocketAddr = "192.168.1.40:37123".parse().unwrap();
        let (addr, server) =
            connect_server("Successfully paired to 192.168.1.40:37123 [guid=adb-SYNTH-abcdef]").await;
        pair(addr, phone, "012345").await.unwrap();
        assert_eq!(server.await.unwrap(), "host:pair:012345:192.168.1.40:37123");

        let (addr, _server) = connect_server("Failed: Wrong password or connection was dropped.").await;
        let err = pair(addr, phone, "012345").await.unwrap_err();
        assert!(matches!(err, AdbError::Remote(ref why) if why.contains("Wrong password")));
        assert!(!err.to_string().contains("012345"), "the code is never repeated");

        // An IPv6 address keeps its brackets.
        let (addr, server) = connect_server("Successfully paired to [fd00::40]:37123").await;
        pair(addr, "[fd00::40]:37123".parse().unwrap(), "012345").await.unwrap();
        assert_eq!(server.await.unwrap(), "host:pair:012345:[fd00::40]:37123");
    }

    #[tokio::test]
    async fn only_six_digits_are_ever_sent_as_a_code() {
        // Nobody listens here, so a code that went out would be an I/O error.
        let nowhere: SocketAddr = "127.0.0.1:9".parse().unwrap();
        for code in ["", "12345", "1234567", "12345a", "12 456", "1234:6", "١٢٣٤٥٦", "123456\n"] {
            let err = pair(nowhere, "192.168.1.40:37123".parse().unwrap(), code).await.unwrap_err();
            assert!(matches!(err, AdbError::Protocol(_)), "{code:?}");
        }
        assert!(is_pairing_code("000000"));
    }

    #[tokio::test]
    async fn pair_doesnt_wait_for_good_and_notices_a_server_that_died() {
        let phone: SocketAddr = "192.168.1.40:37123".parse().unwrap();
        // Says OKAY, then nothing.
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = silent.accept().await.unwrap();
            read_payload(&mut socket).await.unwrap();
            socket.write_all(b"OKAY").await.unwrap();
            socket
        });
        let err = pair(addr, phone, "012345").await.unwrap_err();
        assert!(matches!(err, AdbError::Io(ref e) if e.kind() == std::io::ErrorKind::TimedOut));
        drop(server.await.unwrap());

        // Crashes while it pairs.
        let crashing = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = crashing.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = crashing.accept().await.unwrap();
            read_payload(&mut socket).await.unwrap();
            socket.write_all(b"OKAY").await.unwrap();
        });
        let err = pair(addr, phone, "012345").await.unwrap_err();
        assert!(matches!(err, AdbError::Io(ref e) if e.kind() == std::io::ErrorKind::UnexpectedEof));
    }

    #[tokio::test]
    async fn a_server_that_answers_is_not_started_again() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(ensure_server(addr).await.is_ok());
        drop(listener);
        // Nothing there, and not the usual address: left alone.
        assert!(ensure_server(addr).await.is_err());
    }

    #[tokio::test]
    async fn shell_picks_the_device_then_streams_the_commands_output() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let transport = read_payload(&mut socket).await.unwrap();
            socket.write_all(b"OKAY").await.unwrap();
            let shell = read_payload(&mut socket).await.unwrap();
            socket.write_all(b"OKAY").await.unwrap();
            socket.write_all(b"ready 41234\n").await.unwrap();
            (transport, shell)
        });
        let mut stream = shell(addr, "R5CT1234", "echo hi").await.unwrap();
        let mut line = String::new();
        tokio::io::AsyncBufReadExt::read_line(&mut tokio::io::BufReader::new(&mut stream), &mut line)
            .await
            .unwrap();
        assert_eq!(line, "ready 41234\n");
        let (transport, shell_cmd) = server.await.unwrap();
        assert_eq!(transport, "host:transport:R5CT1234");
        assert_eq!(shell_cmd, "shell:echo hi");
    }

    #[tokio::test]
    async fn mock_adb_server_forward_killforward_and_track_devices() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let commands = Arc::new(Mutex::new(Vec::<String>::new()));
        let commands_srv = commands.clone();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let commands_srv = commands_srv.clone();
                tokio::spawn(async move {
                    let Ok(cmd) = read_payload(&mut socket).await else { return };
                    commands_srv.lock().unwrap().push(cmd.clone());
                    if cmd == "host:track-devices" {
                        let _ = socket.write_all(b"OKAY").await;
                        let update1 = "emulator-5554\tdevice\n";
                        let frame1 = format!("{:04x}{update1}", update1.len());
                        let _ = socket.write_all(frame1.as_bytes()).await;
                        let _ = socket.flush().await;
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    } else if cmd.starts_with("host-serial:") {
                        let _ = socket.write_all(b"OKAY").await;
                        let _ = socket.flush().await;
                    } else if cmd == "host:devices-l" {
                        let _ = socket.write_all(b"OKAY").await;
                        let body =
                            "List of devices attached\nemulator-5554 device model:Pixel_9 transport_id:4\n";
                        let frame = format!("{:04x}{body}", body.len());
                        let _ = socket.write_all(frame.as_bytes()).await;
                        let _ = socket.flush().await;
                    }
                });
            }
        });

        // Empty serial must be rejected before even connecting.
        let blocked_res = forward_tcp(addr, "   ", 0, 53319).await;
        assert!(matches!(blocked_res, Err(AdbError::BlockedSerial(_))));
        let blocked_kill = kill_forward_tcp(addr, "", 12345).await;
        assert!(matches!(blocked_kill, Err(AdbError::BlockedSerial(_))));

        let devs = list_devices(addr).await.unwrap();
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].serial, "emulator-5554");

        let port = forward_tcp(addr, "emulator-5554", 0, 53319).await.unwrap();
        assert_ne!(port, 0);
        kill_forward_tcp(addr, "emulator-5554", port).await.unwrap();

        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        let mut tracked = Vec::new();
        track_devices(addr, cancel_clone, |list| {
            tracked = list;
            cancel.cancel();
        })
        .await
        .unwrap();

        assert_eq!(tracked.len(), 1);
        assert_eq!(tracked[0].serial, "emulator-5554");
        assert!(tracked[0].is_online());

        let recorded = commands.lock().unwrap().clone();
        assert!(recorded.iter().any(|c| c == "host:devices-l"));
        assert!(
            recorded.iter().any(|c| c == &format!("host-serial:emulator-5554:forward:tcp:{port};tcp:53319"))
        );
        assert!(recorded.iter().any(|c| c == &format!("host-serial:emulator-5554:killforward:tcp:{port}")));
        assert!(recorded.iter().any(|c| c == "host:track-devices"));

        srv.abort();
    }

    #[tokio::test]
    async fn hung_adb_server_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });

        let err = list_devices(addr).await.unwrap_err();
        assert!(matches!(err, AdbError::Io(ref e) if e.kind() == std::io::ErrorKind::TimedOut));
        srv.abort();
    }
}
