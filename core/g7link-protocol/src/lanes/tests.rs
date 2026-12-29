// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::{
    Envelope, MAX_FRAME_LEN,
    messages::{
        AgentAsk, AgentLeftOut, AgentQuestion, AgentThread, ContactNumber, PhotoThumb, agent_export,
        agent_image, input, media_art, media_sound, media_watch, mic, mirror, storage, webcam,
    },
};

/// Every `pub const … : &str` in the `types` module, read from the source,
/// so a type added without a lane fails here.
fn every_type() -> Vec<String> {
    let source = include_str!("../messages.rs");
    let start = source.find("\npub mod types {").expect("the types module");
    let end = start + source[start..].find("\n}\n").expect("its end");
    let types: Vec<String> = source[start..end]
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub const "))
        .map(|rest| {
            let value = rest.split('"').nth(1).expect("a string value");
            value.to_owned()
        })
        .collect();
    assert!(types.len() > 100, "found only {} types", types.len());
    types
}

#[test]
fn every_type_has_exactly_one_lane() {
    let types = every_type();
    let mut seen = std::collections::HashSet::new();
    for t in &types {
        assert!(seen.insert(t.as_str()), "{t} is defined twice");
        assert!(lane_of(t).is_some(), "{t} has no lane");
    }
    // Types defined beside their streams also have one.
    for t in [files::OFFER, files::ACCEPT, files::DONE, files::RESUME, files::CANCEL, clip::IMAGE] {
        assert!(lane_of(t).is_some(), "{t}");
    }
    assert_eq!(lane_of("remote.input"), None);
    assert_eq!(lane_of("audio.pcm"), None);
    assert_eq!(lane_of(""), None);
}

#[test]
fn lanes_follow_the_spec_table() {
    use types::*;
    let control = [
        HELLO,
        HELLO_UPDATE,
        PING,
        PONG,
        DEVICE_BATTERY,
        DEVICE_INFO,
        DEVICE_UPDATE,
        DEVICE_RING,
        DEVICE_RING_STOPPED,
        DEVICE_REACH,
        LINK_REPORT,
        LINK_BYE,
        PAIR_REVOKE,
        BLE_KEY,
        BLE_USE,
    ];
    for t in control {
        assert_eq!(lane_of(t), Some(Lane::Control), "{t}");
    }
    for t in [OK, ERROR, PART] {
        assert_eq!(lane_of(t), Some(Lane::Reply), "{t}");
    }
    assert_eq!(lane_of(STREAM), Some(Lane::Header));
    assert_eq!(lane_of(PAIR_REQUEST), Some(Lane::Pairing));
    assert_eq!(lane_of(BLE_OTP), Some(Lane::Bluetooth));
    let lanes = [
        (MEDIA_COMMAND, svc::MEDIA),
        (MEDIA_WATCH, svc::MEDIA),
        (MEDIA_BT, svc::MEDIA),
        (CALL_ACTION, svc::CALL),
        (CALL_LOG_CHANGED, svc::CALL),
        (INPUT_EVENT, svc::INPUT),
        (INPUT_TEXT_STATE, svc::INPUT),
        (TOGGLES_SET, svc::TOGGLES),
        (TOGGLES_STATE, svc::TOGGLES),
        (DECK_AUDIO_SET, svc::DECK),
        (PC_WAKE_INFO, svc::PC),
        (TASK_NOTIFY, svc::TASK),
        (MIRROR_STOP, svc::MIRROR),
        (MIRROR_CLOCK, svc::MIRROR),
        (MIRROR_SOUND_STATS, svc::MIRROR),
        (WEBCAM_KEYFRAME, svc::WEBCAM),
        (CAMERA_CAPTURE_CANCEL, svc::CAMERA),
        (AGENT_SESSION_ITEM, svc::AGENT),
        (AGENT_DRAFT, svc::AGENT),
        (AGENT_TURN, svc::AGENT),
        (AGENT_CUT, svc::AGENT),
        (AGENT_IMPORT_PROGRESS, svc::AGENT),
        (AGENT_PRESENCE, svc::AGENT),
        (AGENT_GIT, svc::AGENT),
        (AGENT_GIT_PROGRESS, svc::AGENT),
        (AGENT_HANDOFF, svc::AGENT),
        (AGENT_BESIDE, svc::AGENT),
        (AGENT_SCRIPT, svc::AGENT),
    ];
    for (t, service) in lanes {
        assert_eq!(lane_of(t), Some(Lane::Service(service)), "{t}");
    }
    assert_eq!(lane_of(INPUT_CHECK), Some(Lane::Rpc { svc: svc::INPUT, op: "check" }));
    assert_eq!(lane_of(PC_WAKE_RELAY), Some(Lane::Rpc { svc: svc::PC, op: "wake.relay" }));
    assert_eq!(lane_of(AGENT_SESSION_READ), Some(Lane::Rpc { svc: svc::AGENT, op: "session.read" }));
    assert_eq!(lane_of(AGENT_IMPORT), Some(Lane::Rpc { svc: svc::AGENT, op: "import" }));
    assert_eq!(lane_of(AGENT_FOUND_PREVIEW), Some(Lane::Rpc { svc: svc::AGENT, op: "found.preview" }));
    assert_eq!(lane_of(AGENT_REWIND_APPLY), Some(Lane::Rpc { svc: svc::AGENT, op: "rewind.apply" }));
    assert_eq!(lane_of(AGENT_VIEWING), Some(Lane::Rpc { svc: svc::AGENT, op: "viewing" }));
    assert_eq!(lane_of(AGENT_GIT_JOB), Some(Lane::Rpc { svc: svc::AGENT, op: "git.job" }));
    assert_eq!(lane_of(AGENT_WRITE), Some(Lane::Rpc { svc: svc::AGENT, op: "write" }));
    assert_eq!(lane_of(AGENT_SESSION_REPLY), Some(Lane::Rpc { svc: svc::AGENT, op: "session.reply" }));
    assert_eq!(lane_of(AGENT_SESSION_MOVE), Some(Lane::Rpc { svc: svc::AGENT, op: "session.move" }));
    assert_eq!(lane_of(AGENT_HANDOFF_OPEN), Some(Lane::Rpc { svc: svc::AGENT, op: "handoff.open" }));
    assert_eq!(lane_of(AGENT_IMAGE), Some(Lane::Stream { svc: svc::AGENT, op: agent_image::OP_UPLOAD }));
    assert_eq!(lane_of(AGENT_IMAGE_THUMB), Some(Lane::Stream { svc: svc::AGENT, op: agent_image::OP_THUMB }));
    assert_eq!(lane_of(AGENT_EXPORT), Some(Lane::Stream { svc: svc::AGENT, op: agent_export::OP }));
    assert_eq!(lane_of(MEDIA_FILE), Some(Lane::Stream { svc: svc::MEDIA, op: media_watch::OP_FILE }));
    assert_eq!(lane_of(MEDIA_ART_META), Some(Lane::Stream { svc: svc::MEDIA, op: media_art::OP }));
    assert_eq!(lane_of(STORAGE_READ), Some(Lane::Stream { svc: svc::STORAGE, op: storage::OP_READ }));
    assert_eq!(lane_of(STORAGE_WRITE_DONE), Some(Lane::Stream { svc: svc::STORAGE, op: storage::OP_WRITE }));
}

#[test]
fn every_rpc_is_named_after_its_header() {
    let mut seen = std::collections::HashSet::new();
    for op in RPCS {
        assert_eq!(op.t, format!("{}.{}", op.svc, op.op), "{op:?}");
        assert!(SERVICES.contains(&op.svc), "{op:?}");
        assert!(seen.insert((op.svc, op.op)), "{op:?} twice");
        assert_eq!(rpc_of(op.t), Some(*op));
        assert_eq!(rpc_by_header(op.svc, op.op), Some(*op));
        assert_ne!(op.op, OP_LANE);
    }
    assert_eq!(RPCS.len(), 92);
    let paged: Vec<&str> = RPCS.iter().filter(|op| op.paged).map(|op| op.t).collect();
    assert_eq!(
        paged,
        [
            types::CALL_LOG,
            types::CONTACTS_LIST,
            types::SMS_THREADS,
            types::SMS_MESSAGES,
            types::PHOTOS_ALBUMS,
            types::PHOTOS_LIST,
            types::PHOTOS_THUMBS,
            types::STORAGE_LIST,
            types::MIRROR_APPS,
            types::AGENT_THREADS,
            types::AGENT_READ,
            types::AGENT_SESSIONS,
            types::AGENT_SESSION_READ,
            types::AGENT_FILES,
            types::AGENT_COMMANDS,
            types::AGENT_TURNS,
            types::AGENT_DIFF_FILES,
            types::AGENT_DIFF_PATCH,
            types::AGENT_SEARCH,
            types::AGENT_MARK,
            types::AGENT_FOUND,
            types::AGENT_FOUND_PREVIEW,
            types::AGENT_GIT_STATUS,
            types::AGENT_GIT_PATCH,
            types::AGENT_GIT_REVIEW,
            types::AGENT_GIT_BRANCHES,
            types::AGENT_PR_LIST,
            types::AGENT_SCRIPT_OUTPUT,
            types::AGENT_PR_DETAIL,
            types::AGENT_PR_DIFF,
        ]
    );
    assert_eq!(rpc_of(types::INPUT_EVENT), None, "a lane message");
    assert_eq!(rpc_by_header(svc::INPUT, OP_LANE), None);
}

#[test]
fn every_lane_message_belongs_to_a_lane_service() {
    for t in every_type() {
        if let Some(Lane::Service(service)) = lane_of(&t) {
            assert!(LANE_SERVICES.contains(&service), "{t}");
            assert!(t.starts_with(&format!("{service}.")), "{t} isn't named after {service}");
        }
    }
    for service in LANE_SERVICES {
        assert!(SERVICES.contains(service));
    }
}

#[test]
fn stream_services_are_the_spec_names() {
    assert_eq!(input::SERVICE, svc::INPUT);
    assert_eq!(input::OP_MOTION, "motion");
    assert_eq!((media_sound::SERVICE, media_sound::OP), (svc::MEDIA, "sound"));
    assert_eq!(media_sound::CAP, "media.sound");
    for service in [
        files::SERVICE,
        clip::SERVICE,
        mirror::SERVICE,
        webcam::SERVICE,
        mic::SERVICE,
        storage::SERVICE,
        continuity_camera::SERVICE,
        agent_export::SERVICE,
        agent_image::SERVICE,
        media_watch::SERVICE,
        media_art::SERVICE,
    ] {
        assert!(SERVICES.contains(&service), "{service}");
    }
    let lane = crate::messages::StreamHeader::lane(svc::CALL);
    assert_eq!((lane.svc.as_str(), lane.op.as_str(), lane.v), ("call", "lane", 1));
    let header = crate::messages::StreamHeader::rpc(svc::AGENT, "read");
    assert_eq!(rpc_by_header(&header.svc, &header.op).map(|op| op.t), Some(types::AGENT_READ));
}

fn session(id: &str) -> AgentSession {
    AgentSession {
        id: id.into(),
        agent: "claude".into(),
        folder: "app".into(),
        title: "A session".into(),
        state: crate::messages::agent::session_state::NEEDS_YOU.into(),
        guess: false,
        source: crate::messages::agent::session_source::DESKTOP_APP.into(),
        updated: 1,
        step: None,
        summary: None,
        waiting_for: None,
        can_continue: false,
        blocked: None,
        since: None,
        limit: None,
    }
}

/// The bytes of a frame of `body` as message `t`, its length prefix included.
fn frame_len<T: Serialize>(t: &str, body: &T) -> usize {
    let payload = Envelope::new(t, body).unwrap().to_cbor().len();
    let prefix = (usize::BITS - payload.leading_zeros()).div_ceil(7).max(1) as usize;
    payload + prefix
}

/// Splits at `target`, checks each part's size, appends them back
/// together and returns the result with the number of parts.
fn round_trip<B: Paged + Clone + PartialEq + std::fmt::Debug>(body: B, target: usize) -> (B, usize) {
    let parts = body.clone().split(target);
    assert!(!parts.is_empty());
    let count = parts.len();
    for (i, part) in parts.iter().enumerate() {
        let t = if i + 1 == count { types::OK } else { types::PART };
        assert!(frame_len(t, part) <= MAX_FRAME_LEN);
    }
    let mut parts = parts.into_iter();
    let mut whole = parts.next().unwrap();
    parts.for_each(|part| whole.append(part));
    assert_eq!(whole, body);
    (whole, count)
}

fn contact(i: usize, photo: usize) -> Contact {
    Contact {
        id: format!("c{i}"),
        name: format!("Contact {i}"),
        numbers: vec![ContactNumber { number: format!("+1555{i:07}"), label: None }],
        starred: false,
        photo: (photo > 0).then(|| vec![i as u8; photo]),
    }
}

#[test]
fn a_list_larger_than_a_frame_splits_in_order_under_the_target() {
    // 3 MiB of 16 KiB photos, as two_devices.rs does over the wire.
    let list = ContactsList { contacts: (0..192).map(|i| contact(i, 16 * 1024)).collect() };
    assert!(frame_len(types::OK, &list) > MAX_FRAME_LEN);
    let parts = list.clone().split(RPC_PART_TARGET);
    assert!(parts.len() >= 12, "{} parts", parts.len());
    for part in &parts {
        let len = frame_len(types::PART, part);
        assert!(len <= RPC_PART_TARGET, "{len}");
        assert!(!part.contacts.is_empty());
    }
    let ids: Vec<String> = parts.iter().flat_map(|p| p.contacts.iter().map(|c| c.id.clone())).collect();
    assert_eq!(ids, (0..192).map(|i| format!("c{i}")).collect::<Vec<_>>());
    round_trip(list, RPC_PART_TARGET);
}

#[test]
fn an_empty_list_is_one_ok_and_a_small_one_is_too() {
    let (_, parts) = round_trip(ContactsList { contacts: Vec::new() }, RPC_PART_TARGET);
    assert_eq!(parts, 1);
    let (_, parts) = round_trip(CallLog { entries: Vec::new() }, RPC_PART_TARGET);
    assert_eq!(parts, 1);
    let (_, parts) = round_trip(ContactsList { contacts: (0..10).map(|i| contact(i, 0)).collect() }, 4096);
    assert_eq!(parts, 1);
}

#[test]
fn a_single_oversized_item_goes_alone() {
    let contacts = vec![contact(0, 10), contact(1, 300 * 1024), contact(2, 10), contact(3, 10)];
    let list = ContactsList { contacts };
    let parts = list.clone().split(RPC_PART_TARGET);
    let sizes: Vec<usize> = parts.iter().map(|p| p.contacts.len()).collect();
    assert_eq!(sizes, [1, 1, 2]);
    assert!(frame_len(types::PART, &parts[1]) > RPC_PART_TARGET);
    assert!(frame_len(types::PART, &parts[1]) <= MAX_FRAME_LEN);
    round_trip(list, RPC_PART_TARGET);
}

#[test]
fn the_builder_flushes_at_the_boundary() {
    let item = vec![0u8; 100];
    let one = encoded_len(&item);
    // Room for exactly three items beside an empty shell.
    let mut builder = PartBuilder::new(3 * one + PART_OVERHEAD, 0);
    assert!(builder.is_empty());
    assert_eq!(builder.push(item.clone()), None);
    assert_eq!(builder.push(item.clone()), None);
    assert_eq!(builder.push(item.clone()), None);
    assert_eq!(builder.push(item.clone()).map(|full| full.len()), Some(3), "the fourth starts a part");
    assert_eq!(builder.finish().len(), 1);
    // A shell that takes the whole target still makes progress, one item a part.
    let mut builder = PartBuilder::new(64, 1_000);
    assert_eq!(builder.push(1u8), None);
    assert_eq!(builder.push(2u8), Some(vec![1u8]));
    assert_eq!(builder.finish(), [2u8]);
}

#[test]
fn repeated_fields_and_flags_survive_paging() {
    let threads = SmsThreads {
        threads: (0..40)
            .map(|i| SmsThread {
                id: format!("t{i}"),
                addresses: vec!["x".repeat(2000)],
                names: Vec::new(),
                snippet: String::new(),
                date: i,
                unread: 0,
                photo: None,
            })
            .collect(),
        app: Some("com.google.android.apps.messaging".into()),
    };
    let (_, parts) = round_trip(threads.clone(), 16 * 1024);
    assert!(parts > 1);
    assert!(threads.clone().split(16 * 1024).iter().all(|p| p.app == threads.app));

    let entries = StorageEntries {
        entries: (0..64)
            .map(|i| StorageEntry {
                name: format!("{i}{}", "n".repeat(200)),
                size: 1,
                modified: 0,
                is_dir: false,
            })
            .collect(),
        more: true,
        incomplete: true,
    };
    let (_, parts) = round_trip(entries, 2048);
    assert!(parts > 1);

    let files = AgentFiles {
        files: (0..64)
            .map(|i| AgentFileHit { path: format!("src/{i}/{}.rs", "f".repeat(100)), ..Default::default() })
            .collect(),
        more: true,
    };
    assert!(round_trip(files, 1024).1 > 1);

    for thumbs in [0, 1, 7] {
        let list = PhotoThumbsList {
            thumbs: (0..thumbs).map(|i| PhotoThumb { id: format!("{i}"), data: vec![7; 90_000] }).collect(),
        };
        round_trip(list, RPC_PART_TARGET);
    }
}

#[test]
fn an_agent_page_keeps_its_thread_and_sends_its_asks_once() {
    let thread = AgentThread { id: "abc".into(), ..Default::default() };
    let page = AgentItems {
        thread: thread.clone(),
        items: (0..30)
            .map(|seq| AgentItem {
                id: format!("i{seq}"),
                seq,
                text: Some("t".repeat(4000)),
                ..Default::default()
            })
            .collect(),
        more_before: true,
        asks: vec![AgentAsk { token: "k1".into(), ..Default::default() }],
        questions: vec![AgentQuestion { token: "q1".into(), ..Default::default() }],
        left_out: vec![AgentLeftOut { from: 1, to: 9, steps: 9, ..Default::default() }],
    };
    let parts = page.clone().split(32 * 1024);
    assert!(parts.len() > 2);
    assert!(parts.iter().all(|p| p.thread == thread && p.more_before));
    assert_eq!(parts[0].asks.len(), 1);
    assert_eq!(parts[0].questions.len(), 1);
    assert_eq!(parts[0].left_out.len(), 1);
    assert!(parts[1..].iter().all(|p| p.asks.is_empty() && p.questions.is_empty() && p.left_out.is_empty()));
    round_trip(page, 32 * 1024);

    let session = AgentSessionItems {
        session: session("s1"),
        items: (0..30)
            .map(|seq| AgentItem {
                id: format!("i{seq}"),
                seq,
                text: Some("t".repeat(4000)),
                ..Default::default()
            })
            .collect(),
        more_before: false,
        left_out: vec![AgentLeftOut { from: 1, to: 9, steps: 9, ..Default::default() }],
    };
    assert!(round_trip(session, 32 * 1024).1 > 2);
}

#[test]
fn every_paged_rpc_has_a_paged_body() {
    fn split_once<B: Paged>(body: B) -> usize {
        body.split(RPC_PART_TARGET).len()
    }
    // One body per paged op in `RPCS`, in its order.
    let counts = [
        split_once(CallLog { entries: Vec::new() }),
        split_once(ContactsList { contacts: Vec::new() }),
        split_once(SmsThreads { threads: Vec::new(), app: None }),
        split_once(SmsMessages { messages: Vec::new() }),
        split_once(PhotoAlbumsList::default()),
        split_once(PhotoItems::default()),
        split_once(PhotoThumbsList::default()),
        split_once(StorageEntries::default()),
        split_once(PhoneApps::default()),
        split_once(AgentThreads::default()),
        split_once(AgentItems::default()),
        split_once(AgentSessions::default()),
        split_once(AgentSessionItems {
            session: session("s1"),
            items: Vec::new(),
            more_before: false,
            left_out: Vec::new(),
        }),
        split_once(AgentFiles::default()),
        split_once(AgentCommands::default()),
        split_once(AgentTurns::default()),
        split_once(AgentTurnFiles::default()),
        split_once(crate::messages::AgentPatch::default()),
        split_once(AgentHits::default()),
        split_once(AgentThreads::default()),
        split_once(AgentFoundList::default()),
        split_once(AgentFoundItems::default()),
        split_once(crate::messages::AgentGit::default()),
        split_once(crate::messages::AgentGitPatch::default()),
        split_once(AgentGitReview::default()),
        split_once(AgentBranches::default()),
        split_once(AgentPrRows::default()),
        split_once(crate::messages::AgentScriptRun::default()),
        split_once(crate::messages::AgentPrDetail::default()),
        split_once(crate::messages::AgentGitPatch::default()),
    ];
    assert_eq!(counts.len(), RPCS.iter().filter(|op| op.paged).count());
    assert!(counts.iter().all(|&n| n == 1));
}
