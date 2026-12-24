// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::mirror::tests::ms;

#[test]
fn video_is_held_only_once_it_is_too_far_ahead() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    pacer.written(t, 100);
    assert!(!pacer.hold(t + ms(900)), "nothing's known before the first report");
    assert_eq!(pacer.reported(t + ms(100), 1), None);
    assert_eq!(pacer.round_trip(), ms(100));

    // A keyframe's worth: enough to keep the link busy.
    pacer.written(t + ms(1000), 100_000);
    assert!(!pacer.hold(t + ms(1000 + 100 + 250)), "a round trip plus what's allowed");
    assert_eq!(pacer.next_check(), Some(t + ms(1000 + 100 + 250)));
    assert!(pacer.hold(t + ms(1000 + 100 + 251)));
    assert_eq!(pacer.next_check(), None, "a report ends this wait");
}

#[test]
fn one_late_report_on_a_quiet_stream_does_not_hold() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    pacer.written(t, 100);
    pacer.reported(t + ms(20), 1);
    // A small frame whose report is a second late: the phone's radio dozed.
    pacer.written(t + ms(1000), 3_000);
    assert!(!pacer.hold(t + ms(2000)), "late, but nothing that fills the link");
    assert_eq!(pacer.next_check(), None, "and nothing to wake up for: a write or a report will");
    // More of it, past a quarter of a second of 1 Mbit/s and 32 KiB: busy and late.
    pacer.rate = 1_000_000;
    pacer.written(t + ms(2000), 40_000);
    assert!(pacer.hold(t + ms(2001)), "a busy late stream holds");
}

#[test]
fn a_busy_stream_needs_a_quarter_second_of_its_rate_on_its_way() {
    let t = Instant::now();
    let mut pacer = Pacer { rate: 8_000_000, ..Pacer::default() };
    pacer.written(t, 100);
    pacer.reported(t + ms(20), 1);
    // 8 Mbit/s: a quarter of a second is 250 kB.
    pacer.written(t + ms(100), 200_000);
    assert!(!pacer.hold(t + ms(1000)), "under a quarter of a second of the stream");
    pacer.written(t + ms(1000), 60_000);
    assert!(pacer.hold(t + ms(1001)));
}

#[test]
fn holds_and_report_trips_are_counted_for_the_stats() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    for i in 0..100u64 {
        pacer.written(t + ms(i * 10), 100);
        pacer.reported(t + ms(i * 10 + 5 + i), 1);
    }
    pacer.written(t + ms(2000), 100_000);
    assert!(pacer.hold(t + ms(2400)));
    pacer.reported(t + ms(2600), 1);
    let stats = pacer.stats.lock().unwrap().take(t + ms(3000));
    assert_eq!(stats.holds, 1);
    assert_eq!(stats.held, ms(200), "from when the hold started to its last report");
    assert_eq!(stats.shortest_trip, Some(ms(5)));
    assert_eq!(stats.p95_trip, Some(ms(100)), "of 101 trips: 5..=104 ms, and the held one's 600");
    let again = pacer.stats.lock().unwrap().take(t + ms(3000));
    assert_eq!(again, MirrorStats::default(), "taken: they start again");

    // A hold under way counts up to the moment the stats are taken.
    pacer.written(t + ms(4000), 100_000);
    assert!(pacer.hold(t + ms(4500)));
    let during = pacer.stats.lock().unwrap().take(t + ms(4700));
    assert_eq!((during.holds, during.held), (1, ms(200)));
    pacer.reported(t + ms(4800), 1);
    assert_eq!(pacer.stats.lock().unwrap().take(t + ms(5000)).held, ms(100), "the rest of it");
}

#[test]
fn a_wait_lasts_until_everything_arrived_and_measures_the_link() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    pacer.written(t, 100);
    pacer.reported(t + ms(100), 1);

    // Two 50 kB packets, on a link that takes 1.3 s over them and 100 ms back.
    pacer.written(t + ms(1000), 50_000);
    pacer.written(t + ms(1001), 50_000);
    assert!(pacer.hold(t + ms(1400)));
    assert_eq!(pacer.reported(t + ms(1600), 1), None);
    assert!(pacer.hold(t + ms(1700)), "half of it hasn't arrived");
    let rate = pacer.reported(t + ms(2400), 1).expect("measured");
    assert_eq!(rate, 100_000 * 8 * 1000 / 1300);
    assert_eq!(pacer.measured_bytes, 100_000, "and over how much");
    assert!(!pacer.hold(t + ms(2400)));
    assert_eq!(pacer.round_trip(), ms(100), "still the shortest seen");
}

#[test]
fn a_slower_path_replaces_the_round_trip_it_remembers() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    pacer.written(t, 100);
    pacer.reported(t + ms(5), 1);
    assert_eq!(pacer.round_trip(), ms(5));
    // Wi-Fi went away: everything takes 300 ms now, through a relay.
    let later = t + TRIP_MEMORY + ms(100);
    pacer.written(later, 100);
    pacer.reported(later + ms(300), 1);
    assert_eq!(pacer.round_trip(), ms(300));
}

#[test]
fn a_queued_keyframe_replaces_what_is_ahead_of_it() {
    let kinds = |kinds: &[PacketKind]| -> Vec<PacketKind> {
        let mut batch: Vec<_> = kinds.iter().map(|k| (*k, 0, Vec::new())).collect();
        skip_to_keyframe(&mut batch);
        batch.into_iter().map(|p| p.0).collect()
    };
    use PacketKind::{Config, Frame, Keyframe};
    assert_eq!(kinds(&[Frame, Frame]), [Frame, Frame], "nothing replaces these");
    assert_eq!(kinds(&[Frame, Keyframe, Frame]), [Keyframe, Frame]);
    assert_eq!(kinds(&[Keyframe, Frame, Keyframe]), [Keyframe], "the last one does");
    assert_eq!(kinds(&[Frame, Config, Frame, Keyframe]), [Config, Keyframe], "format changes stay");
}

#[test]
fn what_waited_through_a_long_hold_is_dropped_for_a_keyframe() {
    let left = |kinds: &[PacketKind]| -> (Vec<PacketKind>, bool) {
        let mut waiting: Vec<_> = kinds.iter().map(|k| (*k, 0, Vec::new())).collect();
        let dropped = drop_stale(&mut waiting);
        (waiting.into_iter().map(|p| p.0).collect(), dropped)
    };
    use PacketKind::{Config, Frame, Keyframe};
    assert_eq!(left(&[Frame, Frame, Frame]), (vec![], true), "old frames go, a keyframe must follow");
    assert_eq!(left(&[Frame, Config, Frame]), (vec![Config], true), "format changes stay");
    assert_eq!(left(&[Frame, Keyframe, Frame]), (vec![Keyframe, Frame], false), "a fresh start");
    assert_eq!(left(&[]), (vec![], false));
    assert_eq!(left(&[Config]), (vec![Config], false), "nothing dropped, nothing to ask for");
}

#[test]
fn reports_of_more_than_was_sent_are_ignored() {
    let t = Instant::now();
    let mut pacer = Pacer::default();
    pacer.written(t, 100);
    assert_eq!(pacer.reported(t + ms(10), 50), None);
    assert_eq!((pacer.in_flight.len(), pacer.in_flight_bytes), (0, 0));
    assert!(!pacer.hold(t + ms(5000)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_queue_drops_frames_until_a_keyframe() {
    let (queue, mut packets) = mpsc::channel(2);
    let stream = MirrorStream {
        queue,
        closed: Arc::default(),
        stop: Arc::default(),
        resyncing: Arc::default(),
        audio: false,
        link_rate: Arc::default(),
        link_bytes: Arc::default(),
        rate: Arc::default(),
        holding: Arc::default(),
        pace: Arc::default(),
        sound: None,
    };
    let send = |kind| tokio::task::block_in_place(|| stream.send(kind, 0, vec![1]));
    assert_eq!(send(PacketKind::Keyframe), MirrorSend::Queued);
    assert_eq!(send(PacketKind::Frame), MirrorSend::Queued);
    assert_eq!(send(PacketKind::Frame), MirrorSend::NeedKeyframe, "full");
    assert!(stream.is_backed_up(), "nothing made now would go out");
    packets.recv().await;
    assert!(!stream.is_backed_up());
    // Room again, but the decoder needs a fresh start first.
    assert_eq!(send(PacketKind::Frame), MirrorSend::NeedKeyframe);
    assert_eq!(send(PacketKind::Keyframe), MirrorSend::Queued);
    packets.recv().await;
    assert_eq!(send(PacketKind::Frame), MirrorSend::Queued);
    drop(packets);
    assert_eq!(send(PacketKind::Keyframe), MirrorSend::Closed);
}

#[tokio::test(flavor = "multi_thread")]
async fn sound_drops_only_what_doesnt_fit() {
    let (queue, mut packets) = mpsc::channel(1);
    let stream = MirrorStream {
        queue,
        closed: Arc::default(),
        stop: Arc::default(),
        resyncing: Arc::default(),
        audio: true,
        link_rate: Arc::default(),
        link_bytes: Arc::default(),
        rate: Arc::default(),
        holding: Arc::default(),
        pace: Arc::default(),
        sound: None,
    };
    let send = |kind| tokio::task::block_in_place(|| stream.send(kind, 0, vec![1]));
    assert_eq!(send(PacketKind::Frame), MirrorSend::Queued);
    assert_eq!(send(PacketKind::Frame), MirrorSend::Dropped, "full");
    packets.recv().await;
    // No keyframe to wait for: the next one goes.
    assert_eq!(send(PacketKind::Frame), MirrorSend::Queued);
}

#[tokio::test(flavor = "multi_thread")]
async fn config_packet_wait_does_not_block_resyncing_lock() {
    let (queue, mut packets) = mpsc::channel(1);
    let stream = Arc::new(MirrorStream {
        queue,
        closed: Arc::default(),
        stop: Arc::default(),
        resyncing: Arc::default(),
        audio: false,
        link_rate: Arc::default(),
        link_bytes: Arc::default(),
        rate: Arc::default(),
        holding: Arc::default(),
        pace: Arc::default(),
        sound: None,
    });
    // Fill the 1-slot queue.
    let s1 = stream.clone();
    assert_eq!(
        tokio::task::spawn_blocking(move || s1.send(PacketKind::Keyframe, 0, vec![1])).await.unwrap(),
        MirrorSend::Queued
    );
    // Start a blocking Config send on a background thread while the queue is full.
    let s2 = stream.clone();
    let config_send = tokio::task::spawn_blocking(move || s2.send(PacketKind::Config, 0, vec![2]));
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    // Another caller must still be able to lock `resyncing` and return immediately.
    let s3 = stream.clone();
    let frame_res = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        tokio::task::spawn_blocking(move || s3.send(PacketKind::Frame, 0, vec![3])),
    )
    .await
    .expect("Frame send must not block on resyncing lock")
    .unwrap();
    assert_eq!(frame_res, MirrorSend::NeedKeyframe);
    // Drain the queue so the Config send finishes.
    packets.recv().await;
    assert_eq!(config_send.await.unwrap(), MirrorSend::Queued);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phones_sound_counts_what_waits_and_what_is_refused() {
    let figures = crate::SoundCaptureFigures { via: 2, packets: 500, peak: 32_768, ..Default::default() };
    let counts = Arc::<SoundCounts>::default();
    let (queue, mut packets) = mpsc::channel(3);
    let mut stream = MirrorStream {
        queue,
        closed: Arc::default(),
        stop: Arc::default(),
        resyncing: Arc::default(),
        audio: true,
        link_rate: Arc::default(),
        link_bytes: Arc::default(),
        rate: Arc::default(),
        holding: Arc::default(),
        pace: Arc::default(),
        sound: Some(counts.clone()),
    };
    stream.send(PacketKind::Frame, 0, vec![1]);
    stream.send(PacketKind::Frame, 0, vec![1]);
    assert_eq!((counts.figures().queue_max, counts.figures().dropped), (2, 0));
    packets.recv().await;
    packets.recv().await;
    stream.send(PacketKind::Frame, 0, vec![1]);
    assert_eq!(counts.figures().queue_max, 2, "the most there were");
    for _ in 0..6 {
        stream.send(PacketKind::Frame, 0, vec![1]);
    }
    stream.sound_figures(figures);
    let counted = counts.figures();
    assert_eq!((counted.queue_max, counted.dropped), (3, 4));
    assert_eq!((counted.via, counted.packets, counted.peak), (2, 500, 32_768));

    // The same calls on a stream that isn't a phone's sound.
    stream.sound = None;
    stream.sound_figures(figures);
    assert_eq!(stream.send(PacketKind::Frame, 0, vec![1]), MirrorSend::Dropped);
    assert_eq!(counts.figures(), counted);
}
