// SPDX-License-Identifier: GPL-3.0-or-later
//! The open view's rows as the Agents page's list model shows them: each
//! `g7_agents_render::Row` flattened into role values, and the changes that
//! turn the rows on screen into new ones, by key.
//!
//! Agent text reaches QML in two forms only: as plain text (shown with
//! `Text.PlainText`), and inside `Text.StyledText` markup built here, where
//! every character of the text is escaped first and the only tags are the
//! ones `markup` writes (`<b>`, `<i>`, `<s>`, `<font color>`, `<a href="N">`
//! with `N` a number, `<br>`). A link's target never enters the markup: the
//! page asks for it by its number ([`ModelRow::link`]).

mod build;
mod markup;
mod ops;
#[cfg(test)]
mod tests;
mod words;

pub(crate) use build::{Extra, is_undoable, left_row, model_row, plan_foot};
pub(crate) use markup::{CodePalette, code_markup, diff_json, escaped, inline_markup, styled};
use markup::{code_text, lines_markup};
#[cfg(test)]
use markup::{is_colour, marked};
#[cfg(test)]
pub(crate) use ops::apply_ops;
pub(crate) use ops::{RowOp, row_ops};
use words::{align_word, class_word, mark_word, status_word, summary_json};
pub(crate) use words::{block_word, marker_word};

/// Diff rows an opened edit shows inline; the rest is counted in `more`.
pub(crate) const INLINE_DIFF_ROWS: usize = 400;
/// Links one row may hold.
const MAX_LINKS: usize = 256;

/// The model's roles, in order (Qt::UserRole + index). A role a row's kind
/// doesn't use has its type's empty value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    Key,
    Kind,
    /// Which delegate draws it: the kind, with `code` and `table` for those blocks.
    View,
    Turn,
    Depth,
    ItemId,
    Text,
    Styled,
    BlockKind,
    Level,
    Quote,
    Marker,
    MarkerNumber,
    Lang,
    Open,
    Last,
    Phase,
    Table,
    Label,
    Status,
    HasDetail,
    HasOutput,
    IsOpen,
    Summary,
    Count,
    Failed,
    WorkedMs,
    Hidden,
    Files,
    Adds,
    Dels,
    More,
    Diff,
    DetailKind,
    Edit,
    Edits,
    Cut,
    Ms,
    MarkKind,
    By,
    LiveLabel,
    SinceMs,
    From,
    DenyOf,
    Streaming,
    HasText,
    WhenMs,
    Truncated,
    Wrapped,
    Lines,
    /// A row of a plan's card: "head", "body" (its blocks) or "foot".
    PlanPart,
    /// A user message sent while the agent worked: "steer" or "queue".
    Via,
    /// The images sent with a user message.
    Images,
    /// A `changes` row from the turn's restore point: it opens the diff.
    Recorded,
    /// A `changes_note` row's note: "recording", "missing", "expired" or "unrecorded".
    Note,
    /// Why a restore point is missing ("busy", "slow", "large", "refused", "off").
    Why,
    /// A `notice` row the page acts on: "rewound", "edit_from_here",
    /// "files_restored" or "forked".
    Notice,
    /// This notice carries Undo: the newest rewind's, while it can be undone.
    Undo,
    /// The message's actions, each "" (hidden), "on", "latest_only",
    /// "no_restore_point" or "not_git".
    ActFork,
    ActRewind,
    ActEdit,
    ActRestore,
    /// The steps a `left_out` row stands for are being read.
    Loading,
}

impl Role {
    pub(crate) const ALL: [Role; 63] = [
        Role::Key,
        Role::Kind,
        Role::View,
        Role::Turn,
        Role::Depth,
        Role::ItemId,
        Role::Text,
        Role::Styled,
        Role::BlockKind,
        Role::Level,
        Role::Quote,
        Role::Marker,
        Role::MarkerNumber,
        Role::Lang,
        Role::Open,
        Role::Last,
        Role::Phase,
        Role::Table,
        Role::Label,
        Role::Status,
        Role::HasDetail,
        Role::HasOutput,
        Role::IsOpen,
        Role::Summary,
        Role::Count,
        Role::Failed,
        Role::WorkedMs,
        Role::Hidden,
        Role::Files,
        Role::Adds,
        Role::Dels,
        Role::More,
        Role::Diff,
        Role::DetailKind,
        Role::Edit,
        Role::Edits,
        Role::Cut,
        Role::Ms,
        Role::MarkKind,
        Role::By,
        Role::LiveLabel,
        Role::SinceMs,
        Role::From,
        Role::DenyOf,
        Role::Streaming,
        Role::HasText,
        Role::WhenMs,
        Role::Truncated,
        Role::Wrapped,
        Role::Lines,
        Role::PlanPart,
        Role::Via,
        Role::Images,
        Role::Recorded,
        Role::Note,
        Role::Why,
        Role::Notice,
        Role::Undo,
        Role::ActFork,
        Role::ActRewind,
        Role::ActEdit,
        Role::ActRestore,
        Role::Loading,
    ];

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Role::Key => "key",
            Role::Kind => "kind",
            Role::View => "view",
            Role::Turn => "turn",
            Role::Depth => "depth",
            Role::ItemId => "itemId",
            Role::Text => "text",
            Role::Styled => "styled",
            Role::BlockKind => "blockKind",
            Role::Level => "level",
            Role::Quote => "quote",
            Role::Marker => "marker",
            Role::MarkerNumber => "markerNumber",
            Role::Lang => "lang",
            Role::Open => "open",
            Role::Last => "last",
            Role::Phase => "phase",
            Role::Table => "table",
            Role::Label => "label",
            Role::Status => "status",
            Role::HasDetail => "hasDetail",
            Role::HasOutput => "hasOutput",
            Role::IsOpen => "isOpen",
            Role::Summary => "summary",
            Role::Count => "count",
            Role::Failed => "failed",
            Role::WorkedMs => "workedMs",
            Role::Hidden => "hidden",
            Role::Files => "files",
            Role::Adds => "adds",
            Role::Dels => "dels",
            Role::More => "more",
            Role::Diff => "diff",
            Role::DetailKind => "detailKind",
            Role::Edit => "edit",
            Role::Edits => "edits",
            Role::Cut => "cut",
            Role::Ms => "ms",
            Role::MarkKind => "markKind",
            Role::By => "by",
            Role::LiveLabel => "liveLabel",
            Role::SinceMs => "sinceMs",
            Role::From => "from",
            Role::DenyOf => "denyOf",
            Role::Streaming => "streaming",
            Role::HasText => "hasText",
            Role::WhenMs => "whenMs",
            Role::Truncated => "truncated",
            Role::Wrapped => "wrapped",
            Role::Lines => "lines",
            Role::PlanPart => "planPart",
            Role::Via => "via",
            Role::Images => "images",
            Role::Recorded => "recorded",
            Role::Note => "note",
            Role::Why => "why",
            Role::Notice => "notice",
            Role::Undo => "undo",
            Role::ActFork => "actFork",
            Role::ActRewind => "actRewind",
            Role::ActEdit => "actEdit",
            Role::ActRestore => "actRestore",
            Role::Loading => "loading",
        }
    }

    /// The role's empty value, which also gives its type.
    fn empty(self) -> RoleValue {
        match self {
            Role::Turn
            | Role::Depth
            | Role::Level
            | Role::Quote
            | Role::MarkerNumber
            | Role::Count
            | Role::Hidden
            | Role::Adds
            | Role::Dels
            | Role::More
            | Role::Edit
            | Role::Edits
            | Role::Lines
            | Role::Images => RoleValue::Int(0),
            Role::WorkedMs | Role::Ms | Role::SinceMs | Role::WhenMs => RoleValue::Real(0.0),
            Role::Open
            | Role::Last
            | Role::HasDetail
            | Role::HasOutput
            | Role::IsOpen
            | Role::Failed
            | Role::Cut
            | Role::DenyOf
            | Role::Streaming
            | Role::HasText
            | Role::Truncated
            | Role::Wrapped
            | Role::Recorded
            | Role::Undo
            | Role::Loading => RoleValue::Flag(false),
            _ => RoleValue::Text(String::new()),
        }
    }
}

/// One role's value.
#[derive(Clone, PartialEq)]
pub(crate) enum RoleValue {
    Text(String),
    Int(i32),
    Real(f64),
    Flag(bool),
}

/// Never prints text.
impl std::fmt::Debug for RoleValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RoleValue::Text(t) => write!(f, "Text({} bytes)", t.len()),
            RoleValue::Int(n) => write!(f, "Int({n})"),
            RoleValue::Real(n) => write!(f, "Real({n})"),
            RoleValue::Flag(b) => write!(f, "Flag({b})"),
        }
    }
}

/// A link in a row's markup: `<a href="N">` is `links[N]`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LinkRef {
    /// As the render crate validated it (`http`, `https`, `mailto`).
    pub href: String,
    /// The text the link was shown as.
    pub text: String,
    /// The visible text is the target itself: it opens without asking.
    pub shown: bool,
}

impl std::fmt::Debug for LinkRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkRef").field("shown", &self.shown).finish_non_exhaustive()
    }
}

/// A row as the model shows it.
#[derive(Clone, PartialEq)]
pub(crate) struct ModelRow {
    values: Vec<RoleValue>,
    links: Vec<LinkRef>,
    /// What Copy puts on the clipboard for this row ("" for nothing).
    copy: String,
}

/// Never prints text: the key and kind only.
impl std::fmt::Debug for ModelRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelRow").field("key", &self.key()).field("kind", &self.text(Role::Kind)).finish()
    }
}

impl ModelRow {
    fn new() -> Self {
        Self { values: Role::ALL.iter().map(|r| r.empty()).collect(), links: Vec::new(), copy: String::new() }
    }

    pub(crate) fn get(&self, role: Role) -> &RoleValue {
        &self.values[role.index()]
    }

    fn set(&mut self, role: Role, value: RoleValue) {
        debug_assert_eq!(std::mem::discriminant(&value), std::mem::discriminant(&role.empty()));
        self.values[role.index()] = value;
    }

    fn set_text(&mut self, role: Role, text: impl Into<String>) {
        self.set(role, RoleValue::Text(text.into()));
    }

    fn set_int(&mut self, role: Role, n: impl TryInto<i32>) {
        self.set(role, RoleValue::Int(n.try_into().unwrap_or(i32::MAX)));
    }

    fn set_real(&mut self, role: Role, n: u64) {
        self.set(role, RoleValue::Real(n as f64));
    }

    fn set_flag(&mut self, role: Role, b: bool) {
        self.set(role, RoleValue::Flag(b));
    }

    pub(crate) fn text(&self, role: Role) -> &str {
        match self.get(role) {
            RoleValue::Text(t) => t,
            _ => "",
        }
    }

    pub(crate) fn key(&self) -> &str {
        self.text(Role::Key)
    }

    pub(crate) fn link(&self, index: usize) -> Option<&LinkRef> {
        self.links.get(index)
    }

    pub(crate) fn copy_text(&self) -> &str {
        &self.copy
    }

    /// The roles whose values differ from `other`'s.
    pub(crate) fn changed_roles(&self, other: &ModelRow) -> Vec<Role> {
        Role::ALL.iter().copied().filter(|r| self.get(*r) != other.get(*r)).collect()
    }
}
