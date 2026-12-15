// SPDX-License-Identifier: MPL-2.0
//! Reaching a phone's Wireless debugging from this PC's adb, so its Elevated
//! helper can be started without a cable (`docs/protocol/elevated-usb.md`).
//!
//! A phone whose user paired this PC under Wireless debugging lets this PC's
//! adb in, but on a port that changes each time Wireless debugging turns on.
//! adb looks that port up over mDNS, and only when it was built to: the adb
//! in Debian and Ubuntu isn't, and a phone asleep doesn't answer anyway. So
//! the phone says the port in its request, and adb is told to connect to it
//! at the address the phone is connected from.
//!
//! A phone that can't find its own port (Android 17 hides it from apps that
//! aren't paired with it) asks without one. Then this PC uses an adb
//! connection it already has to the phone's address, or else tries the phone's
//! open ports in Android's range for its Wireless debugging ([`find`]). Other
//! apps listen in that range too, so only a port that answers like adbd is
//! given to adb: an adb server connected to anything else shows it as a phone
//! that went offline, and tries it again every few seconds for good.
//!
//! While its user pairs a device, the phone listens on one more port in that
//! range, for the code it shows ([`crate::adb_pair`]). That one takes anything
//! but a pairing for a wrong code and gives up after a few, so [`listener_at`]
//! tells it apart before adb's hello goes anywhere.
//!
//! Which phone answered is checked before anything runs on it: the request
//! names the app's installed APK, whose path Android makes up at random for
//! each install, so only the phone that asked has that file.

use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};

use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use tokio::{io::AsyncReadExt, net::TcpStream};

/// How long the phone may take to say whether it has the app's APK.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// How many times a phone that just connected is asked (adb shows it as
/// offline for a moment first).
const CHECK_TRIES: u32 = 8;
const CHECK_AGAIN: Duration = Duration::from_millis(400);
/// Addresses of the phone tried, at most.
const MAX_ADDRESSES: usize = 3;
/// What the phone prints when it has the APK.
const HERE: &str = "g7link-apk-here";
/// The ports Android gives Wireless debugging (Linux's ephemeral range).
pub(crate) const PORTS: std::ops::RangeInclusive<u16> = 32768..=60999;
/// LocalSend's ports, which the app itself listens on.
const NOT_ADB: std::ops::RangeInclusive<u16> = 53317..=53322;
/// Ports tried at once.
const PROBES_AT_ONCE: usize = 128;

/// Ports to try at an address where nothing answers, not even to refuse.
const GIVE_UP_AFTER: usize = 8 * PROBES_AT_ONCE;

/// For a port to accept a connection, and then to show a certificate.
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const PROBE_ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

/// What listens on one of a phone's ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listener {
    /// Wireless debugging, for adb to connect to.
    Debugging,
    /// Wireless debugging's code box, for adb to pair with.
    CodeBox,
    /// Another app.
    Other,
}

/// What listens at `at`; an error when nothing accepts a connection there.
///
/// A code box speaks TLS from the first byte, with a certificate only it has,
/// and Wireless debugging itself speaks adb. So TLS is tried first, and adb's
/// hello only goes to a port that has none: a code box never gets it.
pub(crate) async fn listener_at(at: SocketAddr) -> std::io::Result<Listener> {
    match certificate_at(at).await? {
        Some(certificate) if is_code_box(&certificate) => Ok(Listener::CodeBox),
        Some(_) => Ok(Listener::Other),
        None if g7link_adb::answers_like_adbd(at).await? => Ok(Listener::Debugging),
        None => Ok(Listener::Other),
    }
}

/// The certificate a TLS server at `at` shows, or `None` when it isn't one.
/// Nothing is said to it beyond the greeting: the handshake ends there.
async fn certificate_at(at: SocketAddr) -> std::io::Result<Option<Vec<u8>>> {
    let stream = tokio::time::timeout(PROBE_CONNECT_TIMEOUT, TcpStream::connect(at))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    let look = Arc::new(Look::default());
    let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(look.clone())
        .with_no_client_auth();
    let greeting = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::IpAddress(at.ip().into()), stream);
    let _ = tokio::time::timeout(PROBE_ANSWER_TIMEOUT, greeting).await;
    Ok(look.0.get().cloned())
}

/// Keeps the certificate it is shown, and trusts none.
#[derive(Debug, Default)]
struct Look(OnceLock<Vec<u8>>);

impl ServerCertVerifier for Look {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let _ = self.0.set(end_entity.to_vec());
        Err(rustls::Error::General("only looking".into()))
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes()
    }
}

/// Whether a certificate is the one Android makes for each code box: its names
/// are `O=Android, CN=Adb`, whatever the phone.
fn is_code_box(certificate: &[u8]) -> bool {
    // An attribute of a name: its OID (2.5.4.x), then a string of a few kinds.
    let names = |attribute: u8, value: &[u8]| {
        certificate.windows(5 + value.len()).any(|w| {
            w[..3] == [0x55, 0x04, attribute]
                && usize::from(w[4]) == value.len()
                && matches!(w[3], 0x0c | 0x13 | 0x14 | 0x16)
                && w[5..] == *value
        })
    };
    names(0x0a, b"Android") && names(0x03, b"Adb")
}

/// Why a phone couldn't be reached through its Wireless debugging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// This PC has no adb server, and none could be started.
    Missing(String),
    /// There's no address to try, or nothing answers at it.
    Unreachable(String),
    /// The phone answers, but no Wireless debugging does.
    NotFound,
    /// Wireless debugging answers on this port, and doesn't let this PC in.
    NotPaired(u16),
    /// Another phone answers on this port.
    NotThisPhone(u16),
    Other(String),
}

impl Failure {
    /// How much it tells: of several addresses or ports, the one that says
    /// the most is what went wrong.
    fn weight(&self) -> u8 {
        match self {
            Failure::NotPaired(_) => 5,
            Failure::NotThisPhone(_) => 4,
            Failure::Missing(_) => 3,
            Failure::Other(_) => 2,
            Failure::NotFound => 1,
            Failure::Unreachable(_) => 0,
        }
    }

    /// The one of the two that says more (the first, when they say as much).
    pub(crate) fn or(self, other: Failure) -> Failure {
        if other.weight() > self.weight() { other } else { self }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Missing(why) => write!(f, "adb isn't running on this PC: {why}"),
            Failure::Unreachable(why) => write!(f, "its Wireless debugging can't be reached: {why}"),
            Failure::NotFound => f.write_str("its Wireless debugging didn't answer on any port"),
            Failure::NotPaired(port) => {
                write!(
                    f,
                    "its Wireless debugging (port {port}) doesn't know this PC's adb key: pair it again"
                )
            }
            Failure::NotThisPhone(port) => write!(f, "another phone answers on port {port}"),
            Failure::Other(why) => write!(f, "adb couldn't use its Wireless debugging: {why}"),
        }
    }
}

/// The phone's addresses, with an adb server ready to connect to them.
pub(crate) async fn ready(server: SocketAddr, peer: &[IpAddr]) -> Result<Vec<IpAddr>, Failure> {
    let addresses = addresses(peer);
    if addresses.is_empty() {
        return Err(Failure::Unreachable("the phone isn't on this PC's network".into()));
    }
    g7link_adb::ensure_server(server).await.map_err(|e| Failure::Missing(e.to_string()))?;
    Ok(addresses)
}

/// The adb serial of the phone that asked, reached over its Wireless
/// debugging. `peer` is where the phone's connection comes from, `port` what
/// it says its Wireless debugging listens on, and `apk` its app's installed
/// APK (already checked to be a plain path).
pub(crate) async fn route(
    server: SocketAddr,
    peer: &[IpAddr],
    port: u16,
    apk: &str,
) -> Result<String, Failure> {
    let addresses = ready(server, peer).await?;
    forget_dead(server, &addresses, &g7link_adb::list_devices(server).await.unwrap_or_default()).await;
    let mut failed: Option<Failure> = None;
    for ip in addresses {
        match try_port(server, SocketAddr::new(ip, port), apk).await {
            Ok(serial) => return Ok(serial),
            Err(e) => failed = Some(failed.map_or(e.clone(), |f| f.or(e))),
        }
    }
    Err(failed.unwrap_or(Failure::NotFound))
}

/// The adb serial of the phone that asked without naming its Wireless
/// debugging port: a connection adb already has to the phone's address, or
/// else the port in Android's range that answers as its Wireless debugging.
/// Either way the phone is checked to be the one with `apk`.
pub(crate) async fn find(server: SocketAddr, peer: &[IpAddr], apk: &str) -> Result<String, Failure> {
    let addresses = ready(server, peer).await?;
    find_at(server, &addresses, PORTS, apk).await
}

async fn find_at(
    server: SocketAddr,
    addresses: &[IpAddr],
    ports: std::ops::RangeInclusive<u16>,
    apk: &str,
) -> Result<String, Failure> {
    let devices = g7link_adb::list_devices(server).await.unwrap_or_default();
    for device in devices.iter().filter(|d| d.is_online() && at_any(&d.serial, addresses)) {
        if has_apk_soon(server, &device.serial, apk).await == Some(true) {
            return Ok(device.serial.clone());
        }
    }
    forget_dead(server, addresses, &devices).await;
    let mut failed: Option<Failure> = None;
    for ip in addresses.iter().filter(|ip| ip.is_ipv4()) {
        let found = search(*ip, ports.clone(), Listener::Debugging).await;
        let mut failure = if found.reached {
            Failure::NotFound
        } else {
            Failure::Unreachable(format!("nothing answers at {ip}"))
        };
        for port in found.ports {
            match try_port(server, SocketAddr::new(*ip, port), apk).await {
                Ok(serial) => return Ok(serial),
                Err(e) => failure = failure.or(e),
            }
        }
        failed = Some(failed.map_or(failure.clone(), |f| f.or(failure)));
    }
    Err(failed.unwrap_or_else(|| Failure::Unreachable("the phone has no IPv4 address here".into())))
}

/// Has adb connect to `device` and checks it is the phone with `apk`. What
/// adb was made to connect to here and can't use, it forgets again.
async fn try_port(server: SocketAddr, device: SocketAddr, apk: &str) -> Result<String, Failure> {
    // adb says it failed to connect whether the phone refused this PC's key or
    // the network dropped the attempt, so a refusal counts the second time.
    for _ in 0..2 {
        let why = match g7link_adb::connect(server, device).await {
            // A phone adb already reaches (an earlier start, or `adb connect`)
            // says so, and is used as it is.
            Ok(connection) => {
                let has = has_apk_soon(server, &connection.serial, apk).await;
                if has == Some(true) {
                    return Ok(connection.serial);
                }
                if connection.new || !is_online(server, &connection.serial).await {
                    let _ = g7link_adb::disconnect(server, &connection.serial).await;
                }
                if has == Some(false) {
                    return Err(Failure::NotThisPhone(device.port()));
                }
                format!("{device} stopped answering adb")
            }
            Err(g7link_adb::AdbError::Remote(said)) if said.starts_with("failed to authenticate") => {
                return Err(Failure::NotPaired(device.port()));
            }
            Err(g7link_adb::AdbError::Remote(said)) => said,
            Err(e) => return Err(Failure::Other(e.to_string())),
        };
        match listener_at(device).await {
            Ok(Listener::Debugging) => {}
            Ok(_) => return Err(Failure::NotFound),
            Err(_) => return Err(Failure::Unreachable(why)),
        }
    }
    Err(Failure::NotPaired(device.port()))
}

async fn is_online(server: SocketAddr, serial: &str) -> bool {
    g7link_adb::list_devices(server)
        .await
        .is_ok_and(|devices| devices.iter().any(|d| d.serial == serial && d.is_online()))
}

/// Has adb forget the offline `devices` at the phone's `addresses` whose port
/// isn't Wireless debugging's, or no longer is: those connections can't come back.
async fn forget_dead(server: SocketAddr, addresses: &[IpAddr], devices: &[g7link_adb::AdbDevice]) {
    for device in devices.iter().filter(|d| d.state == "offline" && at_any(&d.serial, addresses)) {
        let Ok(at) = device.serial.parse::<SocketAddr>() else { continue };
        let dead = match listener_at(at).await {
            Ok(listener) => listener != Listener::Debugging,
            Err(e) => e.kind() == std::io::ErrorKind::ConnectionRefused,
        };
        if dead {
            tracing::info!(
                serial = device.serial,
                "adb had a connection to something that isn't Wireless debugging; dropped it"
            );
            let _ = g7link_adb::disconnect(server, &device.serial).await;
        }
    }
}

/// Whether adb's `serial` is a network device at one of `addresses`.
fn at_any(serial: &str, addresses: &[IpAddr]) -> bool {
    let Some((host, _)) = serial.rsplit_once(':') else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.parse::<IpAddr>().is_ok_and(|ip| addresses.contains(&ip.to_canonical()))
}

/// What a search of a phone's ports found.
pub(crate) struct Found {
    /// The ports with what was searched for, lowest first.
    pub(crate) ports: Vec<u16>,
    /// The phone answered at all, if only to refuse.
    pub(crate) reached: bool,
}

/// Searches `ports` at `ip` for `wanted`.
pub(crate) async fn search(ip: IpAddr, ports: std::ops::RangeInclusive<u16>, wanted: Listener) -> Found {
    let ports: Vec<u16> = ports.filter(|p| !NOT_ADB.contains(p)).collect();
    let mut found = Found { ports: Vec::new(), reached: false };
    let mut silent = 0;
    for chunk in ports.chunks(PROBES_AT_ONCE) {
        let mut probes = tokio::task::JoinSet::new();
        for &port in chunk {
            probes.spawn(async move { (port, listener_at(SocketAddr::new(ip, port)).await) });
        }
        while let Some(done) = probes.join_next().await {
            match done {
                Ok((port, Ok(listener))) => {
                    found.reached = true;
                    if listener == wanted {
                        found.ports.push(port);
                    }
                }
                Ok((_, Err(e))) if e.kind() == std::io::ErrorKind::ConnectionRefused => found.reached = true,
                _ => {}
            }
        }
        // A phone refuses its closed ports. One that's silent on this many
        // isn't there, and waiting for each of the rest takes over a minute.
        silent += chunk.len();
        if !found.ports.is_empty() || (!found.reached && silent >= GIVE_UP_AFTER) {
            break;
        }
    }
    found.ports.sort_unstable();
    found
}

/// The phone's addresses adb is told to try: IPv4 first (adb's own choice
/// for Wireless debugging), each once.
fn addresses(peer: &[IpAddr]) -> Vec<IpAddr> {
    let mut addresses: Vec<IpAddr> = Vec::new();
    for ip in peer.iter().map(IpAddr::to_canonical) {
        if !ip.is_loopback() && !ip.is_unspecified() && !addresses.contains(&ip) {
            addresses.push(ip);
        }
    }
    addresses.sort_by_key(IpAddr::is_ipv6);
    addresses.truncate(MAX_ADDRESSES);
    addresses
}

/// [`has_apk`] for a phone adb just connected to, which it may still be signing in to.
async fn has_apk_soon(server: SocketAddr, serial: &str, apk: &str) -> Option<bool> {
    for _ in 0..CHECK_TRIES {
        match has_apk(server, serial, apk).await {
            Some(has) => return Some(has),
            None => tokio::time::sleep(CHECK_AGAIN).await,
        }
    }
    None
}

/// Whether the phone adb knows as `serial` has `apk`: `None` when it couldn't be asked.
async fn has_apk(server: SocketAddr, serial: &str, apk: &str) -> Option<bool> {
    let command = format!("test -f {apk} && echo {HERE}");
    let ask = async {
        let stream = g7link_adb::shell(server, serial, &command).await.ok()?;
        let mut said = Vec::new();
        // The mark and a line break, or nothing: never much.
        stream.take(256).read_to_end(&mut said).await.ok()?;
        Some(String::from_utf8_lossy(&said).contains(HERE))
    };
    tokio::time::timeout(CHECK_TIMEOUT, ask).await.ok().flatten()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::Ipv4Addr;

    use tokio::io::AsyncWriteExt;

    use super::*;

    const APK: &str = "/data/app/~~a==/app.g7link-b==/base.apk";
    const PHONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 40));

    /// A mock adb server that can connect to a phone at `serial`, which has [`APK`].
    async fn adb_reaching(serial: &'static str) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let Ok(command) = g7link_adb::read_payload(&mut socket).await else { continue };
                if command == format!("host:connect:{serial}") {
                    let said = format!("connected to {serial}");
                    let _ = socket.write_all(format!("OKAY{:04x}{said}", said.len()).as_bytes()).await;
                } else if command.starts_with("host:connect:") {
                    let said = "failed to authenticate";
                    let _ = socket.write_all(format!("OKAY{:04x}{said}", said.len()).as_bytes()).await;
                } else if command == format!("host:transport:{serial}") {
                    let _ = socket.write_all(b"OKAY").await;
                    let Ok(shell) = g7link_adb::read_payload(&mut socket).await else { continue };
                    let _ = socket.write_all(b"OKAY").await;
                    if shell == format!("shell:test -f {APK} && echo {HERE}") {
                        let _ = socket.write_all(format!("{HERE}\n").as_bytes()).await;
                    }
                } else {
                    let _ = socket.write_all(b"FAIL000edevice offline").await;
                }
            }
        });
        addr
    }

    #[tokio::test]
    async fn adb_connects_to_the_port_the_phone_named_and_checks_it_is_that_phone() {
        let server = adb_reaching("192.168.1.40:37123").await;
        assert_eq!(route(server, &[PHONE], 37123, APK).await, Ok("192.168.1.40:37123".to_owned()));
        // The phone's address as an IPv6 socket reports it is still that phone.
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 168, 1, 40).to_ipv6_mapped());
        assert_eq!(route(server, &[mapped], 37123, APK).await, Ok("192.168.1.40:37123".to_owned()));
        // Over the relay there is no address to connect to.
        assert!(matches!(route(server, &[], 37123, APK).await, Err(Failure::Unreachable(_))));
    }

    #[tokio::test]
    async fn only_the_phone_with_the_apps_own_apk_is_the_one_that_asked() {
        let server = adb_reaching("192.168.1.40:37123").await;
        assert_eq!(has_apk(server, "192.168.1.40:37123", APK).await, Some(true));
        // Another install's APK isn't on it: it's somebody else's phone.
        let other = "/data/app/~~c==/app.g7link-d==/base.apk";
        assert_eq!(has_apk(server, "192.168.1.40:37123", other).await, Some(false));
        assert_eq!(route(server, &[PHONE], 37123, other).await, Err(Failure::NotThisPhone(37123)));
        // A phone adb can't run anything on yet can't say either way.
        assert_eq!(has_apk(server, "192.168.1.41:40000", APK).await, None);
    }

    const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    /// The first bytes each connection sent.
    type Firsts = Arc<std::sync::Mutex<Vec<Vec<u8>>>>;

    /// A phone's open code box, with the certificate Android gives one, on the
    /// first free port from `from`. It keeps what each connection opened with.
    pub(crate) async fn code_box(from: u16) -> (u16, Firsts) {
        tls_server(from, &[(0x06, "US"), (0x0a, "Android"), (0x03, "Adb")]).await
    }

    /// A TLS server whose certificate has the names `names`.
    async fn tls_server(from: u16, names: &[(u8, &str)]) -> (u16, Firsts) {
        let identity = crate::localsend::self_signed_identity(names).unwrap();
        let config =
            rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![identity.cert_der.into()],
                    rustls::pki_types::PrivateKeyDer::Pkcs8(identity.key_pkcs8.into()),
                )
                .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let firsts = Firsts::default();
        let (socket, port) = bind(from).await;
        let keep = firsts.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = socket.accept().await {
                let mut first = [0u8; 2];
                let _ = socket.peek(&mut first).await;
                keep.lock().unwrap().push(first.to_vec());
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acceptor.accept(socket).await {
                        let _ = tls.read_u8().await;
                    }
                });
            }
        });
        (port, firsts)
    }

    async fn bind(from: u16) -> (tokio::net::TcpListener, u16) {
        for port in from..from + 400 {
            if let Ok(listener) = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                return (listener, port);
            }
        }
        panic!("no free port from {from}");
    }

    #[tokio::test]
    async fn a_code_box_is_told_from_everything_else_before_adbs_hello() {
        let at = |port| SocketAddr::new(LOCAL, port);
        let (open, firsts) = code_box(40000).await;
        assert_eq!(listener_at(at(open)).await.unwrap(), Listener::CodeBox);
        assert_eq!(firsts.lock().unwrap().len(), 1, "one connection: each counts as a wrong code");
        assert!(firsts.lock().unwrap()[0].starts_with(&[0x16, 0x03]), "and it's TLS");
        // Another app's TLS server, one named after adb included.
        let (other, _) = tls_server(open + 1, &[(0x03, "LocalSend User")]).await;
        assert_eq!(listener_at(at(other)).await.unwrap(), Listener::Other);
        let (named, _) = tls_server(other + 1, &[(0x0a, "Example"), (0x03, "Adb")]).await;
        assert_eq!(listener_at(at(named)).await.unwrap(), Listener::Other);
        let adbd = listener(named + 1, STLS).await;
        assert_eq!(listener_at(at(adbd)).await.unwrap(), Listener::Debugging);
        let http = listener(adbd + 1, b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        assert_eq!(listener_at(at(http)).await.unwrap(), Listener::Other);
        assert!(listener_at(at(9)).await.is_err());
    }

    #[tokio::test]
    async fn a_search_for_wireless_debugging_passes_an_open_code_box_by() {
        let (open, firsts) = code_box(41000).await;
        let adbd = listener(open + 1, STLS).await;
        let (server, log) = adb(String::new(), "failed to authenticate to").await;
        let found = find_at(server, &[LOCAL], open..=adbd, APK).await;
        assert_eq!(found, Err(Failure::NotPaired(adbd)));
        assert_eq!(asked(&log, &format!("host:connect:127.0.0.1:{open}")), 0);
        assert!(firsts.lock().unwrap().iter().all(|first| first.starts_with(&[0x16, 0x03])));
    }

    /// Listens on a port in Android's range and answers with `bytes`, as
    /// Wireless debugging or another app would; on the first free port from `from`.
    pub(crate) async fn listener(from: u16, bytes: &'static [u8]) -> u16 {
        let (listener, port) = bind(from).await;
        tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((mut socket, _)) = listener.accept().await {
                let _ = socket.write_all(bytes).await;
                open.push(socket);
            }
        });
        port
    }

    /// `STLS`, as Wireless debugging answers adb's hello.
    pub(crate) const STLS: &[u8] =
        &[b'S', b'T', b'L', b'S', 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, !b'S', !b'T', !b'L', !b'S'];

    /// A mock adb server that lists `devices`, says `connect` when told to
    /// connect, and keeps what it was asked.
    async fn adb(
        devices: String,
        connect: &'static str,
    ) -> (SocketAddr, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let Ok(command) = g7link_adb::read_payload(&mut socket).await else { continue };
                log.lock().unwrap().push(command.clone());
                let said = match command.as_str() {
                    "host:devices-l" => devices.clone(),
                    c if c.starts_with("host:connect:") => {
                        format!("{connect} {}", c.trim_start_matches("host:connect:"))
                    }
                    c if c.starts_with("host:disconnect:") => "disconnected".into(),
                    _ => {
                        let _ = socket.write_all(b"FAIL000edevice offline").await;
                        continue;
                    }
                };
                let _ = socket.write_all(format!("OKAY{:04x}{said}", said.len()).as_bytes()).await;
            }
        });
        (addr, asked)
    }

    fn asked(log: &std::sync::Mutex<Vec<String>>, command: &str) -> usize {
        log.lock().unwrap().iter().filter(|c| c.as_str() == command).count()
    }

    #[tokio::test]
    async fn another_apps_port_is_never_given_to_adb_and_doesnt_hide_what_went_wrong() {
        // Wireless debugging that forgot this PC, and above it two other apps.
        let adbd = listener(33000, STLS).await;
        let silent = listener(adbd + 1, b"").await;
        let http = listener(silent + 1, b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        let (server, log) = adb(String::new(), "failed to connect to").await;
        let found = find_at(server, &[LOCAL], adbd..=http, APK).await;
        assert_eq!(found, Err(Failure::NotPaired(adbd)));
        assert_eq!(
            asked(&log, &format!("host:connect:127.0.0.1:{adbd}")),
            2,
            "a refusal is checked once more"
        );
        for other in [silent, http] {
            assert_eq!(asked(&log, &format!("host:connect:127.0.0.1:{other}")), 0);
        }
        // adb that says it was refused isn't asked twice.
        let (server, log) = adb(String::new(), "failed to authenticate to").await;
        assert_eq!(find_at(server, &[LOCAL], adbd..=http, APK).await, Err(Failure::NotPaired(adbd)));
        assert_eq!(asked(&log, &format!("host:connect:127.0.0.1:{adbd}")), 1);
        // Only the others: the phone answers, and no Wireless debugging does.
        let found = find_at(server, &[LOCAL], silent..=http, APK).await;
        assert_eq!(found, Err(Failure::NotFound));
    }

    #[tokio::test]
    async fn adb_forgets_a_connection_to_something_that_isnt_wireless_debugging() {
        let silent = listener(34000, b"").await;
        let dead = format!("127.0.0.1:{silent}");
        let (server, log) = adb(format!("{dead} offline transport_id:2\n"), "already connected to").await;
        assert_eq!(find_at(server, &[LOCAL], silent..=silent, APK).await, Err(Failure::NotFound));
        assert_eq!(asked(&log, &format!("host:disconnect:{dead}")), 1);
        assert_eq!(asked(&log, &format!("host:connect:{dead}")), 0);

        // An online one is somebody's, and one at another address isn't this phone's.
        let others = format!("{dead} device transport_id:2\n192.168.1.40:37123 offline transport_id:3\n");
        let (server, log) = adb(others, "failed to connect to").await;
        let _ = find_at(server, &[LOCAL], silent..=silent, APK).await;
        assert!(!log.lock().unwrap().iter().any(|c| c.starts_with("host:disconnect:")));
    }

    #[tokio::test]
    async fn a_phone_that_went_offline_in_adb_isnt_taken_for_another_phone() {
        let adbd = listener(35000, STLS).await;
        let serial = format!("127.0.0.1:{adbd}");
        let (server, log) = adb(format!("{serial} offline transport_id:2\n"), "already connected to").await;
        let failed = try_port(server, SocketAddr::new(LOCAL, adbd), APK).await;
        assert_eq!(failed, Err(Failure::NotPaired(adbd)));
        assert!(asked(&log, &format!("host:disconnect:{serial}")) > 0, "adb starts afresh with it");
    }

    #[tokio::test]
    async fn a_connection_adb_already_has_to_the_phone_is_used() {
        assert!(at_any("192.168.1.40:37123", &[PHONE]));
        assert!(!at_any("192.168.1.41:37123", &[PHONE]));
        assert!(!at_any("adb-ABC._adb-tls-connect._tcp", &[PHONE]));
        let server = adb_reaching("192.168.1.40:37123").await;
        assert!(matches!(find(server, &[], APK).await, Err(Failure::Unreachable(_))));
    }

    #[test]
    fn of_several_failures_the_one_that_says_the_most_is_kept() {
        let unreachable = || Failure::Unreachable(String::new());
        assert_eq!(unreachable().or(Failure::NotFound), Failure::NotFound);
        assert_eq!(Failure::NotPaired(1).or(Failure::NotThisPhone(2)), Failure::NotPaired(1));
        assert_eq!(Failure::NotFound.or(Failure::NotPaired(1)), Failure::NotPaired(1));
        assert_eq!(Failure::NotPaired(1).or(Failure::NotPaired(2)), Failure::NotPaired(1));
    }

    #[test]
    fn the_phones_addresses_are_tried_ipv4_first_and_once_each() {
        let v6: IpAddr = "fd00::40".parse().unwrap();
        let mapped = IpAddr::V6(Ipv4Addr::new(192, 168, 1, 40).to_ipv6_mapped());
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(addresses(&[v6, mapped, PHONE, loopback]), vec![PHONE, v6]);
        assert!(addresses(&[]).is_empty());
    }
}
