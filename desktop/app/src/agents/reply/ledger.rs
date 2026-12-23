// SPDX-License-Identifier: GPL-3.0-or-later
//! How often a reply may go in, and which places were confirmed.

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::*;

// ---- Rate and confirmations (§3.3, §3.5) ----

/// What a confirmation holds for: this phone, this session, this run of
/// the agent in this run of this terminal. Not the window: none is chosen
/// before the phone's user confirms, and a tab moved to another window of
/// the same terminal is still the session's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bound {
    pub(super) phone: String,
    pub(super) session: String,
    pub(super) agent: u32,
    pub(super) agent_start: u64,
    pub(super) emulator: u32,
    pub(super) emulator_start: u64,
}

impl Bound {
    /// The same phone, session and run of the agent: a move ends that
    /// process, whichever window shows it.
    fn same_run(&self, other: &Bound) -> bool {
        self.phone == other.phone
            && self.session == other.session
            && self.agent == other.agent
            && self.agent_start == other.agent_start
    }
}

#[derive(Debug)]
struct Nonce {
    value: String,
    bound: Bound,
    at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct Pace {
    checks: VecDeque<Instant>,
    attempt: Option<Instant>,
    /// Replies entered in the last hour, and their session.
    pub(super) entered: VecDeque<(Instant, String)>,
}

/// The PC's memory of replies: nonces, confirmations and the pace of each
/// phone. In memory only: a restart asks again.
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    nonces: VecDeque<Nonce>,
    confirmed: VecDeque<(Bound, Instant)>,
    pub(super) phones: VecDeque<(String, Pace)>,
}

pub(super) fn wait_ms(wait: Duration) -> u32 {
    u32::try_from(wait.as_millis().clamp(1, u128::from(MAX_RETRY_MS))).unwrap_or(1)
}

impl Ledger {
    fn pace(&mut self, phone: &str) -> &mut Pace {
        if let Some(at) = self.phones.iter().position(|(p, _)| p == phone) {
            let entry = self.phones.remove(at).expect("an index just found");
            self.phones.push_back(entry);
        } else {
            if self.phones.len() >= MAX_PHONES {
                self.phones.pop_front();
            }
            self.phones.push_back((phone.to_owned(), Pace::default()));
        }
        &mut self.phones.back_mut().expect("just pushed").1
    }

    /// At most [`CHECKS_PER_SECOND`] checks a second; `Err` holds how long to wait.
    pub(super) fn check(&mut self, phone: &str, now: Instant) -> Result<(), Duration> {
        let pace = self.pace(phone);
        pace.checks.retain(|at| now.saturating_duration_since(*at) < SECOND);
        if pace.checks.len() >= CHECKS_PER_SECOND {
            let oldest = pace.checks.front().copied().unwrap_or(now);
            return Err(SECOND.saturating_sub(now.saturating_duration_since(oldest)));
        }
        pace.checks.push_back(now);
        Ok(())
    }

    /// Whether an attempt to enter a reply is looked at now: one a second
    /// (but `exempt`, a send with a live confirmation), and within what was
    /// entered lately.
    pub(super) fn attempt(
        &mut self,
        phone: &str,
        session: &str,
        now: Instant,
        exempt: bool,
    ) -> Result<(), Duration> {
        let pace = self.pace(phone);
        if !exempt
            && let Some(last) = pace.attempt
            && now.saturating_duration_since(last) < SECOND
        {
            return Err(SECOND - now.saturating_duration_since(last));
        }
        pace.attempt = Some(now);
        pace.entered.retain(|(at, _)| now.saturating_duration_since(*at) < HOUR);
        let since = |at: &Instant| now.saturating_duration_since(*at);
        if let Some((at, _)) = pace.entered.iter().rev().find(|(_, s)| s == session)
            && since(at) < SESSION_GAP
        {
            return Err(SESSION_GAP - since(at));
        }
        let last_minute: Vec<&Instant> =
            pace.entered.iter().map(|(at, _)| at).filter(|at| since(at) < MINUTE).collect();
        if last_minute.len() >= PER_MINUTE {
            return Err(MINUTE.saturating_sub(since(last_minute[last_minute.len() - PER_MINUTE])));
        }
        if pace.entered.len() >= PER_HOUR {
            return Err(HOUR.saturating_sub(since(&pace.entered[pace.entered.len() - PER_HOUR].0)));
        }
        Ok(())
    }

    /// A reply was entered: keys were pressed.
    pub(super) fn entered(&mut self, phone: &str, session: &str, now: Instant) {
        let pace = self.pace(phone);
        pace.entered.push_back((now, session.to_owned()));
        while pace.entered.len() > PER_HOUR {
            pace.entered.pop_front();
        }
    }

    fn prune(&mut self, now: Instant) {
        self.nonces.retain(|n| now.saturating_duration_since(n.at) < NONCE_LIFE);
        self.confirmed.retain(|(_, at)| now.saturating_duration_since(*at) < CONFIRMED_FOR);
    }

    pub(super) fn is_confirmed(&mut self, bound: &Bound, now: Instant) -> bool {
        self.prune(now);
        self.confirmed.iter().any(|(b, _)| b == bound)
    }

    /// A new one-time nonce for `bound`.
    pub(super) fn mint(&mut self, bound: Bound, now: Instant) -> String {
        self.prune(now);
        let value = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 16]>());
        if self.nonces.len() >= MAX_NONCES {
            self.nonces.pop_front();
        }
        self.nonces.push_back(Nonce { value: value.clone(), bound, at: now });
        value
    }

    /// Whether `nonce` is live for this phone and session (it may not match
    /// the process: that's for [`Ledger::redeem`] to say).
    pub(super) fn holds(&mut self, phone: &str, session: &str, nonce: &str, now: Instant) -> bool {
        self.prune(now);
        self.nonces.iter().any(|n| n.value == nonce && n.bound.phone == phone && n.bound.session == session)
    }

    /// Spends `nonce` (once, matching or not); true when it was for
    /// `bound`, which is then confirmed.
    pub(super) fn redeem(&mut self, nonce: &str, bound: &Bound, now: Instant) -> bool {
        let matched = self.spend(nonce, now).is_some_and(|spent| spent == *bound);
        if matched {
            self.confirm(bound, now);
        }
        matched
    }

    /// Whether this phone confirmed this run of the agent in this session,
    /// in any window: what a move asks.
    pub(super) fn run_confirmed(&mut self, bound: &Bound, now: Instant) -> bool {
        self.prune(now);
        self.confirmed.iter().any(|(b, _)| b.same_run(bound))
    }

    /// [`Ledger::redeem`] for a move: the nonce must be for the same run of
    /// the agent, for this phone and session.
    pub(super) fn redeem_run(&mut self, nonce: &str, bound: &Bound, now: Instant) -> bool {
        let matched = self.spend(nonce, now).is_some_and(|spent| spent.same_run(bound));
        if matched {
            self.confirm(bound, now);
        }
        matched
    }

    /// Removes `nonce`, giving back what it was for.
    fn spend(&mut self, nonce: &str, now: Instant) -> Option<Bound> {
        self.prune(now);
        let at = self.nonces.iter().position(|n| n.value == nonce)?;
        self.nonces.remove(at).map(|spent| spent.bound)
    }

    fn confirm(&mut self, bound: &Bound, now: Instant) {
        self.confirmed.retain(|(b, _)| !(b.phone == bound.phone && b.session == bound.session));
        if self.confirmed.len() >= MAX_CONFIRMED {
            self.confirmed.pop_front();
        }
        self.confirmed.push_back((bound.clone(), now));
    }
}

/// The PC's replies: the ledger, and the one reply being entered.
#[derive(Debug, Default)]
pub(crate) struct Replies {
    ledger: Mutex<Ledger>,
    pub(super) entering: Mutex<()>,
}

impl Replies {
    pub(super) fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner())
    }
}
