// SPDX-License-Identifier: MPL-2.0
//! The composer's `@` and `/`.

use g7_agents_render as render;

// ---- The composer's `@` and `/` ----

/// What the text at the cursor asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AgentTriggerKind {
    /// An `@` at the start of the text or after a space: files of the
    /// folder (`agent_files` with `query`).
    Mention,
    /// A `/` as the text's first character: a command (`agent_commands`,
    /// filtered by `query`).
    Slash,
}

/// A trigger at the cursor: `start` is where its `@` or `/` is, in UTF-16
/// units; `query` what follows it up to the cursor.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentTrigger {
    pub kind: AgentTriggerKind,
    pub start: u32,
    pub query: String,
}

quiet_debug!(AgentTrigger { kind, start });

/// The text after a pick, and where the cursor goes (UTF-16 units).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentTriggerApplied {
    pub text: String,
    pub cursor: u32,
}

quiet_debug!(AgentTriggerApplied { cursor });

/// An `@path` in the text, for a chip: from `start`, `length` UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AgentMention {
    pub start: u32,
    pub length: u32,
}

impl From<render::Trigger> for AgentTrigger {
    fn from(t: render::Trigger) -> Self {
        let kind = match t.kind {
            render::TriggerKind::Mention => AgentTriggerKind::Mention,
            render::TriggerKind::Slash => AgentTriggerKind::Slash,
        };
        AgentTrigger { kind, start: t.start, query: t.query }
    }
}

/// The trigger at `cursor` (UTF-16 units) in the composer's `text`, if any:
/// call it on each change, and open or close the `@` or `/` list.
#[uniffi::export]
pub fn agent_trigger(text: String, cursor: u32) -> Option<AgentTrigger> {
    render::trigger(&text, cursor).map(Into::into)
}

/// `text` with `trigger`'s run up to `cursor` replaced by the pick
/// (`insert`: a path relative to the folder, or a command's name, bare), and
/// where the cursor goes. A path with spaces is written `@"the path"`; a
/// directory (ending in `/`) leaves the cursor after it so the list opens again.
#[uniffi::export]
pub fn agent_trigger_apply(
    text: String,
    trigger: AgentTrigger,
    cursor: u32,
    insert: String,
) -> AgentTriggerApplied {
    let kind = match trigger.kind {
        AgentTriggerKind::Mention => render::TriggerKind::Mention,
        AgentTriggerKind::Slash => render::TriggerKind::Slash,
    };
    let trigger = render::Trigger { kind, start: trigger.start, query: trigger.query };
    let (text, cursor) = render::apply(&text, &trigger, cursor, &insert);
    AgentTriggerApplied { text, cursor }
}

/// The `@path` mentions of `text`, in order, for chips.
#[uniffi::export]
pub fn agent_mentions(text: String) -> Vec<AgentMention> {
    render::mentions(&text).into_iter().map(|(start, length)| AgentMention { start, length }).collect()
}
