// SPDX-License-Identifier: GPL-3.0-or-later
use super::{turn_on::*, *};
use std::cell::{Cell, RefCell};

fn spot(name: &str, connected: bool) -> InRange {
    InRange { profile: name.into(), connectable: true, connected }
}

fn unasked() -> Option<bool> {
    panic!("asked for nothing")
}

fn seen(names: &[(&str, bool)]) -> Vec<InRange> {
    names.iter().map(|&(name, connected)| spot(name, connected)).collect()
}

#[test]
fn the_hotspot_is_the_network_that_shows_up_when_it_comes_on() {
    let before = seen(&[("Home", true), ("Neighbour", false)]);
    let one = seen(&[("Home", true), ("Neighbour", false), ("Sam's Pixel", false)]);
    assert_eq!(new_network(&before, &one, "Pixel 8 Pro").as_deref(), Some("Sam's Pixel"));

    // Two new ones: only the one named after the phone.
    let two = seen(&[("Home", true), ("Cafe", false), ("Pixel 8 Pro", false)]);
    assert_eq!(new_network(&before, &two, "Pixel 8 Pro").as_deref(), Some("Pixel 8 Pro"));
    assert_eq!(new_network(&before, &two, "Galaxy").as_deref(), None);
    assert_eq!(new_network(&before, &two, "").as_deref(), None);

    // Nothing new: nothing learned.
    assert_eq!(new_network(&before, &before, "Pixel 8 Pro"), None);
}

#[test]
fn goes_back_only_to_a_known_wifi_network_that_still_works() {
    let hotspots = HashMap::from([(DeviceId([7; 32]), "Pixel 8 Pro".to_owned())]);
    let saved = vec!["Home".to_owned(), "Office".to_owned(), "Pixel 8 Pro".to_owned()];
    let around = seen(&[("Pixel 8 Pro", true), ("Home", false), ("Cafe", false)]);

    assert_eq!(wifi_to_go_back_to(&around, &saved, &hotspots, None).as_deref(), Some("Home"));
    // Not the network whose internet went, nor one this PC doesn't know.
    assert_eq!(wifi_to_go_back_to(&around, &saved, &hotspots, Some("Home")), None);
    let strangers = seen(&[("Pixel 8 Pro", true), ("Cafe", false)]);
    assert_eq!(wifi_to_go_back_to(&strangers, &saved, &hotspots, None), None);
}

#[test]
fn a_blip_is_not_an_outage() {
    let now = Instant::now();
    assert!(!outage_long_enough(None, now));
    assert!(!outage_long_enough(Some(now), now + Duration::from_secs(5)));
    assert!(outage_long_enough(Some(now), now + OFFLINE_FOR));
}

#[test]
fn the_internet_is_gone_only_when_it_doesnt_answer_either() {
    let now = Instant::now();
    let there = Some(Answer { at: now, gone: false });
    let gone = Some(Answer { at: now, gone: true });

    assert_eq!(internet_gone(Connectivity::Full, None, now, ANSWER_STANDS, unasked), None);
    assert_eq!(internet_gone(Connectivity::Unknown, gone, now, ANSWER_STANDS, unasked), None);
    for doubt in [Connectivity::Limited, Connectivity::None] {
        assert_eq!(internet_gone(doubt, None, now, ANSWER_STANDS, || Some(true)), there);
        assert_eq!(internet_gone(doubt, None, now, ANSWER_STANDS, || Some(false)), gone);
        // Nothing to ask with: NetworkManager's word stands.
        assert_eq!(internet_gone(doubt, None, now, ANSWER_STANDS, || None), gone);
    }

    // An answer stands for a while, either way. Then the internet is asked again: it may go for
    // real, or be back.
    let soon = now + ANSWER_STANDS - Duration::from_secs(1);
    let later = now + ANSWER_STANDS;
    for (last, says) in [(there, false), (gone, true)] {
        assert_eq!(internet_gone(Connectivity::Limited, last, soon, ANSWER_STANDS, unasked), last);
        assert_eq!(
            internet_gone(Connectivity::Limited, last, later, ANSWER_STANDS, || Some(says)),
            Some(Answer { at: later, gone: !says })
        );
    }
}

#[test]
fn a_hotspot_is_never_offered_on_an_old_answer() {
    let began = Instant::now();
    let gone = Some(Answer { at: began, gone: true });

    // Not long enough gone for an offer: the answer stands.
    let next = began + WATCH_EVERY;
    assert_eq!(answer_stands(true, false, Some(began), next), ANSWER_STANDS);

    // The offer is due, and the internet is back although NetworkManager doesn't say so.
    let due = began + OFFLINE_FOR;
    let stands = answer_stands(true, false, Some(began), due);
    let answer = internet_gone(Connectivity::Limited, gone, due, stands, || Some(true));
    assert_eq!(answer, Some(Answer { at: due, gone: false }));

    // The answer of the tick before is too old as well.
    let before = Some(Answer { at: due - WATCH_EVERY, gone: true });
    assert_eq!(
        internet_gone(Connectivity::Limited, before, due, stands, || Some(false)),
        Some(Answer { at: due, gone: true })
    );
}

#[test]
fn the_internet_is_asked_once_when_no_hotspot_could_be_offered() {
    // Counts how often it's asked in an hour, one look every WATCH_EVERY.
    let asked_in_an_hour = |could_offer: bool, offered: bool, there: bool| {
        let began = Instant::now();
        let (mut asked, mut last) = (0, None);
        for look in 0..360 {
            let now = began + WATCH_EVERY * look;
            let stands = answer_stands(could_offer, offered, None, now);
            last = internet_gone(Connectivity::None, last, now, stands, || {
                asked += 1;
                Some(there)
            });
        }
        asked
    };
    for there in [false, true] {
        // Dismissed, on a hotspot already, or no phone to ask.
        assert_eq!(asked_in_an_hour(false, false, there), 1);
        // While an offer shows, to take it back; and while one could come.
        assert_eq!(asked_in_an_hour(false, true, there), 120);
        assert_eq!(asked_in_an_hour(true, false, there), 120);
    }
}

const PHONE: DeviceId = DeviceId([5; 32]);

/// An outage whose offer was just clicked, and when.
fn clicked_offer() -> (Watch, Attempt, Instant) {
    let began = Instant::now();
    let now = began + OFFLINE_FOR;
    let mut w = Watch { offline_since: Some(began), offered: Some(PHONE), ..Watch::new() };
    let attempt = w.clicked(now).expect("the offer stood");
    assert_eq!(attempt.device, PHONE);
    assert_eq!(w.clicked(now), None, "one click takes it up");
    (w, attempt, now)
}

/// One look at the connection, as `tick` makes it, with the phone in reach.
fn look(w: &mut Watch, offline: bool, hotspot_on: bool, now: Instant) -> OfferStep {
    // A phone whose hotspot is on isn't one to offer.
    let could_offer = w.may_offer(hotspot_on, now) && offline && !hotspot_on;
    w.offer_step(offline, could_offer, None, now)
}

#[test]
fn a_clicked_offer_stays_away_until_the_limit() {
    let (mut w, _, clicked) = clicked_offer();
    let looks = u32::try_from(TRY_WITHIN.as_secs() / WATCH_EVERY.as_secs()).unwrap();
    for n in 0..looks {
        assert_eq!(look(&mut w, true, false, clicked + WATCH_EVERY * n), OfferStep::Nothing, "look {n}");
    }
    assert_eq!(look(&mut w, true, false, clicked + TRY_WITHIN), OfferStep::Offer);
}

#[test]
fn the_attempt_ends_when_the_phone_says_its_hotspot_is_on() {
    let (mut w, _, clicked) = clicked_offer();
    assert_eq!(look(&mut w, true, true, clicked + WATCH_EVERY), OfferStep::Nothing);
    assert_eq!(w.attempt, None);
    // Turned off again, with the PC still offline.
    assert_eq!(look(&mut w, true, false, clicked + WATCH_EVERY * 2), OfferStep::Offer);
}

#[test]
fn an_attempt_that_came_to_nothing_waits_for_try_again() {
    let (mut w, first, clicked) = clicked_offer();
    assert_eq!(look(&mut w, true, false, clicked + WATCH_EVERY), OfferStep::Nothing);
    w.failed(first);
    // Its notification has "Try again": no offer on top of it, however long it takes.
    assert_eq!(look(&mut w, true, false, clicked + TRY_WITHIN * 3), OfferStep::Nothing);

    let again = clicked + TRY_WITHIN * 3;
    let second = w.clicked(again).expect("tried again");
    assert_eq!(second, Attempt { device: PHONE, clicked: again });
    assert_eq!(w.clicked(again), None, "one click, one attempt");

    // The first one failing late doesn't end it.
    w.failed(first);
    assert_eq!((w.attempt, w.retry), (Some(second), None));
}

#[test]
fn nothing_is_left_to_try_once_the_internet_is_back() {
    let (mut w, attempt, clicked) = clicked_offer();
    w.failed(attempt);
    assert_eq!(look(&mut w, false, false, clicked + WATCH_EVERY), OfferStep::Withdraw);
    assert_eq!(w.clicked(clicked + WATCH_EVERY), None);

    // It was back before the attempt gave up.
    w.failed(attempt);
    assert_eq!(w.clicked(clicked + WATCH_EVERY), None);
    let next = clicked + WATCH_EVERY * 2;
    assert_eq!(look(&mut w, true, false, next), OfferStep::Nothing);
    assert_eq!(look(&mut w, true, false, next + OFFLINE_FOR), OfferStep::Offer, "a new outage has its own");
}

#[test]
fn phones_can_connect_early_in_an_outage() {
    let began = Instant::now();
    assert!(phones_may_connect(None, began), "it begins now");
    assert!(phones_may_connect(Some(began), began + OFFLINE_FOR));
    assert!(!phones_may_connect(Some(began), began + PHONES_CONNECT_WITHIN));
}

#[test]
fn what_the_phone_answered_says_who_turns_it_on() {
    assert_eq!(Asked::of(&Ok(())), Asked::Turning);
    // A phone without Elevated fails the request and asks its user.
    let failed = Error::Protocol("INTERNAL: failed".into());
    assert_eq!(Asked::of(&Err(failed)), Asked::OnScreen);
    for lost in [Error::Offline, Error::Timeout, Error::Network("gone".into())] {
        assert_eq!(Asked::of(&Err(lost)), Asked::Unreachable);
    }
    for no in [Error::Denied, Error::Unsupported, Error::NotPaired] {
        assert_eq!(Asked::of(&Err(no)), Asked::Refused);
    }
}

#[test]
fn a_phones_hotspot_is_looked_for_once_at_a_time() {
    let phone = DeviceId([61; 32]);
    let first = Joining::begin(phone);
    assert!(first.is_some());
    assert!(Joining::begin(phone).is_none());
    drop(first);
    assert!(Joining::begin(phone).is_some());
}

#[test]
fn the_offer_and_a_failure_can_be_clicked_and_the_rest_only_tells() {
    let actions = |label: Option<&str>| {
        notification(OFFER_KEY, "t".into(), "b".into(), label.map(str::to_owned), false).actions
    };
    assert_eq!(actions(Some("Try again")), [(ACTION_USE.to_owned(), "Try again".to_owned())]);
    assert!(actions(None).is_empty());
}

#[test]
fn the_attempt_ends_when_the_internet_is_back() {
    let (mut w, _, clicked) = clicked_offer();
    assert_eq!(look(&mut w, false, false, clicked + WATCH_EVERY), OfferStep::Withdraw);
    assert_eq!(w.attempt, None);

    // It goes again: a new outage, offered like any other.
    let again = clicked + WATCH_EVERY * 2;
    assert_eq!(look(&mut w, true, false, again), OfferStep::Nothing);
    assert_eq!(look(&mut w, true, false, again + WATCH_EVERY), OfferStep::Nothing);
    assert_eq!(look(&mut w, true, false, again + OFFLINE_FOR), OfferStep::Offer);
    assert!(again + OFFLINE_FOR < clicked + TRY_WITHIN);
}

#[test]
fn data_used_reads_in_megabytes_or_gigabytes() {
    assert_eq!(data_size(1), "1 MB");
    assert_eq!(data_size(312_400_000), "313 MB");
    assert_eq!(data_size(1_500_000_000), "1.5 GB");
}

/// Wi-Fi that shows the hotspot after `appears` looks and joins it on connect.
struct Fake {
    appears_after: u32,
    looks: Cell<u32>,
    connected: Cell<bool>,
    connect_works: bool,
    log: RefCell<Vec<&'static str>>,
}

impl Fake {
    fn new(appears_after: u32, connect_works: bool) -> Fake {
        Fake {
            appears_after,
            looks: Cell::new(0),
            connected: Cell::new(false),
            connect_works,
            log: RefCell::new(Vec::new()),
        }
    }
}

impl Wifi for Fake {
    fn scan(&self) {
        self.looks.set(self.looks.get() + 1);
    }
    fn reach(&self, _profile: &str) -> Reach {
        if self.connected.get() {
            Reach::Connected
        } else if self.looks.get() >= self.appears_after {
            Reach::InRange
        } else {
            Reach::NotInRange
        }
    }
    fn connect(&self, _profile: &str) -> Result<(), String> {
        self.log.borrow_mut().push("connect");
        if self.connect_works {
            self.connected.set(true);
            Ok(())
        } else {
            Err("refused".into())
        }
    }
    fn wait(&self, _d: Duration) {}
}

const APPEAR: Duration = Duration::from_secs(10);
const JOIN: Duration = Duration::from_secs(6);

#[test]
fn joins_once_the_hotspot_shows_up() {
    let wifi = Fake::new(3, true);
    assert_eq!(join(&wifi, "Pixel", APPEAR, JOIN), JoinOutcome::Joined);
    assert_eq!(*wifi.log.borrow(), ["connect"], "connects exactly once");
    assert_eq!(wifi.looks.get(), 3);
}

#[test]
fn already_on_it_does_nothing() {
    let wifi = Fake::new(0, true);
    wifi.connected.set(true);
    assert_eq!(join(&wifi, "Pixel", APPEAR, JOIN), JoinOutcome::Already);
    assert!(wifi.log.borrow().is_empty());
}

#[test]
fn gives_up_when_it_never_shows_up_without_connecting() {
    let wifi = Fake::new(u32::MAX, true);
    assert_eq!(join(&wifi, "Pixel", APPEAR, JOIN), JoinOutcome::NotFound);
    assert!(wifi.log.borrow().is_empty(), "never connects to a network that isn't there");
    assert_eq!(wifi.looks.get(), 5, "looked for 10 s, every 2 s");
}

#[test]
fn says_so_when_windows_refuses() {
    assert!(matches!(join(&Fake::new(1, false), "Pixel", APPEAR, JOIN), JoinOutcome::Failed(_)));
}

#[test]
fn networks_round_trip_by_phone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hotspot.json");
    let mut networks = HashMap::new();
    networks.insert(DeviceId([3; 32]), "Pixel 9 hotspot".to_owned());
    save(&path, &networks).unwrap();
    assert_eq!(load(&path), networks);
    assert!(load(&dir.path().join("missing.json")).is_empty());
}
