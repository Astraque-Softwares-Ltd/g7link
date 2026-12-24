// SPDX-License-Identifier: MPL-2.0
//! Why two devices were apart (`link.report`, `link.bye`).

use serde::{Deserialize, Serialize};

/// Why a paired device was away: `link.report` and `link.bye`.
pub mod link_why {
    /// Capability: sends and takes `link.report` and `link.bye`.
    pub const CAPABILITY: &str = "link.why";
    pub const MAX_CAUSE_BYTES: usize = 32;
    /// `link.bye`: the sender is going to sleep.
    pub const BYE_SLEEP: &str = "sleep";
}

/// Body of `link.report`: the sender's side of the gap between its last
/// session with the receiver and this one. All times are Unix seconds on the
/// sender's clock; the receiver corrects them by `now`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkReport {
    pub now: i64,
    /// When the sender's last session with the receiver ended; absent if it
    /// knows of none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<i64>,
    /// The sender's cause for the gap, as a code about the sender itself; empty
    /// if it has none.
    #[serde(default)]
    pub cause: String,
    /// When this run of the sender's app started.
    #[serde(default)]
    pub run_started: i64,
}

impl LinkReport {
    /// A cause of at most [`link_why::MAX_CAUSE_BYTES`] lowercase ASCII letters
    /// and underscores (or none), and every time given after 1970. A
    /// `run_started` left out reads as 0, so it isn't valid.
    pub fn is_valid(&self) -> bool {
        self.cause.len() <= link_why::MAX_CAUSE_BYTES
            && self.cause.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            && self.now > 0
            && self.down.is_none_or(|down| down > 0)
            && self.run_started > 0
    }
}

/// Body of `link.bye`, answered with `ok`: the sender is about to go away.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkBye {
    /// [`link_why::BYE_SLEEP`]; the receiver ignores anything else.
    #[serde(default)]
    pub why: String,
}
