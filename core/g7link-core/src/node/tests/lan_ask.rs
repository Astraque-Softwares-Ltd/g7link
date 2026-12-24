// SPDX-License-Identifier: MPL-2.0

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use super::super::lan_discovery::ask_when_told;
use super::*;

#[tokio::test(start_paused = true)]
async fn asks_again_only_while_someone_is_away() {
    let (told, asked, away) = (Notify::new(), AtomicUsize::new(0), AtomicBool::new(true));
    let ask = || {
        asked.fetch_add(1, Relaxed);
    };
    let asking = ask_when_told(&told, ask, || away.load(Relaxed));
    let checks = async {
        let rest = LAN_ASK_GAP * 20;
        tokio::time::sleep(rest).await;
        assert_eq!(asked.load(Relaxed), 0, "not told yet");

        told.notify_one();
        tokio::time::sleep(LAN_ASK_GAP / 2).await;
        assert_eq!(asked.load(Relaxed), 1, "at once");
        tokio::time::sleep(rest).await;
        assert_eq!(asked.swap(0, Relaxed), LAN_ASKS, "and then it stops");

        told.notify_one();
        tokio::time::sleep(LAN_ASK_GAP * 3 / 2).await;
        assert_eq!(asked.load(Relaxed), 2);
        away.store(false, Relaxed);
        tokio::time::sleep(rest).await;
        assert_eq!(asked.load(Relaxed), 2, "everyone's here");
    };
    tokio::select! {
        () = asking => unreachable!(),
        () = checks => {}
    }
}
