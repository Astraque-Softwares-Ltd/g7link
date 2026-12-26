// SPDX-License-Identifier: GPL-3.0-or-later
//! The recorder's own question what to record, asked on a picture of the
//! screen: which part of it, or which of the windows or screens on it. The
//! picture stays in memory, and is gone with the answer.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Sender, channel},
    },
    time::Duration,
};

use crate::sys::picture::{Area, Still};

use super::{change_state, lock};

/// Smaller than this, encoders may refuse it.
pub(crate) const LEAST: u32 = 64;
/// How long the recorder's own windows take to be gone from the screen.
pub(super) const GONE: Duration = Duration::from_millis(400);

/// Something that can be recorded, and where it is on the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) name: String,
    pub(crate) area: Area,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Offer {
    /// Any part of the picture, beginning with this one.
    Part(Option<Area>),
    /// One of these. Where two overlap, the first is in front.
    OneOf(Vec<Spot>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Part(Area),
    One(usize),
}

/// What the user is asked now.
#[derive(Debug, Clone, Default)]
pub(crate) enum Question {
    #[default]
    None,
    /// In a moment: the recorder's windows go away for the picture.
    Coming,
    Asked {
        /// Another one each time.
        number: u32,
        still: Arc<Still>,
        offer: Offer,
    },
    /// The recording begins, and the windows stay away.
    Answered,
}

/// Who asks the user, or a test.
pub(crate) trait Choose {
    /// Gets the recorder's own windows out of the picture. Takes a moment.
    fn clear(&self);
    /// Waits for the user; `None` if they'd rather not.
    fn choose(&self, still: Still, offer: Offer) -> Option<Answer>;
}

static WAITING: Mutex<Option<Sender<Option<Answer>>>> = Mutex::new(None);
/// The user gave up before there was a question.
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

/// Another recording begins, with questions of its own.
pub(super) fn begin() {
    GIVEN_UP.store(false, Ordering::Relaxed);
}

/// Asks in the recorder's own window.
pub(super) struct Picker;

impl Choose for Picker {
    fn clear(&self) {
        change_state(|state| state.question = Question::Coming);
        std::thread::sleep(GONE);
    }

    fn choose(&self, still: Still, offer: Offer) -> Option<Answer> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let whole = Area::whole(still.width, still.height);
        let (answer, answered) = channel();
        *lock(&WAITING) = Some(answer);
        if GIVEN_UP.load(Ordering::Relaxed) {
            lock(&WAITING).take();
            return None;
        }
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let asked = Question::Asked { number, still: Arc::new(still), offer: offer.clone() };
        change_state(|state| state.question = asked);
        let answer = answered.recv().ok().flatten();
        change_state(|state| state.question = Question::Answered);
        answer.and_then(|answer| sound(answer, whole, &offer))
    }
}

/// The answer, if it's one to this question.
fn sound(answer: Answer, whole: Area, offer: &Offer) -> Option<Answer> {
    match (answer, offer) {
        (Answer::Part(area), Offer::Part(_)) => fit(area, whole).map(Answer::Part),
        (Answer::One(n), Offer::OneOf(spots)) => (n < spots.len()).then_some(answer),
        _ => None,
    }
}

/// The part of the screen that can be recorded: inside it, of an even size,
/// and not too small.
pub(crate) fn fit(area: Area, whole: Area) -> Option<Area> {
    let Area { x, y, width, height } = area.within(whole)?;
    let (width, height) = (width & !1, height & !1);
    (width >= LEAST && height >= LEAST).then_some(Area { x, y, width, height })
}

/// The user's answer, `None` for none.
pub(crate) fn answer(answer: Option<Answer>) {
    if answer.is_none() {
        GIVEN_UP.store(true, Ordering::Relaxed);
    }
    if let Some(waiting) = lock(&WAITING).take() {
        let _ = waiting.send(answer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_to_the_question_counts() {
        let area = |x, y, width, height| Area { x, y, width, height };
        let whole = Area::whole(1920, 1080);
        assert_eq!(fit(area(10, 20, 641, 481), whole), Some(area(10, 20, 640, 480)));
        assert_eq!(fit(area(1800, 1000, 500, 500), whole), Some(area(1800, 1000, 120, 80)));
        assert_eq!(fit(area(1900, 0, 500, 500), whole), None, "20 pixels are left");
        assert_eq!(fit(area(3000, 0, 500, 500), whole), None);

        let part = Answer::Part(area(0, 0, 100, 100));
        let window = Spot { name: "Editor".into(), area: whole };
        let windows = Offer::OneOf(vec![window.clone(), window]);
        assert_eq!(sound(part, whole, &Offer::Part(None)), Some(part));
        assert_eq!(sound(part, whole, &windows), None);
        assert_eq!(sound(Answer::One(1), whole, &windows), Some(Answer::One(1)));
        assert_eq!(sound(Answer::One(2), whole, &windows), None);
        assert_eq!(sound(Answer::One(0), whole, &Offer::Part(None)), None);
    }
}
