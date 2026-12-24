// SPDX-License-Identifier: MPL-2.0
//! The figures about a phone's sound (docs/protocol/mirror.md §5.1): two real
//! nodes over localhost, a phone that sends sound and what the other side
//! learns about it.

use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use g7link_core::{
    DeviceId, DeviceInfo, DeviceKind, LinkState, MIRROR_CAPTURE, MIRROR_LISTEN, MIRROR_PCM, MIRROR_SOUND,
    MIRROR_VIEW, MirrorAudioConfig, MirrorConfig, MirrorSend, MirrorSink, MirrorSoundStats, MirrorStream,
    Node, NodeConfig, NodeEvent, PacketKind, PairingEvent, PlainKeyProtector, Platform, PowerLevel,
    SOUND_VIA_HELPER_APPS, SoundCaptureFigures,
};
use g7link_protocol::messages::mirror::MAX_SOUND_PACKET;
use tempfile::TempDir;
use tokio::sync::broadcast::{Receiver, error::RecvError};

const WAIT: Duration = Duration::from_secs(20);
const PACKET: usize = 1_920;

/// Counts the sound that arrives.
#[derive(Default)]
struct Speaker {
    bytes: AtomicUsize,
    ended: AtomicBool,
}

impl MirrorSink for Speaker {
    fn config(&self, _config: MirrorConfig) {}
    fn packet(&self, _keyframe: bool, _time_us: u64, _data: Vec<u8>) {}
    fn ended(&self) {}
    fn audio(&self, _time_us: u64, data: Vec<u8>) {
        self.bytes.fetch_add(data.len(), Ordering::SeqCst);
    }
    fn audio_ended(&self) {
        self.ended.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Speakers(Mutex<Arc<Speaker>>);

impl Platform for Speakers {
    fn mirror_sink(&self, _peer: &DeviceId, _session: u32) -> Option<Arc<dyn MirrorSink>> {
        Some(self.0.lock().unwrap().clone())
    }
}

struct Device {
    node: Node,
    events: Receiver<NodeEvent>,
    speakers: Arc<Speakers>,
    _dir: TempDir,
}

impl Device {
    fn speaker(&self) -> Arc<Speaker> {
        self.speakers.0.lock().unwrap().clone()
    }

    async fn wait_for(&mut self, what: &str, mut pick: impl FnMut(&NodeEvent) -> bool) {
        let found = async {
            loop {
                match self.events.recv().await {
                    Ok(event) => {
                        if pick(&event) {
                            return;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => panic!("the events ended while waiting for {what}"),
                }
            }
        };
        timed(what, found).await;
    }
}

async fn start(name: &str, kind: DeviceKind, offers: &[&str]) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let info = DeviceInfo {
        name: name.into(),
        kind,
        os: "test".into(),
        os_ver: "test".into(),
        model: None,
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    };
    let mut config = NodeConfig::new(dir.path(), info, "0.0.1-test");
    config.lan_discovery = false;
    config.away_mode = false;
    config.key_protector = Some(Arc::new(PlainKeyProtector));
    let speakers = Arc::new(Speakers::default());
    let node = Node::start(config, speakers.clone()).await.expect("node starts");
    node.update_power(PowerLevel::NotApplicable, offers.iter().map(|c| (*c).to_owned()).collect()).await;
    let events = node.events();
    Device { node, events, speakers, _dir: dir }
}

async fn timed<T>(what: &str, fut: impl Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, fut).await.unwrap_or_else(|_| panic!("timed out: {what}"))
}

/// Looks every few milliseconds until `check` finds something.
async fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    timed(what, async {
        loop {
            if let Some(found) = check() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
}

async fn wait_online(device: &mut Device, peer: DeviceId) {
    device
        .wait_for(
            "the other online",
            |e| matches!(e, NodeEvent::LinkChanged { device, link: LinkState::Online { .. } } if *device == peer),
        )
        .await;
}

/// A device that plays a phone's sound, and that phone, paired and connected.
async fn listener_and_phone(listener: DeviceKind) -> (Device, Device) {
    let mut listener = start("Listener", listener, &[MIRROR_VIEW, MIRROR_LISTEN]).await;
    let mut phone = start("Pixel", DeviceKind::Phone, &[MIRROR_CAPTURE, MIRROR_SOUND]).await;
    let uri = listener.node.pairing_start_qr().await.unwrap();
    timed("pairing", phone.node.pairing_join(&uri.to_uri())).await.expect("paired");
    let (listener_id, phone_id) = (listener.node.device_id(), phone.node.device_id());
    listener
        .wait_for(
            "the pairing",
            |e| matches!(e, NodeEvent::Pairing(PairingEvent::Paired(d)) if d.id == phone_id),
        )
        .await;
    wait_online(&mut phone, listener_id).await;
    wait_online(&mut listener, phone_id).await;
    (listener, phone)
}

/// Opens the phone's sound stream and says its format.
async fn open_sound(phone: &Device, listener: DeviceId) -> Arc<MirrorStream> {
    let sound = Arc::new(timed("open", phone.node.mirror_open_audio(listener)).await.unwrap());
    let format = MirrorAudioConfig { codec: MIRROR_PCM.into(), rate: 48_000, channels: 2 };
    let sender = sound.clone();
    let sent = tokio::task::spawn_blocking(move || sender.send(PacketKind::Config, 0, format.to_cbor()));
    assert_eq!(sent.await.unwrap(), MirrorSend::Queued);
    sound
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pc_learns_how_its_phones_sound_was_sent() {
    let (pc, phone) = listener_and_phone(DeviceKind::Desktop).await;
    let (pc_id, phone_id) = (pc.node.device_id(), phone.node.device_id());
    assert_eq!(pc.node.sound_source_figures(phone_id), None);
    let sound = open_sound(&phone, pc_id).await;

    // As fast as it goes, until the queue had no room a few times.
    let sender = sound.clone();
    let (sent, refused) = tokio::task::spawn_blocking(move || {
        let (mut sent, mut refused) = (0, 0);
        while refused < 5 {
            match sender.send(PacketKind::Frame, 0, vec![1; PACKET]) {
                MirrorSend::Queued => sent += 1,
                MirrorSend::Dropped => refused += 1,
                other => panic!("{other:?}"),
            }
        }
        (sent, refused)
    })
    .await
    .unwrap();
    let captured = SoundCaptureFigures {
        via: SOUND_VIA_HELPER_APPS,
        packets: 500,
        read_gaps: 2,
        read_gap_max_ms: 45,
        peak: 32_767,
        full_scale: 9,
    };
    sound.sound_figures(captured);

    // While it streams.
    let stats = until("figures", || pc.node.sound_source_figures(phone_id)).await;
    let expected = MirrorSoundStats {
        via: SOUND_VIA_HELPER_APPS,
        packets: 500,
        read_gaps: 2,
        read_gap_max_ms: 45,
        peak: 32_767,
        full_scale: 9,
        dropped: refused,
        ..stats
    };
    assert_eq!(stats, expected);
    assert!(!stats.last && stats.secs >= 4, "{stats:?}");
    assert_eq!(stats.queue_max, 24, "it was full");
    assert!(stats.cwnd_min > 0 && !stats.relay, "{stats:?}");

    // Once more when it ends, with the newest.
    sound.sound_figures(SoundCaptureFigures { packets: 777, ..captured });
    sound.close();
    let last =
        until("the last ones", || pc.node.sound_source_figures(phone_id).filter(|stats| stats.last)).await;
    assert_eq!((last.packets, last.dropped), (777, refused));
    let speaker = pc.speaker();
    until("all of the sound", || speaker.ended.load(Ordering::SeqCst).then_some(())).await;
    assert_eq!(speaker.bytes.load(Ordering::SeqCst), sent * PACKET);

    // Unpaired, nothing of it stays.
    timed("unpair", pc.node.unpair(phone_id)).await.unwrap();
    until("nothing kept", || pc.node.sound_source_figures(phone_id).is_none().then_some(())).await;
}

/// A tablet offers no `mirror.sound.stats`, like a PC from before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_doesnt_take_figures_gets_only_the_sound() {
    let (tablet, phone) = listener_and_phone(DeviceKind::Tablet).await;
    let (tablet_id, phone_id) = (tablet.node.device_id(), phone.node.device_id());
    let sound = open_sound(&phone, tablet_id).await;
    for _ in 0..10 {
        assert_eq!(sound.send(PacketKind::Frame, 0, vec![1; PACKET]), MirrorSend::Queued);
    }
    sound.sound_figures(SoundCaptureFigures { packets: 10, ..SoundCaptureFigures::default() });
    let speaker = tablet.speaker();
    until("the sound", || (speaker.bytes.load(Ordering::SeqCst) == 10 * PACKET).then_some(())).await;
    sound.close();
    until("its end", || speaker.ended.load(Ordering::SeqCst).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(tablet.node.sound_source_figures(phone_id), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_sound_packet_ends_the_sound() {
    let (pc, phone) = listener_and_phone(DeviceKind::Desktop).await;
    let sound = open_sound(&phone, pc.node.device_id()).await;
    assert_eq!(sound.send(PacketKind::Frame, 0, vec![1; MAX_SOUND_PACKET]), MirrorSend::Queued);
    let speaker = pc.speaker();
    until("the largest one", || (speaker.bytes.load(Ordering::SeqCst) == MAX_SOUND_PACKET).then_some(()))
        .await;
    assert!(!speaker.ended.load(Ordering::SeqCst));
    assert_eq!(sound.send(PacketKind::Frame, 0, vec![1; MAX_SOUND_PACKET + 1]), MirrorSend::Queued);
    until("the end", || speaker.ended.load(Ordering::SeqCst).then_some(())).await;
    assert_eq!(speaker.bytes.load(Ordering::SeqCst), MAX_SOUND_PACKET, "nothing of it was played");
    // The phone sees that no one listens anymore.
    until("the phone's side closed", || sound.is_closed().then_some(())).await;
}
