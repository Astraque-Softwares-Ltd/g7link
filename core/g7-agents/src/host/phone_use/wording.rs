// SPDX-License-Identifier: MPL-2.0
//! What the agent and the thread read about it.

use serde_json::Value;

use super::{NO_ANSWER, TOOLS};
use crate::api::*;
use crate::host::claude::MCP_SERVER;

/// What a step is called in the thread: what the agent does, in a few words.
pub fn step_title(tool: &str, input: &Value) -> String {
    let word = |key: &str| clean_cut(input.get(key).and_then(Value::as_str).unwrap_or_default().trim(), 60).0;
    let what = match tool {
        "phone_open" => format!("open {}", word("app")),
        "phone_tap" => match word("target") {
            target if target.is_empty() => "tap".to_owned(),
            target => format!("tap {target}"),
        },
        "phone_type" => format!("type {}", word("text")),
        "phone_scroll" => format!("scroll {}", word("direction")),
        "phone_back" => "go back".to_owned(),
        "phone_log" => "read the app's log".to_owned(),
        "phone_close" => "close the app".to_owned(),
        _ => "look at the app".to_owned(),
    };
    format!("Phone: {what}")
}

/// What a step with an MCP server's tool is called.
pub fn mcp_title(server: &str, tool: &str, input: &Value) -> String {
    if server == MCP_SERVER && TOOLS.contains(&tool) {
        step_title(tool, input)
    } else {
        format!("{server}: {tool}")
    }
}

/// What's on the picture, a line each, as the agent reads it: the app's
/// words quoted and kept to one line.
pub(super) fn list(elements: &[PhoneElement], (w, h): (u16, u16)) -> String {
    let mut text = String::new();
    for (at, element) in elements.iter().enumerate() {
        let line = |s: &str, max: usize| {
            let words: Vec<&str> = s.split_whitespace().collect();
            clean_cut(&words.join(" "), max).0.replace('"', "'")
        };
        let role = line(&element.role, 20);
        text.push_str(&format!("\n{}. {}", at + 1, if role.is_empty() { "item" } else { &role }));
        let name = line(&element.text, MAX_PHONE_ELEMENT_TEXT);
        if !name.is_empty() {
            text.push_str(&format!(" \"{name}\""));
        }
        let state = line(&element.state, 60);
        if !state.is_empty() {
            text.push_str(&format!(" ({state})"));
        }
        let (x, y) = middle(element);
        text.push_str(&format!(" at {:.0}, {:.0}", x * f64::from(w), y * f64::from(h)));
    }
    text
}

/// The middle of an element, within the picture whatever the phone sent.
pub(super) fn middle(e: &PhoneElement) -> (f64, f64) {
    let inside = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
    (inside(e.x + e.w / 2.0), inside(e.y + e.h / 2.0))
}

pub(super) fn said(text: impl Into<String>) -> BridgePhoneResult {
    BridgePhoneResult { text: text.into(), ..BridgePhoneResult::default() }
}

pub(super) fn refused(text: impl Into<String>) -> BridgePhoneResult {
    BridgePhoneResult { error: true, ..said(text) }
}

pub(super) fn why(error: PhoneUseError, app: &str, others: &[String]) -> String {
    match error {
        PhoneUseError::NoPhone => "No phone is connected to this PC. Tell the user.".to_owned(),
        PhoneUseError::NotElevated => {
            "Elevated isn't running on the phone, and apps can't be opened without it. \
                                       Ask the user to start it in G7 Link on the phone."
                .to_owned()
        }
        PhoneUseError::Locked => "The phone is locked. Ask the user to unlock it.".to_owned(),
        PhoneUseError::NoApp => {
            let can = if others.is_empty() {
                "There are none on the phone.".to_owned()
            } else {
                format!("On the phone: {}.", others.join(", "))
            };
            format!(
                "\"{app}\" isn't an app you can open. Only apps the user is building can be: debug builds, \
                 and Expo Go. {can}"
            )
        }
        PhoneUseError::OtherApp => format!(
            "Something else is in front of {app}: a permission request, another app or a system screen. \
             You can't see or touch it. Go back with phone_back, or ask the user to deal with it."
        ),
        PhoneUseError::Closed => format!(
            "{app} isn't open any more. If it crashed, phone_log says why. Open it again with phone_open."
        ),
        PhoneUseError::Update => {
            "G7 Link on the phone is too old for this. Ask the user to update it.".to_owned()
        }
        PhoneUseError::Off => {
            "Agents may not use apps on this phone: it's turned off in G7 Link. Tell the user, who can turn \
             it on in the settings for this PC on the phone, or for the phone on this PC."
                .to_owned()
        }
        PhoneUseError::Failed => NO_ANSWER.to_owned(),
    }
}

/// The last lines of `log` that fit in `max` bytes, whole ones.
pub(super) fn newest(log: &str, max: usize) -> &str {
    if log.len() <= max {
        return log;
    }
    let cut = log.as_bytes().iter().skip(log.len() - max).position(|b| *b == b'\n');
    cut.map_or("", |at| &log[log.len() - max + at + 1..])
}
