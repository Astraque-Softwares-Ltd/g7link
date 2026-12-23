// SPDX-License-Identifier: MPL-2.0
//! The enums whose values are words on the wire.

use serde::{Deserialize, Serialize};

// ---- Enums ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentId {
    Claude,
    Codex,
}

impl AgentId {
    pub const ALL: [AgentId; 2] = [AgentId::Claude, AgentId::Codex];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// The product name shown to people ("Claude", "Codex"). Not translated.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }

    /// The company its threads go to. Not translated.
    pub fn maker(self) -> &'static str {
        match self {
            Self::Claude => "Anthropic",
            Self::Codex => "OpenAI",
        }
    }

    /// The command that signs the CLI in, run by the user in a terminal.
    pub fn login_hint(self) -> &'static str {
        match self {
            Self::Claude => "claude auth login",
            Self::Codex => "codex login",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Subscription,
    ApiKey,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    Launcher,
    Phone,
    Cli,
}

/// How a thread asks before acting: five agent-neutral words, each named
/// the agent's own way by the clients. Which ones an agent offers is
/// [`AgentInfo::modes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Claude's "Manual" (`default`), Codex's "Ask for approval"
    /// (`on-request`): asks before what the CLI asks about. Stored threads
    /// say `supervised`.
    #[serde(alias = "supervised")]
    Ask,
    /// Claude's "Accept edits": edits without asking; still asks before
    /// commands. Not offered for Codex. Stored threads say `auto_edit`.
    #[serde(alias = "auto_edit")]
    AcceptEdits,
    /// Claude's "Auto" (a model that supports it), Codex's "Approve for me"
    /// (its reviewer answers): the CLI decides each action itself.
    Auto,
    /// Changes nothing: the agent proposes a plan for the user to review.
    /// Asks as `ask` does if the agent asks at all.
    Plan,
    /// Claude's "Bypass permissions", Codex's "Full access": nothing is
    /// asked; questions still come.
    Full,
}

impl Mode {
    /// Every mode, in the wire's order.
    pub const ALL: [Mode; 5] = [Mode::Ask, Mode::AcceptEdits, Mode::Auto, Mode::Plan, Mode::Full];

    /// What a folder without a remembered mode starts in.
    pub const fn ask_first() -> Self {
        Self::Ask
    }

    /// Kept as a folder's remembered mode: every mode but `plan`.
    pub fn remembered(self) -> bool {
        self != Self::Plan
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A turn is running.
    Working,
    /// A turn is running and at least one approval is pending.
    Waiting,
    /// The last turn finished.
    Done,
    Failed,
    Interrupted,
}

impl State {
    /// `working` or `waiting`: a turn is running.
    pub fn is_running(self) -> bool {
        matches!(self, Self::Working | Self::Waiting)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    User,
    Assistant,
    Tool,
    Notice,
    /// The agent's thinking. Sent only to clients that said `items2`; see
    /// [`Item::legacy`].
    Reasoning,
    /// A plan proposed in plan mode (`plan_state`). Sent as it is only to
    /// clients that said `items3`.
    Plan,
    /// The agent asked the user something ([`Question`]); the text is the
    /// "question: answer" list once answered, absent when any ask is secret.
    /// Sent as it is only to clients that said `items3`.
    Question,
    /// A kind this version doesn't know (written by a newer host). Kept in
    /// the store as it is, never sent to a client.
    #[serde(other)]
    Unknown,
}

/// Where an assistant message stands in its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Said on the way (before a tool call, commentary).
    Interim,
    /// The turn's answer.
    Final,
}

/// What a tool step does, for its icon and its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolClass {
    Command,
    Edit,
    Read,
    Search,
    Web,
    Mcp,
    Agent,
    Tasks,
    Other,
    /// Claude writing its plan file in plan mode: no row, and never sent to
    /// a phone (its path is outside the folder).
    Plan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
    Denied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    Command,
    Edit,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
    /// Allow this and every later matching request in the thread (PC only).
    AllowThread,
}

/// How a turn ended (`thread.done`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Failed,
    Interrupted,
}

impl Outcome {
    pub fn state(self) -> State {
        match self {
            Self::Done => State::Done,
            Self::Failed => State::Failed,
            Self::Interrupted => State::Interrupted,
        }
    }
}

/// How an approval ended (`approval.resolved`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalOutcome {
    Allowed,
    Denied,
    /// Timed out: denied for the agent.
    Expired,
    /// The turn ended first.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Launcher,
    Link,
    Bridge,
    Cli,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeBehavior {
    Allow,
    Deny,
}

/// What a session started outside G7 is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Working,
    /// The agent reported it waits for the user (Claude's status file).
    NeedsYou,
    /// Inferred from the file: it may be waiting, or running a long command.
    /// Never counted with `needs_you`.
    NeedsYouGuess,
    Idle,
    /// No process has it.
    Ended,
}

/// One entry of a thread's plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStatus,
}

/// Where a session was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSource {
    Terminal,
    DesktopApp,
    Other,
}

/// Why a session can't be continued here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinueBlock {
    /// Something still has it open.
    Open,
    /// Its folder isn't one of the agent folders.
    Folder,
    /// The agent isn't installed or signed in.
    Agent,
}

/// What an agent can do here (`AgentInfo.can`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Can {
    /// Mode `plan`.
    Plan,
    /// It may ask the user questions.
    Questions,
    /// A message sent while it works reaches the running turn.
    Steer,
    Images,
    /// Its use of the user's MCP servers follows the folder's switch.
    McpSwitch,
    /// `commands.list` has its slash commands or skills.
    Commands,
    /// A thread can continue as a copy of its session from the latest message.
    Fork,
    /// … and from any turn that has a native mark.
    ForkAt,
}

/// How close a usage window is to its limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    #[default]
    Ok,
    Warn,
    Reached,
}

/// How a user message reached a running turn (`Item.via`); absent: it
/// started its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// Sent while the agent worked, into its turn.
    Steer,
    /// Waited in the queue, then started its turn.
    Queue,
}

/// Where a plan stands (`Item.plan_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    Proposed,
    Implemented,
    /// A newer plan came after it.
    Replaced,
}

/// What `thread.send` does while the thread works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    /// The client's default; the host reads a bare `auto` as `queue`.
    #[default]
    Auto,
    Steer,
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    Command,
    Skill,
}

/// How a question ended (`question.resolved`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionOutcome {
    Answered,
    Dismissed,
    Expired,
    /// The turn ended first.
    Cancelled,
}

/// `as_str` and `parse` for a word enum, matching its serde names (a test
/// checks they agree). The store keeps these words as text.
macro_rules! wire_words {
    ($ty:ty { $($variant:ident => $word:literal),+ $(,)? }) => {
        impl $ty {
            /// The word on the wire and in the store.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }

            /// The value of `word`; `None` for a word this version doesn't know.
            pub fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

/// Which threads `threads.list` shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadShow {
    /// Neither archived nor snoozed: needs you, working, pinned, then the rest.
    #[default]
    Main,
    Archived,
    Snoozed,
}

/// Why a thread can be read but not continued (`ThreadInfo.readonly`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readonly {
    /// Brought in from a session whose folder is not an agent folder.
    OutsideFolders,
    /// Its agent folder is no longer listed.
    FolderMissing,
}

/// A turn's restore point (§U5.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checkpoint {
    /// Being recorded.
    Pending,
    /// Both captures exist; the turn's files and line counts are set.
    Ready,
    /// Not recorded; `why` says why. Also what an unknown word reads as.
    #[default]
    Missing,
    /// The folder is not in a git work tree: no restore points, and the
    /// changes are shown from the turn's tool steps.
    #[serde(rename = "none")]
    NotGit,
    /// It was recorded but is no longer kept.
    Expired,
}

wire_words!(Checkpoint {
    Pending => "pending",
    Ready => "ready",
    Missing => "missing",
    NotGit => "none",
    Expired => "expired",
});

/// Why a turn's changes weren't recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointWhy {
    /// Git was in the middle of something in the folder.
    Busy,
    /// Over the time budget.
    Slow,
    /// Too many large or new files.
    Large,
    /// Git said no.
    Refused,
    /// The folder's switch is off.
    Off,
    /// It ran before G7 kept restore points, or was brought in.
    Before,
}

wire_words!(CheckpointWhy {
    Busy => "busy",
    Slow => "slow",
    Large => "large",
    Refused => "refused",
    Off => "off",
    Before => "before",
});

/// How a turn ended (`TurnInfo.ended`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Done,
    Failed,
    Stopped,
}

wire_words!(TurnEnd {
    Done => "done",
    Failed => "failed",
    Stopped => "stopped",
});

/// What happened to a file in a turn (`TurnFile.status`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    /// Also what an unknown word reads as.
    #[default]
    Modified,
    Deleted,
    Renamed,
    /// Its type changed (a file became a link, say).
    Type,
    /// Left out of the restore point (too large): no diff, never touched by a rewind.
    Unrecorded,
}

wire_words!(FileStatus {
    Added => "added",
    Modified => "modified",
    Deleted => "deleted",
    Renamed => "renamed",
    Type => "type",
    Unrecorded => "unrecorded",
});

/// What a rewind does to one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindAction {
    /// Changed back.
    Restore,
    /// Created after that point: deleted.
    Delete,
    /// Deleted after that point: brought back.
    BringBack,
}

/// Why part of a rewind can't be done (`RewindPlan.blocked`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindBlock {
    /// Another thread or session worked in the folder since then.
    Shared,
    /// Git is in the middle of something in the folder.
    Busy,
    /// No restore point for that turn.
    NoCheckpoint,
    /// The folder isn't in a git work tree.
    NotGit,
    /// The restore point is no longer kept.
    Expired,
    /// Restore points are off for the folder.
    Off,
    /// The agent can't continue from that turn: only the files can go back.
    Agent,
}

impl RewindBlock {
    /// It blocks the files part (every reason but [`RewindBlock::Agent`],
    /// which blocks the conversation part).
    pub fn blocks_files(self) -> bool {
        !matches!(self, Self::Agent)
    }
}

/// Which notice a host-written `notice` item is (`Item.notice`), for the
/// notices clients act on: the one after a rewind carries Undo while
/// `ThreadInfo.undo` is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// "Rewound to here".
    Rewound,
    /// "Rewound to here" after Edit from here: the message went back to the composer.
    EditFromHere,
    /// Files only: "Restored the files to before this message. …"
    FilesRestored,
    /// "Forked from here. …", written after the items a fork copied.
    Forked,
    /// "Committed 4 files: …" (source control; never sent to the agent).
    Committed,
    /// "Pushed feat/x to origin".
    Pushed,
    /// "Switched to …" or "Created …".
    Switched,
    /// "Opened pull request #212".
    PrOpened,
    /// "Merged pull request #212".
    PrMerged,
}

/// Which sessions `sessions.scan` lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundShow {
    #[default]
    All,
    /// Not brought in yet.
    New,
}
