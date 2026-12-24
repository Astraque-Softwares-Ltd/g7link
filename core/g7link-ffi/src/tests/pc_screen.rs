// SPDX-License-Identifier: MPL-2.0

use g7link_core::NodeEvent;

use super::*;
use crate::mirror_records::pc_mirror_start;
use crate::platform_adapter::FfiMirrorSink;

#[test]
fn pc_audio_frame_event_and_remote_storage_entry() {
    let id = DeviceId([7u8; 32]);
    let ev = Event::from_node(NodeEvent::PcAudioFrame {
        device: id,
        sample_rate: 48_000,
        channels: 2,
        seq: u16::MAX,
        ts_ms: 4_000_000_000,
        pcm: vec![1, 2, 3, 4],
    });
    assert_eq!(
        ev,
        Some(Event::PcAudioFrame {
            device: id.to_string(),
            sample_rate: 48_000,
            channels: 2,
            seq: u16::MAX,
            ts_ms: 4_000_000_000,
            pcm: vec![1, 2, 3, 4],
        })
    );
    let entry = RemoteStorageEntry {
        name: "photo.jpg".into(),
        path: "DCIM/photo.jpg".into(),
        kind: "file".into(),
        size: 4096,
        modified: 1_700_000_000,
    };
    assert_eq!(entry.kind, "file");
}

/// Keeps what a sink hands the app.
#[derive(Debug, Default)]
struct Heard(std::sync::Mutex<Vec<Event>>);

impl EventListener for Heard {
    fn on_event(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

#[test]
fn pc_screen_packets_are_numbered_from_each_config() {
    use g7link_core::MirrorSink;
    let heard = Arc::new(Heard::default());
    let clocks = Arc::new(PcMirrorClocks::default());
    let sink = FfiMirrorSink::new("pc".into(), heard.clone(), clocks);
    let config = |width| core::MirrorConfig { codec: "h264".into(), width, height: 768, session: 0 };
    sink.config(config(1366));
    sink.packet(true, 10, vec![1]);
    sink.packet(false, 20, vec![2]);
    sink.packet(false, 30, vec![3]);
    // A new format restarts the count; a keyframe follows it.
    sink.config(config(1280));
    sink.packet(true, 40, vec![4]);
    sink.packet(false, 50, vec![5]);
    let numbered: Vec<(u64, bool, u64)> = heard
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            Event::PcMirrorFrame { seq, keyframe, time_us, .. } => Some((*seq, *keyframe, *time_us)),
            _ => None,
        })
        .collect();
    assert_eq!(numbered, [(0, true, 10), (1, false, 20), (2, false, 30), (0, true, 40), (1, false, 50)]);
    let configs =
        heard.0.lock().unwrap().iter().filter(|e| matches!(e, Event::PcMirrorConfig { .. })).count();
    assert_eq!(configs, 2);
}

#[test]
fn a_pcs_clock_is_known_once_timed_and_forgotten_by_a_new_stream() {
    use g7link_core::MirrorSink;
    let clocks = Arc::new(PcMirrorClocks::default());
    let heard: Arc<dyn EventListener> = Arc::new(Heard::default());
    let sink = FfiMirrorSink::new("pc".into(), heard.clone(), clocks.clone());
    assert_eq!(clocks.get("pc"), None, "not until the first answer");
    sink.clock(-1_234_567, 3_500);
    assert_eq!(clocks.get("pc"), Some(PcMirrorClock { offset_us: -1_234_567, rtt_us: 3_500 }));
    assert_eq!(clocks.get("other"), None);
    sink.clock(-1_234_000, 2_000);
    assert_eq!(clocks.get("pc").map(|c| c.rtt_us), Some(2_000), "the newest estimate");
    // The PC may have restarted since: its clock is timed again.
    let _next = FfiMirrorSink::new("pc".into(), heard, clocks.clone());
    assert_eq!(clocks.get("pc"), None);
}

#[test]
fn a_pcs_answer_to_see_its_screen_is_a_result_not_an_error() {
    assert_eq!(pc_mirror_start(Ok(())).unwrap(), PcMirrorStart::Started);
    assert_eq!(pc_mirror_start(Err(core::Error::Denied)).unwrap(), PcMirrorStart::Denied);
    assert_eq!(pc_mirror_start(Err(core::Error::Declined)).unwrap(), PcMirrorStart::Denied);
    assert_eq!(pc_mirror_start(Err(core::Error::Unsupported)).unwrap(), PcMirrorStart::Unsupported);
    assert!(pc_mirror_start(Err(core::Error::Offline)).is_err(), "offline stays an error");
    assert!(pc_mirror_start(Err(core::Error::Timeout)).is_err());
    assert!(pc_mirror_start(Err(core::Error::Network("reset".into()))).is_err());
}

#[test]
fn a_pcs_notices_about_its_screen_reach_the_app() {
    let pc = core::DeviceId([7; 32]);
    let notice = |session, code: &str| {
        Event::from_node(NodeEvent::MirrorNotice { device: pc, session, code: code.into() })
    };
    assert_eq!(
        notice(0, "prompt"),
        Some(Event::PcMirrorNotice { id: pc.to_string(), notice: PcMirrorNoticeKind::Prompt })
    );
    assert_eq!(
        notice(0, "no_window"),
        Some(Event::PcMirrorNotice { id: pc.to_string(), notice: PcMirrorNoticeKind::NoWindow })
    );
    assert_eq!(notice(0, core::MIRROR_NOTICE_LOCKED), None, "a phone's notice, for PCs");
    assert_eq!(notice(0, "something_new"), None, "codes this build doesn't know");
    assert_eq!(notice(2, "prompt"), None, "only about the PC's screen");
}
