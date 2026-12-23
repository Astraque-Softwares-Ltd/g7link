// SPDX-License-Identifier: MPL-2.0
//! What a folder's list may hold (§X3.1), and who may ask for a run (§X3.4).

use std::collections::HashSet;

use serde_json::json;

use super::{PHONE_OFF, PHONE_SCRIPTS_OFF};
use crate::api::*;
use crate::host::source::DONE_ON_LINK;
use crate::host::threads::{err, random_hex};

// ---- A folder's list (§X3.1) ----

/// Why `folders.set`'s scripts were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    Name,
    Command,
    Duplicate,
    Many,
}

impl Bad {
    /// Its `data.reason`.
    pub fn word(self) -> &'static str {
        match self {
            Bad::Name => "name",
            Bad::Command => "command",
            Bad::Duplicate => "duplicate",
            Bad::Many => "many",
        }
    }

    pub(super) fn message(self) -> &'static str {
        match self {
            Bad::Name => "Give it a name of up to 40 bytes.",
            Bad::Command => "Type the command on one line, up to 1024 bytes.",
            Bad::Duplicate => "A script with that name exists.",
            Bad::Many => "Up to 12 scripts.",
        }
    }

    pub fn refusal(self) -> RpcError {
        refusal(ErrorCode::BadRequest, self.word(), self.message())
    }
}

/// A name as kept: 1 to [`MAX_SCRIPT_NAME`] bytes, trimmed, no control or
/// direction character.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SCRIPT_NAME
        && name.trim() == name
        && !name.chars().any(|c| c.is_control() || is_stripped_char(c))
}

/// A command as kept: 1 to [`MAX_SCRIPT_COMMAND`] bytes, trimmed, one line.
/// Nothing else is looked at: it is the user's own shell line.
pub fn command_ok(command: &str) -> bool {
    !command.is_empty()
        && command.len() <= MAX_SCRIPT_COMMAND
        && command.trim() == command
        && !command.contains(['\n', '\r', '\0'])
}

/// A stored folder's scripts as the host keeps them: each in bounds, each id
/// and name once, at most [`MAX_SCRIPTS`].
pub fn loaded(scripts: Vec<Script>) -> Vec<Script> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    scripts
        .into_iter()
        .filter(|s| is_valid_script_id(&s.id) && name_ok(&s.name) && command_ok(&s.command))
        .filter(|s| ids.insert(s.id.clone()) && names.insert(s.name.to_lowercase()))
        .take(MAX_SCRIPTS)
        .collect()
}

/// The list `folders.set` asks for, in its order: names and commands
/// trimmed; an entry whose `id` is one of `old`'s keeps it, any other gets a
/// new one.
pub fn wanted(wanted: Vec<ScriptWanted>, old: &[Script]) -> Result<Vec<Script>, Bad> {
    if wanted.len() > MAX_SCRIPTS {
        return Err(Bad::Many);
    }
    let mut names = HashSet::new();
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(wanted.len());
    let mut fresh = Vec::new();
    for want in wanted {
        let name = want.name.trim();
        if !name_ok(name) {
            return Err(Bad::Name);
        }
        let command = want.command.trim();
        if !command_ok(command) {
            return Err(Bad::Command);
        }
        if !names.insert(name.to_lowercase()) {
            return Err(Bad::Duplicate);
        }
        let id = want.id.filter(|id| old.iter().any(|s| s.id == *id) && !taken.contains(id));
        if let Some(id) = &id {
            taken.insert(id.clone());
        } else {
            fresh.push(out.len());
        }
        out.push(Script { id: id.unwrap_or_default(), name: name.to_owned(), command: command.to_owned() });
    }
    for at in fresh {
        let id = loop {
            let id = format!("s{}", random_hex(SCRIPT_ID_HEX / 2));
            if !taken.contains(&id) && !old.iter().any(|s| s.id == id) {
                break id;
            }
        };
        taken.insert(id.clone());
        out[at].id = id;
    }
    Ok(out)
}

// ---- Who may ask (§X3.4) ----

/// A request's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Want {
    Run,
    Stop,
    /// `script.runs` and `script.output`.
    Read,
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// "That is done from G7 Link on this PC."
    OnLink,
    /// A phone, and the folder's "Phones can run these" is off.
    PhoneOff,
}

/// Whether a connection of `kind`, asking for a phone (`phone`) or not, may
/// do `want`. `switch`: the folder's "Phones can run these" now;
/// `started_here`: the run is one this phone started. A phone reaches the
/// host only through G7 Link.
pub fn may(
    kind: ClientKind,
    phone: bool,
    want: Want,
    switch: bool,
    started_here: bool,
) -> Result<(), Refused> {
    if matches!(kind, ClientKind::Bridge | ClientKind::Cli) || (phone && kind != ClientKind::Link) {
        return Err(Refused::OnLink);
    }
    if kind == ClientKind::Test && want != Want::Read {
        return Err(Refused::OnLink);
    }
    match want {
        _ if !phone => Ok(()),
        Want::Read => Ok(()),
        Want::Run if switch => Ok(()),
        Want::Stop if switch || started_here => Ok(()),
        Want::Run | Want::Stop => Err(Refused::PhoneOff),
    }
}

pub(super) fn refused(why: Refused) -> RpcError {
    match why {
        Refused::OnLink => err(ErrorCode::Denied, DONE_ON_LINK),
        Refused::PhoneOff => refusal(ErrorCode::Denied, PHONE_SCRIPTS_OFF, PHONE_OFF),
    }
}

pub(super) fn refusal(code: ErrorCode, reason: &str, message: &str) -> RpcError {
    RpcError { data: Some(json!({ "reason": reason })), ..RpcError::new(code, message) }
}

/// `by`, checked: whether it is a phone's. A phone's names its device.
pub(super) fn phone_of(by: Option<&Origin>) -> Result<bool, RpcError> {
    match by {
        Some(b) if !b.is_valid() => Err(err(ErrorCode::BadRequest, "Bad origin.")),
        Some(b) if b.kind == OriginKind::Phone && b.device_id.as_deref().is_none_or(str::is_empty) => {
            Err(err(ErrorCode::BadRequest, "Bad origin."))
        }
        Some(b) => Ok(b.kind == OriginKind::Phone),
        None => Ok(false),
    }
}
