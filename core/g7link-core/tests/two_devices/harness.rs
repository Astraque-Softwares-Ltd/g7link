// SPDX-License-Identifier: MPL-2.0
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use g7link_core::{
    DeviceInfo, DeviceKind, FeatureState, LinkState, Node, NodeConfig, NodeEvent, PairingEvent,
    PlainKeyProtector, PowerLevel,
};
use tempfile::TempDir;
use tokio::sync::broadcast::Receiver;

use crate::platform::RecordingPlatform;

pub(crate) const WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Default)]
pub(crate) struct ScreenSink {
    pub(crate) got: Mutex<Vec<String>>,
}

impl g7link_core::MirrorSink for ScreenSink {
    fn config(&self, config: g7link_core::MirrorConfig) {
        self.got.lock().unwrap().push(format!("config {}x{}", config.width, config.height));
    }
    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>) {
        self.got.lock().unwrap().push(format!(
            "{} {time_us} {}",
            if keyframe { "key" } else { "frame" },
            data.len()
        ));
    }
    fn ended(&self) {
        self.got.lock().unwrap().push("ended".into());
    }
    fn audio_config(&self, config: g7link_core::MirrorAudioConfig) {
        self.got.lock().unwrap().push(format!("sound {} Hz x{}", config.rate, config.channels));
    }
    fn audio(&self, time_us: u64, data: Vec<u8>) {
        self.got.lock().unwrap().push(format!("sound {time_us} {}", data.len()));
    }
    fn audio_ended(&self) {
        self.got.lock().unwrap().push("sound ended".into());
    }
}

#[derive(Debug, Default)]
pub(crate) struct TestWebcamSink {
    pub(crate) got: Mutex<Vec<String>>,
}

impl g7link_core::WebcamSink for TestWebcamSink {
    fn config(&self, config: g7link_core::WebcamConfig) {
        self.got
            .lock()
            .unwrap()
            .push(format!("config {} {}x{} @ {}", config.camera, config.width, config.height, config.fps));
    }
    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>) {
        self.got.lock().unwrap().push(format!(
            "{} {time_us} {}",
            if keyframe { "key" } else { "frame" },
            data.len()
        ));
    }
    fn ended(&self) {
        self.got.lock().unwrap().push("ended".into());
    }
}

#[derive(Debug, Default)]
pub(crate) struct TestMicSink {
    pub(crate) got: Mutex<Vec<String>>,
}

impl g7link_core::MicSink for TestMicSink {
    fn config(&self, config: g7link_core::MirrorAudioConfig) {
        self.got.lock().unwrap().push(format!("config {} Hz x{}", config.rate, config.channels));
    }
    fn audio(&self, _time_us: u64, data: Vec<u8>) {
        self.got.lock().unwrap().push(format!("audio {}", data.len()));
    }
    fn ended(&self) {
        self.got.lock().unwrap().push("ended".into());
    }
}

pub(crate) struct TestDevice {
    pub(crate) node: Node,
    pub(crate) events: Receiver<NodeEvent>,
    pub(crate) platform: Arc<RecordingPlatform>,
    pub(crate) dir: TempDir,
    pub(crate) name: &'static str,
}

pub(crate) fn info(name: &str, kind: DeviceKind) -> DeviceInfo {
    DeviceInfo {
        name: name.into(),
        kind,
        os: if kind == DeviceKind::Phone { "android" } else { "linux" }.into(),
        os_ver: "test".into(),
        model: None,
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    }
}

pub(crate) fn init_logging() {
    // Set RUST_LOG=g7link_core=debug to see what the nodes are doing.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
}

pub(crate) async fn start_in(dir: TempDir, name: &'static str, kind: DeviceKind) -> TestDevice {
    init_logging();
    let mut config = NodeConfig::new(dir.path(), info(name, kind), "0.0.1-test");
    config.private_clip_lifetime = Duration::from_millis(300);
    config.lan_discovery = false;
    config.away_mode = false;
    config.key_protector = Some(Arc::new(PlainKeyProtector));
    config.capabilities = vec!["media.control".into()];
    let platform = Arc::new(RecordingPlatform::default());
    let node = Node::start(config, platform.clone()).await.expect("node starts");
    let events = node.events();
    TestDevice { node, events, platform, dir, name }
}

pub(crate) async fn device(name: &'static str, kind: DeviceKind) -> TestDevice {
    start_in(tempfile::tempdir().unwrap(), name, kind).await
}

/// A device that offers more than the defaults.
pub(crate) async fn device_with(name: &'static str, kind: DeviceKind, offers: &[&str]) -> TestDevice {
    let dev = device(name, kind).await;
    let mut caps = vec!["media.control".to_owned()];
    caps.extend(offers.iter().map(|c| (*c).to_owned()));
    dev.node.update_power(PowerLevel::NotApplicable, caps).await;
    dev
}

/// Waits for the first event matching `pick`, failing the test on timeout.
pub(crate) async fn wait_for<T>(
    dev: &mut TestDevice,
    what: &str,
    mut pick: impl FnMut(&NodeEvent) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, dev.events.recv()).await {
            Ok(Ok(event)) => {
                if let Some(found) = pick(&event) {
                    return found;
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(e)) => panic!("{}: event stream ended while waiting for {what}: {e}", dev.name),
            Err(_) => panic!("{}: timed out waiting for {what}", dev.name),
        }
    }
}

pub(crate) async fn wait_online(dev: &mut TestDevice, peer: g7link_core::DeviceId) {
    wait_for(dev, "peer online", |e| match e {
        NodeEvent::LinkChanged { device, link: LinkState::Online { .. } } if *device == peer => Some(()),
        _ => None,
    })
    .await
}

pub(crate) async fn with_timeout<T>(what: &str, fut: impl Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, fut).await.unwrap_or_else(|_| panic!("timed out: {what}"))
}

/// Pairs `phone` with `pc` through the QR flow and waits until both are online.
pub(crate) async fn pair_qr(pc: &mut TestDevice, phone: &mut TestDevice) {
    let uri = pc.node.pairing_start_qr().await.unwrap();
    assert!(!uri.addrs.is_empty(), "pairing link should carry direct addresses");
    with_timeout("join", phone.node.pairing_join(&uri.to_uri())).await.expect("pairing succeeds");

    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    wait_for(pc, "paired", |e| match e {
        NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == phone_id => Some(()),
        _ => None,
    })
    .await;
    wait_online(phone, pc_id).await;
    wait_online(pc, phone_id).await;
}

/// Waits until `dev` has no session with `peer`.
pub(crate) async fn wait_offline(dev: &mut TestDevice, peer: g7link_core::DeviceId) {
    wait_for(dev, "peer offline", |e| match e {
        NodeEvent::LinkChanged { device, link }
            if *device == peer && !matches!(link, LinkState::Online { .. }) =>
        {
            Some(())
        }
        _ => None,
    })
    .await
}

/// Every event `dev` has had since it last looked.
pub(crate) fn drain(dev: &mut TestDevice) -> Vec<NodeEvent> {
    let mut events = Vec::new();
    loop {
        match dev.events.try_recv() {
            Ok(event) => events.push(event),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => return events,
        }
    }
}

/// Polls `check` until it gives a value: for what's stored without an event.
pub(crate) async fn poll_until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    with_timeout(what, async {
        loop {
            if let Some(found) = check() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
}

/// Waits for a capability matrix of `peer` whose `feature` is in a state
/// matching `want`.
pub(crate) async fn wait_feature(
    dev: &mut TestDevice,
    peer: g7link_core::DeviceId,
    feature: &str,
    want: impl Fn(&FeatureState) -> bool,
) -> FeatureState {
    wait_for(dev, feature, |e| match e {
        NodeEvent::Capabilities(m) if m.device == peer => m.state(feature).filter(|s| want(s)),
        _ => None,
    })
    .await
}

fn online(dev: &TestDevice) -> bool {
    dev.node.paired_devices().unwrap().iter().any(|d| matches!(d.link, LinkState::Online { .. }))
}

pub(crate) async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Disconnects the phone from the PC ("Stop reconnecting") until [`together`].
pub(crate) async fn apart(pc: &TestDevice, phone: &TestDevice) {
    phone.node.set_reconnect(pc.node.device_id(), false).unwrap();
    until("both offline", || !online(pc) && !online(phone)).await;
}

/// Connects the two again. Events aren't read, so a change sent on connect
/// is still there to wait for.
pub(crate) async fn together(pc: &TestDevice, phone: &TestDevice) {
    phone.node.set_reconnect(pc.node.device_id(), true).unwrap();
    until("both online", || online(pc) && online(phone)).await;
}
