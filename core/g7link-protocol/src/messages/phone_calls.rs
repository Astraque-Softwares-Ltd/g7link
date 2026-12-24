// SPDX-License-Identifier: MPL-2.0
//! Calls (docs/protocol/calls.md).

use serde::{Deserialize, Serialize};

// ---- Calls (docs/protocol/calls.md) ----

pub mod calls {
    /// Offered by phones that report their calls.
    pub const STATE: &str = "call.state";
    /// Offered by phones that answer and decline calls when a PC asks.
    pub const CONTROL: &str = "call.control";
    /// Offered by PCs that show calls.
    pub const SHOW: &str = "call.show";
    /// Offered by phones that control a call in progress (mute, speaker,
    /// hold, keypad) when a PC asks.
    pub const IN_CALL: &str = "call.incall";
    /// Offered by phones that list recent calls from the call log.
    pub const LOG: &str = "call.log";
    /// Offered by phones that place calls (or open the dialer) when a PC asks.
    pub const DIAL: &str = "call.dial";
    /// Offered by phones that list their SIMs (`call.sims`) and dial on the
    /// one a PC picks (`call.dial`'s `sim`).
    pub const SIMS: &str = "call.sims";
    /// Most SIMs (phone accounts that place calls) in one answer.
    pub const MAX_SIMS: usize = 8;
    /// A caller's photo: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 64 * 1024;
    /// A contact's photo on a call log entry: a JPEG of at most this many bytes.
    pub const MAX_LOG_PHOTO_BYTES: usize = 16 * 1024;
    /// Most call log entries in one answer.
    pub const MAX_LOG_PAGE: u32 = 100;
    pub const MAX_ID_BYTES: usize = 64;
    pub const MAX_TEXT_BYTES: usize = 256;

    pub const RINGING: &str = "ringing";
    pub const ACTIVE: &str = "active";
    pub const ENDED: &str = "ended";

    pub const DIR_INCOMING: &str = "incoming";
    pub const DIR_OUTGOING: &str = "outgoing";
    pub const DIR_MISSED: &str = "missed";
    pub const DIR_REJECTED: &str = "rejected";

    pub const ANSWER: &str = "answer";
    pub const DECLINE: &str = "decline";
    pub const SILENCE: &str = "silence";
    pub const MUTE: &str = "mute";
    pub const UNMUTE: &str = "unmute";
    pub const SPEAKER: &str = "speaker";
    pub const EARPIECE: &str = "earpiece";
    pub const HOLD: &str = "hold";
    pub const UNHOLD: &str = "unhold";
    /// A keypad tone: `digit` is one of `0`-`9`, `*`, `#`.
    pub const DTMF: &str = "dtmf";
    pub const VOLUME_UP: &str = "volume_up";
    pub const VOLUME_DOWN: &str = "volume_down";
}

/// A call in progress, as the phone controls it (with `call.incall`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallControls {
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub speaker: bool,
    #[serde(default)]
    pub held: bool,
    /// The call can be put on hold.
    #[serde(default)]
    pub can_hold: bool,
}

/// Body of `call.state`: a call on the phone started ringing, was
/// answered, or ended.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallState {
    /// The phone's ID for this call, the same in each of its messages.
    pub id: String,
    /// `ringing`, `active` or `ended`.
    pub state: String,
    /// Incoming (false: the phone's user made the call).
    #[serde(default = "yes")]
    pub incoming: bool,
    /// The caller's number, when the phone knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// The contact's name, when the number is a contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The contact's photo (JPEG), with `ringing` only.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
    /// With `ended`: it rang and nobody answered.
    #[serde(default)]
    pub missed: bool,
    /// With `active`: when it was answered, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// With `active`, when the phone controls the call: its mute, speaker
    /// and hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<CallControls>,
}

pub(super) fn yes() -> bool {
    true
}

/// Never prints the number, name or photo (protocol v1 §11).
impl std::fmt::Debug for CallState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallState")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("incoming", &self.incoming)
            .field("missed", &self.missed)
            .finish_non_exhaustive()
    }
}

impl CallState {
    pub fn is_valid(&self) -> bool {
        let text_ok = |t: &Option<String>| t.as_ref().is_none_or(|t| t.len() <= calls::MAX_TEXT_BYTES);
        (1..=calls::MAX_ID_BYTES).contains(&self.id.len())
            && [calls::RINGING, calls::ACTIVE, calls::ENDED].contains(&self.state.as_str())
            && text_ok(&self.number)
            && text_ok(&self.name)
            && self.photo.as_ref().is_none_or(|p| p.len() <= calls::MAX_PHOTO_BYTES)
    }
}

/// Body of `call.action`: answer, decline or silence a ringing call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallAction {
    pub id: String,
    pub action: String,
    /// With `dtmf`: the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digit: Option<String>,
}

/// Whether `digit` is a keypad key (`0`-`9`, `*`, `#`).
pub fn is_dtmf_digit(digit: &str) -> bool {
    digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit() || c == '*' || c == '#')
}

/// One call in the phone's call history (`call.log`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogEntry {
    pub id: String,
    /// Who called, or who was called (empty when withheld).
    #[serde(default)]
    pub number: String,
    /// The contact's name, when the number is a contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `incoming`, `outgoing`, `missed` or `rejected`.
    pub direction: String,
    /// When the call started, in Unix milliseconds.
    pub date: i64,
    /// Seconds on the call (`0` when missed or not answered).
    #[serde(default)]
    pub duration: u32,
    /// The contact's photo (JPEG, at most 16 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints the number, name or photo (protocol v1 §11).
impl std::fmt::Debug for CallLogEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallLogEntry")
            .field("id", &self.id)
            .field("direction", &self.direction)
            .field("duration", &self.duration)
            .finish_non_exhaustive()
    }
}

/// Body of `call.log`: recent calls before `before` (Unix milliseconds; the
/// latest when missing), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    pub limit: u32,
}

/// Answer to `call.log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLog {
    pub entries: Vec<CallLogEntry>,
}

/// Body of `call.log.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogChanged {}

/// Body of `call.dial`: ask the phone to call `number`, on the SIM `sim`
/// (an `id` from `call.sims`) when given. Phones from before `sim` ignore it
/// and use their own default.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallDial {
    pub number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim: Option<String>,
}

/// Never prints the number (protocol v1 §11).
impl std::fmt::Debug for CallDial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallDial").field("bytes", &self.number.len()).field("sim", &self.sim).finish()
    }
}

impl CallDial {
    pub fn is_valid(&self) -> bool {
        !self.number.trim().is_empty()
            && self.number.len() <= calls::MAX_TEXT_BYTES
            && !self.number.chars().any(char::is_control)
            && self.sim.as_deref().is_none_or(is_valid_sim_id)
    }
}

fn is_valid_sim_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= calls::MAX_ID_BYTES && !id.chars().any(char::is_control)
}

/// One way the phone places calls (`call.sims`): a SIM, or a calling app
/// such as a SIP account. `label` is what Android shows ("SIM 1 · Airtel").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSim {
    pub id: String,
    pub label: String,
}

/// Answer to `call.sims` (an empty body asks): the phone's SIMs, and the
/// one it uses without asking, if it has one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSims {
    pub sims: Vec<CallSim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

impl CallSims {
    pub fn is_valid(&self) -> bool {
        self.sims.len() <= calls::MAX_SIMS
            && self.sims.iter().all(|s| {
                is_valid_sim_id(&s.id)
                    && s.label.len() <= calls::MAX_TEXT_BYTES
                    && !s.label.chars().any(char::is_control)
            })
            && self.default.as_deref().is_none_or(|d| self.sims.iter().any(|s| s.id == d))
    }
}
