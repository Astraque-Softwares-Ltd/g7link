// SPDX-License-Identifier: GPL-3.0-or-later

use super::notify::{build_cli_live, parse_points, parse_progress, parse_segments, parse_update_step};
use super::*;
use g7link_core::{LivePoint, LiveSegment, TaskNotify};
use std::time::Duration;

#[test]
fn parses_live_notification_flags() {
    assert_eq!(parse_progress("42/100").unwrap(), (42, 100));
    assert_eq!(parse_progress("150/100").unwrap(), (100, 100));
    assert!(parse_progress("10/0").is_err());

    let segs = parse_segments("30:#4CAF50,40:#FFC107,30").unwrap();
    assert_eq!(
        segs,
        vec![
            LiveSegment { length: 30, color: Some(0x4CAF50) },
            LiveSegment { length: 40, color: Some(0xFFC107) },
            LiveSegment { length: 30, color: None },
        ]
    );

    let pts = parse_points("30,70:#FF5722").unwrap();
    assert_eq!(
        pts,
        vec![LivePoint { position: 30, color: None }, LivePoint { position: 70, color: Some(0xFF5722) },]
    );

    assert_eq!(parse_update_step("1000:25").unwrap(), (1000, 25));

    let live = build_cli_live(
        Some("25/100"),
        false,
        Some("4 min"),
        Some("30:#4CAF50,40:#FFC107,30:#9E9E9E"),
        Some("30,70"),
        false,
        Some(90),
        &["1000:50".into()],
    )
    .unwrap()
    .expect("live metadata");
    assert_eq!(live.progress, Some(25));
    assert_eq!(live.max, Some(100));
    assert_eq!(live.chip.as_deref(), Some("4 min"));
    assert_eq!(live.segments.len(), 3);
    assert_eq!(live.points.len(), 2);
    assert!(live.chronometer);
    assert!(live.countdown);

    let cli = Cli::try_parse_from([
        "g7link",
        "--as-phone",
        "notify",
        "Ride arriving",
        "4 min away",
        "--progress",
        "25/100",
        "--chip",
        "4 min",
        "--update",
        "1000:50,2000:100",
        "--remove",
    ])
    .unwrap();
    match cli.command {
        Command::Notify { updates, remove, .. } => {
            assert_eq!(updates, vec!["1000:50", "2000:100"]);
            assert!(remove);
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn parses_notify_when_pid_and_command_args() {
    let by_pid = Cli::try_parse_from(["g7link", "notify-when", "--title", "Backup", "4242"]).unwrap();
    match by_pid.command {
        Command::NotifyWhen { title, device, target } => {
            assert_eq!(title.as_deref(), Some("Backup"));
            assert_eq!(device, None);
            assert_eq!(target, vec!["4242"]);
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let by_cmd = Cli::try_parse_from([
        "g7link",
        "notify-when",
        "--device",
        "pixel",
        "--",
        "cargo",
        "test",
        "--workspace",
    ])
    .unwrap();
    match by_cmd.command {
        Command::NotifyWhen { title, device, target } => {
            assert_eq!(title, None);
            assert_eq!(device.as_deref(), Some("pixel"));
            assert_eq!(target, vec!["cargo", "test", "--workspace"]);
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn linux_watch_opens_self_and_rejects_invalid_pid() {
    let me = linux_watch::open_process(std::process::id()).unwrap();
    assert_eq!(me.pid, std::process::id());
    assert!(!me.name.is_empty());
    assert!(me.started_epoch_ms > 1_700_000_000_000);

    let err = linux_watch::open_process(u32::MAX).unwrap_err();
    assert!(err.to_string().contains("process does not exist"), "unexpected error: {err}");
}

#[test]
fn linux_watch_waits_for_short_lived_child() {
    let mut child = std::process::Command::new("sh").args(["-c", "sleep 0.1"]).spawn().unwrap();
    let watched = linux_watch::open_process(child.id()).unwrap();
    assert!(!watched.name.is_empty());
    let wait_start = std::time::Instant::now();
    let elapsed = linux_watch::wait_process(watched);
    let wall = wait_start.elapsed();
    let _ = child.wait();
    assert!(elapsed >= Duration::from_millis(50), "expected >= 50ms elapsed, got {elapsed:?}");
    assert!(wall < Duration::from_secs(5), "wait_process took too long: {wall:?}");
}

#[test]
#[allow(unsafe_code)]
fn linux_desktop_dir_lock_detection_and_request_queueing() {
    use std::{
        io::Read,
        os::unix::{io::AsRawFd, net::UnixListener},
    };

    let dir = tempfile::tempdir().unwrap();
    assert!(!linux_watch::is_desktop_running(dir.path()));

    let lock_file = std::fs::File::create(dir.path().join("instance.lock")).unwrap();
    // Unlocked file alone does not indicate a running instance.
    assert!(!linux_watch::is_desktop_running(dir.path()));

    // SAFETY: Acquiring an exclusive flock on `instance.lock` to simulate a running desktop instance.
    let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    assert_eq!(rc, 0);
    assert!(linux_watch::is_desktop_running(dir.path()));

    let listener = UnixListener::bind(dir.path().join("instance.sock")).unwrap();
    let task = TaskNotify {
        id: "test-linux-1".into(),
        title: "cargo build".into(),
        active: true,
        elapsed_ms: 0,
        exit_code: None,
    };
    linux_watch::queue_desktop_task_notify(dir.path(), Some("pixel"), &task).unwrap();

    let (mut stream, _) = listener.accept().unwrap();
    let mut notified_path = String::new();
    stream.read_to_string(&mut notified_path).unwrap();
    assert!(notified_path.ends_with(".json\n"), "unexpected socket payload: {notified_path:?}");

    let entries: Vec<_> = std::fs::read_dir(dir.path().join("requests"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(notified_path.trim(), entries[0].to_string_lossy());
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&entries[0]).unwrap()).unwrap();
    assert_eq!(json["kind"], "taskNotify");
    assert_eq!(json["device"], "pixel");
    assert_eq!(json["task"]["id"], "test-linux-1");

    // SAFETY: Unlocking `instance.lock` and removing `instance.sock`.
    unsafe {
        let _ = libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN);
    }
    drop(listener);
    let _ = std::fs::remove_file(dir.path().join("instance.sock"));
    assert!(!linux_watch::is_desktop_running(dir.path()));
}
