// SPDX-License-Identifier: MPL-2.0
//! What an agent asked for, checked.

use serde_json::Value;

use super::{SCROLL, Seen};
use crate::api::*;

/// What an agent asked for, checked.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Wanted {
    Open(String),
    Do(PhoneAction),
    Tap {
        at: At,
        long: bool,
    },
    Scroll {
        /// What to scroll; the middle of the app without it.
        at: Option<At>,
        dx: f64,
        dy: f64,
    },
    Log,
    Close,
}

/// A place on the last picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum At {
    /// A number of the list that came with it.
    Number(usize),
    Pixels(f64, f64),
}

impl At {
    /// As fractions of the picture.
    pub(super) fn place(self, seen: &Seen) -> Result<(f64, f64), String> {
        match self {
            At::Number(number) => seen.middle(number),
            At::Pixels(x, y) => {
                let (w, h) = seen.size;
                let (x, y) = (x / f64::from(w.max(1)), y / f64::from(h.max(1)));
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    Ok((x, y))
                } else {
                    Err(format!("That's outside the picture, which is {w} by {h} pixels."))
                }
            }
        }
    }
}

pub(super) fn wanted(tool: &str, input: &Value) -> Result<Wanted, &'static str> {
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let pixel = |key: &str| input.get(key).and_then(Value::as_f64).filter(|n| n.is_finite());
    let at = || match input.get("number").and_then(Value::as_u64) {
        Some(n) => Some(At::Number(usize::try_from(n).unwrap_or(usize::MAX))),
        None => Some(At::Pixels(pixel("x")?, pixel("y")?)),
    };
    match tool {
        "phone_open" => {
            let app = clean_cut(text("app").unwrap_or_default().trim(), MAX_PHONE_APP).0;
            if app.is_empty() { Err("Say which app, by its name or package.") } else { Ok(Wanted::Open(app)) }
        }
        "phone_look" => Ok(Wanted::Do(PhoneAction::Look)),
        "phone_tap" => match at() {
            Some(at) => {
                Ok(Wanted::Tap { at, long: input.get("long").and_then(Value::as_bool).unwrap_or(false) })
            }
            None => Err("Say where: a number from the last list, or x and y in pixels of the last picture."),
        },
        "phone_type" => match text("text") {
            Some(t) if !t.is_empty() && t.len() <= MAX_PHONE_TEXT => {
                Ok(Wanted::Do(PhoneAction::Type { text: t.to_owned() }))
            }
            _ => Err("Give the text to type, up to 4,000 bytes."),
        },
        "phone_scroll" => {
            let (dx, dy) = match text("direction") {
                Some("down") => (0.0, SCROLL),
                Some("up") => (0.0, -SCROLL),
                Some("right") => (SCROLL, 0.0),
                Some("left") => (-SCROLL, 0.0),
                _ => return Err("The direction is up, down, left or right."),
            };
            Ok(Wanted::Scroll { at: at(), dx, dy })
        }
        "phone_back" => Ok(Wanted::Do(PhoneAction::Back)),
        "phone_log" => Ok(Wanted::Log),
        "phone_close" => Ok(Wanted::Close),
        _ => Err("There is no such phone tool."),
    }
}
