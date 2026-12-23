// SPDX-License-Identifier: MPL-2.0
//! An app on the phone, used by an agent.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::AgentId;
use super::fields::is_false;

// ---- An app on the phone, for an agent ----

/// What an agent does with an app on the phone. Places are fractions of the
/// app's picture: 0 at the left or top, 1 at the right or bottom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PhoneAction {
    /// Finds the phone and the app, opens nothing: the answer has `target`.
    Find {
        app: String,
    },
    /// Opens the app the user allowed, on a display of its own.
    Open {
        device_id: String,
        package: String,
        name: String,
    },
    Look,
    Tap {
        x: f64,
        y: f64,
        long: bool,
    },
    Type {
        text: String,
    },
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Back,
    /// The app's own log, also after it closed: the answer has `log`.
    Log {
        device_id: String,
        package: String,
    },
    /// Closes the app. From the agent: once the user doesn't have it, answered
    /// with `closed`. From the host, when the thread's agent ended or the user
    /// stopped it: at once, and nothing waits for the answer.
    Close,
}

/// The `ui.phone` event, to one G7 Link connection that said
/// [`cap::PHONE_USE`]: the thread's agent does this, answered with
/// `ui.phone.done`. Only [`PhoneAction::Find`] comes before the user allowed
/// the app for this thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhoneUseEvent {
    /// [`PHONE_USE_REQUEST_LEN`] lowercase hex digits, issued by the host.
    pub request: String,
    pub thread_id: String,
    pub agent: AgentId,
    pub action: PhoneAction,
}

/// The `ui.phone.cancel` event: the host no longer waits for this request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneUseCancelEvent {
    pub request: String,
}

/// The app an agent asked for, as the phone names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneTarget {
    pub device_id: String,
    pub device_name: String,
    pub package: String,
    pub name: String,
}

/// Why a phone action didn't happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneUseError {
    /// No phone is connected.
    NoPhone,
    /// Elevated isn't running on it.
    NotElevated,
    Locked,
    /// No such app, or not one its user is building.
    NoApp,
    /// Something other than the app is in front: the user's to deal with.
    OtherApp,
    /// The app isn't open any more.
    Closed,
    /// The phone's G7 Link is older than this.
    Update,
    /// Agents may not use apps on that phone: a switch, on it or on the PC.
    Off,
    /// A word a newer G7 Link sends, or anything else that failed.
    #[serde(other)]
    Failed,
}

/// Something on the app's picture an agent can tap or read, as Android's
/// accessibility service describes it. Places are fractions of the picture.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PhoneElement {
    /// "button", "field", "text"…
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// "checked", "focused", "disabled"…, separated by ", ".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// `ui.phone.done` (G7 Link, on the connection the request went to):
/// `error`, or `target` for [`PhoneAction::Find`], `log` for
/// [`PhoneAction::Log`], or `image` for the rest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPhoneDoneParams {
    pub request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<PhoneTarget>,
    /// A pending image G7 Link added (`image.add_path`): the app's picture
    /// after the action. The host reads it once and drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// With `image`: what's on it, in the app's own order. Empty when Android doesn't say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<PhoneElement>,
    /// With `image`: the user had the app since the agent asked and gave it
    /// back, so this is how they left it, perhaps without the action.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub given_back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PhoneUseError>,
    /// With [`PhoneUseError::NoApp`]: the names of the apps it could be.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
}

/// `ui.phone.stop` (G7 Link): the user stopped the thread's agent, or closed
/// the app's window. It must ask again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPhoneStopParams {
    pub thread_id: String,
}

/// `ui.phone.hold` (G7 Link, on the connection the request went to): the user
/// took the app over, so `request` is answered once they give it back, or the
/// app closes. The host waits as long as for an approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPhoneHoldParams {
    pub request: String,
}

/// A phone tool the agent called, as it called it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgePhoneParams {
    pub tool: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub tool_use_id: String,
}

/// What the agent reads: text, and the app's picture (base64).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgePhoneResult {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub error: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}
