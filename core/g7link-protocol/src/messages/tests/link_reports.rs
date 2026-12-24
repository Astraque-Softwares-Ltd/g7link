// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn link_report_and_bye_validate_and_round_trip() {
    let report = LinkReport {
        now: 1_766_500_000,
        down: Some(1_766_499_000),
        cause: "own_no_network".into(),
        run_started: 1_766_400_000,
    };
    assert!(report.is_valid());
    round_trip(types::LINK_REPORT, &report);
    let quiet = LinkReport { down: None, cause: String::new(), ..report.clone() };
    assert!(quiet.is_valid(), "no gap known and no cause");
    round_trip(types::LINK_REPORT, &quiet);

    let cause = |cause: &str| LinkReport { cause: cause.into(), ..report.clone() }.is_valid();
    assert!(cause(&"a".repeat(link_why::MAX_CAUSE_BYTES)));
    assert!(!cause(&"a".repeat(link_why::MAX_CAUSE_BYTES + 1)));
    for bad in ["Own_no_network", "OWN", "own no network", "own-no-network", "own_2", "réseau"] {
        assert!(!cause(bad), "{bad:?}");
    }
    for bad in [0, -1, i64::MIN] {
        assert!(!LinkReport { now: bad, ..report.clone() }.is_valid(), "now {bad}");
        assert!(!LinkReport { down: Some(bad), ..report.clone() }.is_valid(), "down {bad}");
        assert!(!LinkReport { run_started: bad, ..report.clone() }.is_valid(), "run_started {bad}");
    }

    round_trip(types::LINK_BYE, &LinkBye { why: link_why::BYE_SLEEP.into() });
}

#[test]
fn link_report_and_bye_decode_without_their_optional_fields() {
    #[derive(Serialize)]
    struct OnlyNow {
        now: i64,
    }
    let env = Envelope::new(types::LINK_REPORT, &OnlyNow { now: 5 }).unwrap();
    let report: LinkReport = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(report, LinkReport { now: 5, ..Default::default() });
    assert!(!report.is_valid(), "without the start of its run");

    let env = Envelope::new(types::LINK_BYE, &Empty {}).unwrap();
    let bye: LinkBye = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(bye, LinkBye::default());

    let env = Envelope::new(types::LINK_REPORT, &Empty {}).unwrap();
    assert!(env.body::<LinkReport>().is_err(), "`now` is required");
}
