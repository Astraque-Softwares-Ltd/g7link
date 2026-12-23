// SPDX-License-Identifier: MPL-2.0

use super::*;

fn reviewed(path: &str, bytes: u64, folder: bool, entries: u32) -> AgentGitReviewedFile {
    AgentGitReviewedFile { path: path.into(), bytes, folder, entries }
}

#[test]
fn a_file_too_large_or_an_untracked_folder_is_for_the_pc() {
    assert_eq!(readable(&reviewed("a.rs", 1024, false, 0)), None);
    assert_eq!(readable(&reviewed("big.bin", 2 << 20, false, 0)), Some("large"));
    for entries in [0, 1, 3, 50, 51, 2_000] {
        assert_eq!(
            readable(&reviewed("docs/", 10, true, entries)),
            Some("folder"),
            "a phone never gets a folder's bytes ({entries} entries)"
        );
    }
}

#[test]
fn a_review_commits_once_and_only_when_read_whole() {
    let reviews = Reviews::default();
    let (phone, other) = (DeviceId([1; 32]), DeviceId([2; 32]));
    let files = |paths: &[(&str, bool)]| {
        paths.iter().map(|(p, r)| ReviewFile { path: (*p).into(), readable: *r, served: false }).collect()
    };
    let review = |token: &str, files| Review {
        token: token.into(),
        thread: "t1".into(),
        host: "00000000000000aa".into(),
        files,
        made: Instant::now(),
    };
    reviews.keep(phone, review("r1", files(&[("a.rs", true), ("b.rs", true)])));
    assert!(reviews.check_patch(&phone, "r1", "t1", "a.rs").is_none());
    assert!(reviews.check_patch(&phone, "r1", "t1", "c.rs").is_some(), "not in the review");
    assert!(reviews.check_patch(&other, "r1", "t1", "a.rs").is_some(), "another phone's");
    assert!(reviews.check_patch(&phone, "r1", "t2", "a.rs").is_some(), "another thread's");
    reviews.served(&phone, "r1", "a.rs");
    assert!(reviews.take(&phone, "r1", "t1").is_err(), "b.rs was never read");
    reviews.served(&phone, "r1", "b.rs");
    assert!(reviews.take(&other, "r1", "t1").is_err());
    let taken = reviews.take(&phone, "r1", "t1").expect("read whole");
    assert!(reviews.take(&phone, "r1", "t1").is_err(), "once");
    reviews.put_back(phone, taken);
    assert!(reviews.take(&phone, "r1", "t1").is_ok(), "a refused commit may go again");

    reviews.keep(phone, review("r2", files(&[("big.bin", false)])));
    reviews.served(&phone, "r2", "big.bin");
    assert!(reviews.take(&phone, "r2", "t1").is_err(), "unreadable here");

    for n in 0..5 {
        reviews.keep(phone, review(&format!("x{n}"), files(&[("a.rs", true)])));
    }
    assert!(reviews.check_patch(&phone, "x0", "t1", "a.rs").is_some(), "four kept");
    assert!(reviews.check_patch(&phone, "x4", "t1", "a.rs").is_none());
    reviews.age(REVIEW_LIFE);
    assert!(reviews.check_patch(&phone, "x4", "t1", "a.rs").is_some(), "ten minutes");
    reviews.keep(phone, review("y", files(&[("a.rs", true)])));
    reviews.forget(&phone);
    assert!(reviews.check_patch(&phone, "y", "t1", "a.rs").is_some());
    assert!(!format!("{reviews:?}").contains("a.rs"));
}
