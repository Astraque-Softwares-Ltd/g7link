// SPDX-License-Identifier: MPL-2.0
//! Joining the two views of one gap: what the other device's `link.report`
//! may change in this device's list of drops. The report is untrusted: it
//! names causes about its sender only, its clock is corrected by its own
//! `now`, and its times are held to what this device knows.

use g7link_protocol::messages::LinkReport;

use super::Cause;
use crate::store::DropRow;

/// How far back a reported gap may start.
pub(crate) const MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

/// How long before this device saw a session end the link may have been
/// dead already: a heartbeat interval and the pings it gives up after.
pub(crate) const NOTICED_WITHIN_SECS: i64 = 30;

/// What this device knows when a report comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Local {
    /// This device's clock, Unix seconds.
    pub now: i64,
    /// When this run of the app started.
    pub run_started: i64,
    /// Gaps shorter than this aren't kept.
    pub min_gap: i64,
    /// When the session before this one began, if there was one: the gap
    /// can't have started earlier.
    pub seen_before: Option<i64>,
    /// When this run saw the session before this one end. The device was
    /// connected until about then, whatever it says, and a gap that was too
    /// short to keep here isn't kept on its word.
    pub ended_here: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Merge {
    Nothing,
    /// The row this device kept for the gap gets the cause the other device knows.
    SetCause {
        id: i64,
        cause: Cause,
    },
    /// This device kept no row: one is added, if none overlaps it.
    Insert {
        started: i64,
        ended: i64,
        cause: Cause,
    },
}

/// The sender's own cause as this device names it, if it is one about the sender.
fn about_sender(code: &str) -> Option<Cause> {
    let named = Cause::from_wire(code)?.flipped()?;
    matches!(
        named,
        Cause::PeerNoNetwork
            | Cause::PeerMobileData
            | Cause::PeerOtherNetwork
            | Cause::PeerNoRoute
            | Cause::PeerAsleep
            | Cause::PeerAppClosed
    )
    .then_some(named)
}

/// What `report` changes. `row`: the drop this device closed for the gap
/// that just ended, if it kept one.
pub(crate) fn merge(row: Option<&DropRow>, report: &LinkReport, local: &Local) -> Merge {
    if !report.is_valid() {
        return Merge::Nothing;
    }
    let skew = local.now.saturating_sub(report.now);
    let named = about_sender(&report.cause);
    match row {
        Some(row) => {
            // A cause this device was sure of stays, and so does a code from a newer build.
            if row.cause.is_none_or(Cause::certain) {
                return Merge::Nothing;
            }
            let restarted = report.run_started.saturating_add(skew) > row.started;
            match named.or(restarted.then_some(Cause::PeerAppClosed)) {
                Some(cause) => Merge::SetCause { id: row.id, cause },
                None => Merge::Nothing,
            }
        }
        None => {
            let Some(down) = report.down else { return Merge::Nothing };
            let oldest = local.now.saturating_sub(MAX_AGE_SECS);
            let mut started = down.saturating_add(skew).clamp(oldest, local.now);
            if let Some(seen) = local.seen_before {
                started = started.max(seen.min(local.now));
            }
            if let Some(ended) = local.ended_here {
                if local.now.saturating_sub(ended) < local.min_gap.max(1) {
                    return Merge::Nothing;
                }
                started = started.max(ended.saturating_sub(NOTICED_WITHIN_SECS).min(local.now));
            }
            if local.now - started < local.min_gap.max(1) {
                return Merge::Nothing;
            }
            let cause = match named {
                Some(cause) => cause,
                None if local.run_started > started => Cause::OwnAppClosed,
                None => return Merge::Nothing,
            };
            Merge::Insert { started, ended: local.now, cause }
        }
    }
}

#[cfg(test)]
mod tests {
    use g7link_protocol::DeviceId;

    use super::*;

    const NOW: i64 = 1_766_600_000;
    const LOCAL: Local =
        Local { now: NOW, run_started: NOW - 86_400, min_gap: 10, seen_before: None, ended_here: None };

    fn row(started: i64, cause: Cause) -> DropRow {
        DropRow { id: 7, peer: DeviceId([1; 32]), started, ended: Some(NOW), cause: Some(cause) }
    }

    fn report(down: Option<i64>, cause: &str, run_started: i64) -> LinkReport {
        LinkReport { now: NOW, down, cause: cause.into(), run_started }
    }

    /// Connected 08:00 to 18:00, apart for two seconds, then "I was asleep
    /// since 08:00": the time it was connected is no drop.
    #[test]
    fn a_report_cant_cover_time_this_device_saw_it_connected() {
        let ten_hours = 36_000;
        let lie = report(Some(NOW - ten_hours), "own_asleep", NOW - 86_400);
        let blip = Local { seen_before: Some(NOW - ten_hours), ended_here: Some(NOW - 2), ..LOCAL };
        assert_eq!(merge(None, &lie, &blip), Merge::Nothing);
        // Apart for ten minutes, with no drop kept here: it starts where this device lost it.
        let apart = Local { seen_before: Some(NOW - ten_hours), ended_here: Some(NOW - 600), ..LOCAL };
        assert_eq!(
            merge(None, &lie, &apart),
            Merge::Insert { started: NOW - 600 - NOTICED_WITHIN_SECS, ended: NOW, cause: Cause::PeerAsleep }
        );
        // A start after that is the sender's to say.
        let later = report(Some(NOW - 300), "own_asleep", NOW - 86_400);
        assert_eq!(
            merge(None, &later, &apart),
            Merge::Insert { started: NOW - 300, ended: NOW, cause: Cause::PeerAsleep }
        );
    }

    #[test]
    fn the_examples() {
        // The PC slept from 11:00: the phone kept "silence" (no bye came).
        let slept = report(Some(NOW - 7200), "own_asleep", NOW - 86_400);
        assert_eq!(
            merge(Some(&row(NOW - 7200, Cause::Silence)), &slept, &LOCAL),
            Merge::SetCause { id: 7, cause: Cause::PeerAsleep }
        );
        // The bye did come: the phone was sure already.
        assert_eq!(merge(Some(&row(NOW - 7200, Cause::PeerAsleep)), &slept, &LOCAL), Merge::Nothing);

        // The PC app quit for an update: the PC kept no row, the phone says when it lost it.
        let phone = report(Some(NOW - 300), "peer_app_closed", NOW - 86_400);
        let pc = Local { run_started: NOW - 20, ..LOCAL };
        assert_eq!(
            merge(None, &phone, &pc),
            Merge::Insert { started: NOW - 300, ended: NOW, cause: Cause::OwnAppClosed }
        );
        // And the PC's report to the phone, which was sure already.
        let from_pc = report(None, "", NOW - 20);
        assert_eq!(merge(Some(&row(NOW - 300, Cause::PeerAppClosed)), &from_pc, &LOCAL), Merge::Nothing);

        // The PC was killed: the phone kept "silence", and the PC's run is newer than the drop.
        assert_eq!(
            merge(Some(&row(NOW - 300, Cause::Silence)), &from_pc, &LOCAL),
            Merge::SetCause { id: 7, cause: Cause::PeerAppClosed }
        );
        // Not restarted: nothing more is known.
        let same_run = report(None, "", NOW - 86_400);
        assert_eq!(merge(Some(&row(NOW - 300, Cause::Silence)), &same_run, &LOCAL), Merge::Nothing);

        // The PC had lost its route; the phone saw it but couldn't connect.
        let no_route = report(Some(NOW - 600), "own_no_route", NOW - 86_400);
        assert_eq!(
            merge(Some(&row(NOW - 600, Cause::SeenUnreachable)), &no_route, &LOCAL),
            Merge::SetCause { id: 7, cause: Cause::PeerNoRoute }
        );
    }

    #[test]
    fn a_clock_three_hours_off_is_corrected() {
        let off = 3 * 3600;
        let report = LinkReport {
            now: NOW + off,
            down: Some(NOW + off - 600),
            cause: "own_no_network".into(),
            run_started: 5,
        };
        assert_eq!(
            merge(None, &report, &LOCAL),
            Merge::Insert { started: NOW - 600, ended: NOW, cause: Cause::PeerNoNetwork }
        );
        // Its run started "three hours from now" on its clock, 100 s ago on this one.
        let restarted =
            LinkReport { now: NOW + off, down: None, cause: String::new(), run_started: NOW + off - 100 };
        assert_eq!(
            merge(Some(&row(NOW - 300, Cause::Silence)), &restarted, &LOCAL),
            Merge::SetCause { id: 7, cause: Cause::PeerAppClosed }
        );
        let earlier =
            LinkReport { now: NOW + off, down: None, cause: String::new(), run_started: NOW + off - 900 };
        assert_eq!(merge(Some(&row(NOW - 300, Cause::Silence)), &earlier, &LOCAL), Merge::Nothing);
    }

    #[test]
    fn times_are_held_to_what_can_be() {
        // In the future: the gap would have no length.
        let future = report(Some(NOW + 5000), "own_no_network", 5);
        assert_eq!(merge(None, &future, &LOCAL), Merge::Nothing);
        // Two years back: thirty days at most.
        let old = report(Some(NOW - 2 * 365 * 86_400), "own_no_network", 5);
        assert_eq!(
            merge(None, &old, &LOCAL),
            Merge::Insert { started: NOW - MAX_AGE_SECS, ended: NOW, cause: Cause::PeerNoNetwork }
        );
        // Not before the session this device had with it last.
        let seen = Local { seen_before: Some(NOW - 900), ..LOCAL };
        assert_eq!(
            merge(None, &old, &seen),
            Merge::Insert { started: NOW - 900, ended: NOW, cause: Cause::PeerNoNetwork }
        );
        // A gap under ten seconds isn't kept.
        let short = report(Some(NOW - 9), "own_no_network", 5);
        assert_eq!(merge(None, &short, &LOCAL), Merge::Nothing);
        // Extremes don't overflow.
        let wild = LinkReport { now: 1, down: Some(i64::MAX), cause: String::new(), run_started: i64::MAX };
        assert_eq!(merge(None, &wild, &LOCAL), Merge::Nothing);
        let wild = LinkReport { now: i64::MAX, down: Some(1), cause: "own_asleep".into(), run_started: 1 };
        assert_eq!(
            merge(None, &wild, &LOCAL),
            Merge::Insert { started: NOW - MAX_AGE_SECS, ended: NOW, cause: Cause::PeerAsleep }
        );
    }

    #[test]
    fn only_causes_about_the_sender_are_taken() {
        let silence = row(NOW - 300, Cause::Silence);
        // Unknown, over-long, or about this device: none of them names a cause.
        for cause in [
            "peer_on_fire",
            "own_no_network_own_no_network_own_no",
            "OWN_ASLEEP",
            "peer_no_network",
            "peer_asleep",
            "peer_app_closed",
            "own_not_allowed",
            "silence",
            "answers_lost",
            "internet_only",
        ] {
            let report = report(Some(NOW - 300), cause, NOW - 86_400);
            assert_eq!(merge(Some(&silence), &report, &LOCAL), Merge::Nothing, "{cause}");
            assert_eq!(merge(None, &report, &LOCAL), Merge::Nothing, "{cause}");
        }
        for (cause, named) in [
            ("own_no_network", Cause::PeerNoNetwork),
            ("own_mobile_data", Cause::PeerMobileData),
            ("own_other_network", Cause::PeerOtherNetwork),
            ("own_no_route", Cause::PeerNoRoute),
            ("own_asleep", Cause::PeerAsleep),
            ("own_app_closed", Cause::PeerAppClosed),
        ] {
            let report = report(Some(NOW - 300), cause, NOW - 86_400);
            assert_eq!(merge(Some(&silence), &report, &LOCAL), Merge::SetCause { id: 7, cause: named });
        }
    }

    #[test]
    fn without_a_row_an_unsure_cause_adds_nothing() {
        let unsure = report(Some(NOW - 300), "silence", NOW - 86_400);
        assert_eq!(merge(None, &unsure, &LOCAL), Merge::Nothing);
        // Unless this run started after the other device lost this one.
        let restarted = Local { run_started: NOW - 100, ..LOCAL };
        assert_eq!(
            merge(None, &unsure, &restarted),
            Merge::Insert { started: NOW - 300, ended: NOW, cause: Cause::OwnAppClosed }
        );
        // No time for the gap: nothing to add.
        let no_down = report(None, "own_no_network", NOW - 86_400);
        assert_eq!(merge(None, &no_down, &restarted), Merge::Nothing);
    }

    #[test]
    fn a_row_with_a_code_from_a_newer_build_is_left_alone() {
        let mut newer = row(NOW - 300, Cause::Silence);
        newer.cause = None;
        let report = report(Some(NOW - 300), "own_no_network", NOW - 86_400);
        assert_eq!(merge(Some(&newer), &report, &LOCAL), Merge::Nothing);
    }

    #[test]
    fn an_invalid_report_changes_nothing() {
        let bad =
            LinkReport { now: 0, down: Some(NOW - 300), cause: "own_no_network".into(), run_started: 5 };
        assert_eq!(merge(Some(&row(NOW - 300, Cause::Silence)), &bad, &LOCAL), Merge::Nothing);
        assert_eq!(merge(None, &bad, &LOCAL), Merge::Nothing);
    }
}
