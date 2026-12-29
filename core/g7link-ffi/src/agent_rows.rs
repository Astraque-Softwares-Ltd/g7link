// SPDX-License-Identifier: MPL-2.0
//! An agent thread as rows for the app to draw (`g7-agents-render`), with
//! the typing guard and the diff reader the approvals dock uses.
//!
//! The rows carry no sentences: labels, statuses and times are data the app
//! turns into its own translated words. No `Debug` here prints agent text
//! (protocol v1 §11).

/// `Debug` for a record that prints only the fields named, never its text.
macro_rules! quiet_debug {
    ($ty:ident { $($field:ident),* }) => {
        impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($ty))$(.field(stringify!($field), &self.$field))*.finish_non_exhaustive()
            }
        }
    };
}

mod diff;
mod left_out;
mod markdown;
mod rows;
mod rows_from_render;
#[cfg(test)]
mod tests;
mod timeline;
mod triggers;
mod typing_guard;

pub use diff::{
    AgentDiffDoc, AgentDiffFile, AgentDiffKind, AgentDiffMark, AgentDiffNote, AgentDiffRow, agent_diff,
};
pub use left_out::{AgentKept, AgentLeftFile, AgentLeftOut, agent_items_meet, agent_items_shorten};
pub use markdown::{
    AgentAlertKind, AgentAlign, AgentBlock, AgentBlockKind, AgentCell, AgentCodeLine, AgentLink, AgentMarker,
    AgentSpan, AgentStyle, AgentTable, AgentTok, AgentTokClass, agent_speakable,
};
pub use rows::{
    AgentAct, AgentActs, AgentChangesNote, AgentCheckpointWhy, AgentClause, AgentDetailOf, AgentFileStat,
    AgentLiveLabel, AgentMark, AgentMarkKind, AgentQuestionState, AgentRow, AgentRowKind, AgentRowStatus,
    AgentStreaming, AgentSummary, AgentToolLabel,
};
pub use timeline::AgentTimeline;
pub use triggers::{
    AgentMention, AgentTrigger, AgentTriggerApplied, AgentTriggerKind, agent_mentions, agent_trigger,
    agent_trigger_apply,
};
pub use typing_guard::AgentTypingGuard;

fn unix_ms(ms: i64) -> u64 {
    u64::try_from(ms).unwrap_or(0)
}

fn signed_ms(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}
