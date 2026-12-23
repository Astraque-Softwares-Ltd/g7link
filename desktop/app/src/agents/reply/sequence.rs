// SPDX-License-Identifier: GPL-3.0-or-later
//! The sequence: from a request to the text entered and the focus given back.

use std::time::{Duration, Instant};

use super::*;
use crate::sys::text_focus::{MAX_TABS, TabRoute, TabSpot};

// ---- The sequence (§2.4, `plans/reply-tabs-idle.md` §5) ----

/// Answers a phone's reply or check. `phone` is the asking phone's id.
pub(crate) fn answer<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    replies: &Replies,
    phone: &str,
    ask: &Ask,
) -> Result<Answer, Error> {
    let answer = match (&ask.text, ask.check) {
        (None, true) => check(pc, replies, phone, &ask.session)?,
        (Some(text), false) => send(pc, replies, phone, ask, text)?,
        _ => return Err(Error::BadMessage),
    };
    tracing::info!(
        session = %ask.session,
        check = ask.check,
        result = answer.outcome.result(),
        reason = answer.outcome.reason().unwrap_or_default(),
        emulator = answer.emulator.as_deref().unwrap_or_default(),
        proof = answer.trail.proof,
        tab = answer.trail.tab,
        steps = answer.trail.steps,
        back = answer.trail.back,
        "a phone's reply into a session"
    );
    Ok(answer)
}

fn rate(wait: Duration) -> Answer {
    Answer { retry_ms: Some(wait_ms(wait)), ..Answer::refused(Refused::Rate) }
}

/// The host, the session and its terminal, without bringing anything
/// forward, writing a title or reading the screen: `ready`, or why not.
/// Someone at the PC isn't a reason: a reply waits for them.
fn check<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    replies: &Replies,
    phone: &str,
    session: &str,
) -> Result<Answer, Error> {
    if let Err(wait) = replies.ledger().check(phone, Instant::now()) {
        return Ok(rate(wait));
    }
    let place = match placed(pc.host, session)? {
        Ok(place) => place,
        Err(answer) => return Ok(answer),
    };
    Ok(match ready(pc, &place) {
        Ok(resolved) => Answer::of(Outcome::Ready).at(&resolved),
        Err(answer) => *answer,
    })
}

/// The session's state, the lock, the window backend and the terminal.
fn ready<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    place: &Place,
) -> Result<Resolved, Box<Answer>> {
    let refused = |reason| Box::new(Answer::refused(reason));
    session_allows(place).map_err(|reason| match reason {
        Refused::Place => Box::new(refused_place(pc.windows, place, None)),
        reason => refused(reason),
    })?;
    // Before the extension: GNOME turns it off while the screen is locked.
    if pc.desk.locked() != Some(false) {
        return Err(refused(Refused::Locked));
    }
    if !pc.windows.ready() {
        return Err(refused(Refused::Setup));
    }
    let listed = pc.windows.list().ok_or_else(|| refused(Refused::Setup))?;
    resolve(pc.windows, place, &listed).map_err(|reason| match reason {
        Refused::Place => Box::new(refused_place(pc.windows, place, Some(&listed))),
        reason => refused(reason),
    })
}

pub(super) fn send<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    replies: &Replies,
    phone: &str,
    ask: &Ask,
    text: &str,
) -> Result<Answer, Error> {
    // Step 1: the text, then the pace.
    let text = match clean(text)? {
        Ok(text) => text,
        Err(reason) => return Ok(Answer::refused(reason)),
    };
    let now = Instant::now();
    {
        let mut ledger = replies.ledger();
        let exempt = ask.confirm.as_deref().is_some_and(|n| ledger.holds(phone, &ask.session, n, now));
        if let Err(wait) = ledger.attempt(phone, &ask.session, now, exempt) {
            return Ok(rate(wait));
        }
    }
    let Ok(_entering) = replies.entering.try_lock() else { return Err(Error::Busy) };

    // Step 2: the host, the session and its terminal.
    let place = match placed(pc.host, &ask.session)? {
        Ok(place) => place,
        Err(answer) => return Ok(answer),
    };
    let resolved = match ready(pc, &place) {
        Ok(resolved) => resolved,
        Err(answer) => return Ok(*answer),
    };
    // The confirmation, before anything waits for someone at the PC.
    let bound = Bound {
        phone: phone.to_owned(),
        session: ask.session.clone(),
        agent: place.pid,
        agent_start: place.start_ticks,
        emulator: resolved.emulator.pid,
        emulator_start: resolved.emulator.start_ticks,
    };
    {
        let mut ledger = replies.ledger();
        let confirmed = ledger.is_confirmed(&bound, now)
            || ask.confirm.as_deref().is_some_and(|nonce| ledger.redeem(nonce, &bound, now));
        if !confirmed {
            let nonce = ledger.mint(bound, now);
            return Ok(Answer { nonce: Some(nonce), ..Answer::refused(Refused::Confirm).at(&resolved) });
        }
    }
    if !pc.keys.ready() {
        return Ok(Answer::refused(Refused::Setup).at(&resolved));
    }
    let entry =
        Entry { replies, phone, session: &ask.session, text: &text, place: &place, resolved: &resolved };
    let mut trail = Trail::default();
    let mut shown = Shown::default();
    let answer = enter(pc, &entry, &mut trail, &mut shown);
    // The title is back and PRIMARY cleared: the answer is decided.
    trail.back = give_back(pc, &shown, answer.outcome);
    Ok(Answer { trail, ..answer.at(&resolved) })
}

/// One reply being entered: who for, what, and where.
struct Entry<'r> {
    replies: &'r Replies,
    phone: &'r str,
    session: &'r str,
    text: &'r str,
    place: &'r Place,
    resolved: &'r Resolved,
}

impl std::fmt::Debug for Entry<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry").field("session", &self.session).finish_non_exhaustive()
    }
}

/// After the confirmation: nobody at the PC, the window and its tab in
/// front and proven, the same process again, then the paste and Enter.
fn enter<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    entry: &Entry<'_>,
    trail: &mut Trail,
    shown: &mut Shown,
) -> Answer {
    let place = entry.place;
    let resolved = entry.resolved;
    // Nobody at the PC: nothing has been brought forward, titled or read yet.
    let Some(listed) = pc.windows.list() else { return Answer::refused(Refused::Setup) };
    let in_chain = |pid: u32| place.chain.iter().any(|a| a.pid == pid);
    let front_pid = listed.iter().find(|w| w.focused).map(|w| w.pid).filter(|pid| in_chain(*pid));
    if let Err(wait) = pc_allows(pc.desk, &listed, front_pid) {
        return Answer { retry_ms: wait.map(in_use_ms), ..Answer::refused(Refused::InUse) };
    }
    // Never brought forward on the lock screen.
    if pc.desk.locked() != Some(false) {
        return Answer::refused(Refused::Locked);
    }
    let Some(tty) = place.tty else { return Answer::refused(Refused::Place) };
    let deadline = pc.desk.now() + BEFORE_PASTE;
    shown.prior = listed.iter().find(|w| w.focused).map(Front::of);
    shown.minimized = listed.iter().filter(|w| w.minimized).map(|w| w.id).collect();

    // The window, and its tab, in front and proven.
    let (front, proven) = match resolved.window {
        Some(id) => {
            trail.proof = "structural";
            let front = Front { id, pid: resolved.emulator.pid, class: resolved.class.clone() };
            if let Err(outcome) = bring_forward(pc, &front, &mut shown.front) {
                return Answer::of(outcome);
            }
            (front, None)
        }
        None => {
            trail.proof = if by_status_file(place) { "title" } else { "title_text" };
            match title_proof(pc, place, resolved, tty, deadline, trail, &mut shown.front) {
                Ok(proven) => (proven.front.clone(), Some(proven)),
                Err(outcome) => return Answer::of(outcome),
            }
        }
    };
    let mark = proven.as_ref().map(|p| p.mark.as_str());

    // The same run of the agent, on the same terminal, still at a prompt:
    // the terminal shown is the one the agent reads.
    match pc.host.place(entry.session) {
        Ok(Found::Place(again)) if same_run(&again, place) => {
            if let Err(reason) = session_allows(&again) {
                return Answer::refused(reason);
            }
        }
        _ => return Answer::refused(Refused::NoProcess),
    }

    // PRIMARY, still in front, the chord.
    if !pc.windows.set_primary(entry.text) {
        return Answer::refused(Refused::Setup);
    }
    let _primary = Primary { windows: pc.windows, text: entry.text };
    if !focused_on(pc.windows, &front, mark) {
        return Answer::failed(Failed::Focus);
    }
    if let Some(back) = proven.as_ref().and_then(|p| p.back.as_ref()) {
        back.keep();
    }
    // Before G7's own keys, which the desk counts as nobody's.
    shown.touched = pc.desk.phone_typing() || pc.desk.free_in() != Some(Duration::ZERO);
    entry.replies.ledger().entered(entry.phone, entry.session, Instant::now());
    if !pc.keys.paste() {
        return Answer::failed(Failed::Input);
    }

    // Settle, then everything that can have changed.
    pc.desk.wait(SETTLE);
    let interrupted = Answer::failed(Failed::Interrupted);
    if !focused_on(pc.windows, &front, mark) || pc.desk.locked() != Some(false) {
        return interrupted;
    }
    match pc.host.place(entry.session) {
        Ok(Found::Place(again)) if same_run(&again, place) && session_allows(&again).is_ok() => {}
        _ => return interrupted,
    }

    // Enter.
    if !pc.keys.enter() {
        return Answer::failed(Failed::Input);
    }
    Answer::of(Outcome::Sent)
}

/// The same run of the agent on the same terminal: a pty freed and reused
/// in between would have another process on it.
fn same_run(again: &Place, place: &Place) -> bool {
    again.pid == place.pid && again.start_ticks == place.start_ticks && again.tty == place.tty
}

/// Brings `front` forward and waits for it to have the focus; then it's
/// `brought`, whatever happens after.
fn bring_forward<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    front: &Front,
    brought: &mut Option<Front>,
) -> Result<(), Outcome> {
    if !pc.windows.activate(front.id) {
        return Err(Outcome::Failed(Failed::Focus));
    }
    let mut waited = Duration::ZERO;
    while !focused_on(pc.windows, front, None) {
        if waited >= FOCUS_WAIT {
            return Err(Outcome::Failed(Failed::Focus));
        }
        pc.desk.wait(FOCUS_POLL);
        waited += FOCUS_POLL;
    }
    *brought = Some(front.clone());
    Ok(())
}

/// Gives the focus back to the window that had it before G7 brought the
/// terminal forward (`plans/move-and-focus.md` §3): after a reply once
/// Enter had time to arrive, at once when nothing was typed, never when
/// text may sit in the agent's box. Only while the PC is unlocked, nobody
/// touched it since before the reply, the terminal still has the focus, and
/// that window is still there, on the terminal's workspace. Once, never
/// retried. The word for the log.
fn give_back<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    shown: &Shown,
    outcome: Outcome,
) -> &'static str {
    let Some(front) = &shown.front else { return "" };
    // The terminal had the focus itself, or nothing listed did.
    let Some(prior) = shown.prior.as_ref().filter(|prior| prior.id != front.id) else { return "" };
    match outcome {
        Outcome::Sent => pc.desk.wait(GIVE_BACK_AFTER),
        // The text may be in the agent's box: the PC's user must see it.
        Outcome::Failed(Failed::Interrupted | Failed::Input) => return "kept",
        Outcome::Ready | Outcome::Refused(_) | Outcome::Failed(Failed::Focus) => {}
    }
    if pc.desk.locked() != Some(false) {
        return "kept";
    }
    // Someone back at the PC may be typing into the terminal now.
    if shown.touched || pc.desk.phone_typing() || pc.desk.free_in() != Some(Duration::ZERO) {
        return "kept";
    }
    let Some(listed) = pc.windows.list() else { return "kept" };
    // Moved by someone or something else: left where it is.
    let Some(front_now) = listed.iter().find(|w| front.is(w) && w.focused) else { return "kept" };
    let Some(prior_now) = listed.iter().find(|w| prior.is(w)) else { return "gone" };
    // Giving it back would switch workspaces (not tried with the owner, S10).
    if prior_now.workspace.is_none() || prior_now.workspace != front_now.workspace {
        return "kept";
    }
    if !pc.windows.activate(prior.id) {
        return "failed";
    }
    let mut waited = Duration::ZERO;
    while !focused_on(pc.windows, prior, None) {
        if waited >= BACK_WAIT {
            return "failed";
        }
        pc.desk.wait(FOCUS_POLL);
        waited += FOCUS_POLL;
    }
    if shown.minimized.contains(&front.id) {
        pc.windows.minimize(front.id);
    }
    "given"
}

/// The title proof: a one-time title on the session's terminal, the window
/// or tab showing it brought forward, and, for a session found by its
/// command line, its newest text on the screen. Past `deadline`, the
/// refusal of the step it's in.
fn title_proof<'a, H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'a, H, W, K, D>,
    place: &Place,
    resolved: &Resolved,
    tty: u32,
    deadline: Instant,
    trail: &mut Trail,
    brought: &mut Option<Front>,
) -> Result<Proven<'a, W>, Outcome> {
    let refused = Outcome::Refused;
    let pid = resolved.emulator.pid;
    let route = resolved.terminal.tabs;

    // The title, and where it shows. Once more with a new one when it
    // showed nowhere: the agent may have set its own title just then.
    let mut second = false;
    let (titled, mark, seen) = loop {
        let mark = new_mark();
        if !pc.windows.title_mark(tty, &mark) {
            return Err(refused(Refused::Unproven));
        }
        let titled = Titled { windows: pc.windows, tty };
        match seen_where(pc, pid, &mark, route, deadline) {
            Seen::Nowhere if !second && pc.desk.now() <= deadline => second = true,
            Seen::Nowhere => return Err(refused(Refused::Unproven)),
            Seen::Several => return Err(refused(Refused::Ambiguous)),
            seen => break (titled, mark, seen),
        }
    };

    // Its window forward, and its tab selected. G7 moves only to the tab it
    // knows has the title; it never steps through tabs to look.
    let mut back = None;
    let front = match seen {
        Seen::Window(window) => {
            trail.tab = "front";
            let front = Front { id: window.id, pid, class: window.class };
            bring_forward(pc, &front, brought)?;
            front
        }
        Seen::Tab(spot) => {
            if spot.tabs > MAX_TABS {
                return Err(refused(Refused::Tab));
            }
            let window = spot_window(pc.windows, pid, &spot)?;
            let front = Front { id: window.id, pid, class: window.class };
            bring_forward(pc, &front, brought)?;
            if spot.at == spot.selected {
                trail.tab = "front";
            } else {
                // Armed first: a switch that stopped half-way goes back too.
                let going_back = back.insert(Back {
                    windows: pc.windows,
                    pid,
                    mark: mark.clone(),
                    at: spot.selected,
                    route,
                    armed: std::cell::Cell::new(true),
                });
                let before = pc.windows.select_tab(pid, &mark, route).map_err(|_| refused(Refused::Tab))?;
                going_back.at = before;
                trail.tab = "switched";
                trail.steps = spot.at.abs_diff(before);
                if pc.desk.now() > deadline {
                    return Err(refused(Refused::Tab));
                }
            }
            front
        }
        Seen::Several | Seen::Nowhere => return Err(refused(Refused::Unproven)),
    };

    // The gate: the window in front shows the title, so its selected tab is
    // the session's terminal.
    if pc.desk.locked() != Some(false) {
        return Err(refused(Refused::Locked));
    }
    let not_shown = refused(if back.is_some() { Refused::Tab } else { Refused::Unproven });
    let mut waited = Duration::ZERO;
    while !focused_on(pc.windows, &front, Some(&mark)) {
        if waited >= TAB_WAIT || pc.desk.now() > deadline {
            return Err(not_shown);
        }
        pc.desk.wait(FOCUS_POLL);
        waited += FOCUS_POLL;
    }

    // A process found by its command line may have switched sessions inside
    // (Codex's `/resume`): the terminal must show the session's newest text.
    if !by_status_file(place) {
        if pc.desk.now() > deadline {
            return Err(refused(Refused::Unproven));
        }
        match pc.windows.terminal_text(pid) {
            Some(screen) if shows_a_mark(&screen, &place.marks) => {}
            Some(_) => return Err(refused(Refused::Unproven)),
            None => return Err(refused(Refused::Ambiguous)),
        }
    }
    Ok(Proven { front, mark, back, _titled: titled })
}

/// Where the title `mark` shows: on the terminal's windows, looked at for
/// [`TITLE_WAIT`] (a window's title is its selected tab's), else on one of
/// their tabs.
fn seen_where<H: Host, W: Windows, K: Keys, D: Desk>(
    pc: &Pc<'_, H, W, K, D>,
    pid: u32,
    mark: &str,
    route: TabRoute,
    deadline: Instant,
) -> Seen {
    let mut waited = Duration::ZERO;
    loop {
        let mut showing: Vec<Win> = pc
            .windows
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|w| w.pid == pid && w.normal && w.title.contains(mark))
            .collect();
        match showing.len() {
            0 => {}
            1 => return Seen::Window(showing.remove(0)),
            _ => return Seen::Several,
        }
        if pc.desk.now() > deadline {
            return Seen::Nowhere;
        }
        if waited >= TITLE_WAIT {
            break;
        }
        pc.desk.wait(FOCUS_POLL);
        waited += FOCUS_POLL;
    }
    match pc.windows.tab_titled(pid, mark, route) {
        Some(mut spots) if spots.len() == 1 => Seen::Tab(spots.remove(0)),
        Some(spots) if spots.len() > 1 => Seen::Several,
        _ => Seen::Nowhere,
    }
}

/// The window a tab is in: the terminal's only window, else the one whose
/// title is that of the tab's window.
fn spot_window<W: Windows>(windows: &W, pid: u32, spot: &TabSpot) -> Result<Win, Outcome> {
    let listed = windows.list().ok_or(Outcome::Refused(Refused::Setup))?;
    let mut own: Vec<Win> = listed.into_iter().filter(|w| w.pid == pid && w.normal).collect();
    if own.is_empty() {
        return Err(Outcome::Refused(Refused::NoWindow));
    }
    if own.len() > 1 {
        let title = cut(&spot.frame_title, WINDOW_TITLE_BYTES);
        own.retain(|w| w.title == title);
    }
    match own.len() {
        1 => Ok(own.remove(0)),
        _ => Err(Outcome::Refused(Refused::Ambiguous)),
    }
}
