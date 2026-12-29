// SPDX-License-Identifier: MPL-2.0

/// Desktop: the agent host is installed on this PC.
pub const HOST: &str = "agent.host";
/// Phone: shows a PC's agent threads and answers their requests.
pub const REMOTE: &str = "agent.remote";
/// The per-device toggle on the PC that governs the whole service (off by default).
pub const TOGGLE: &str = "agents";
/// Desktop: this PC lists sessions started on it outside G7 Link (§3).
pub const SESSIONS: &str = "agent.sessions";
/// Phone: shows a PC's sessions started outside G7 Link (§3).
pub const FOLLOW: &str = "agent.follow";
/// The per-device toggle on the PC for §3 (off by default; counts only
/// while [`TOGGLE`] is on).
pub const SESSIONS_TOGGLE: &str = "agent_sessions";
/// Phone: understands item kind `reasoning` and the item fields added
/// with it (§2.4). A phone without it gets a reasoning item as a tool
/// step ([`AgentItem::for_legacy`](super::AgentItem::for_legacy)).
pub const ITEMS2: &str = "agent.items2";
/// Desktop: `agent.answer` may carry `message` ("deny and say why").
pub const SAY_WHY: &str = "agent.say_why";
/// Both: the control messages of §5 (models, plan mode, steering and
/// the queue, questions, images, files, commands, drafts) and item kinds
/// `plan` and `question`. A PC sends them only to a phone that offers it,
/// and answers them only while both offer it.
pub const CONTROL: &str = "agent.control";
/// What the user said when denying (`agent.answer`'s and `agent.asked`'s `message`).
pub const MAX_DENY_MESSAGE_BYTES: usize = 2000;
/// A tool step's `path`.
pub const MAX_TOOL_PATH_BYTES: usize = 512;
/// A tool step's review's `rationale` (`AgentToolReview`).
pub const MAX_REVIEW_RATIONALE_BYTES: usize = 600;
/// The tool step a reasoning item becomes for a phone without [`ITEMS2`]: its name.
pub const REASONING_TOOL_NAME: &str = "reasoning";
/// The tool step a reasoning item becomes for a phone without [`ITEMS2`]: its title.
pub const REASONING_TOOL_TITLE: &str = "Thinking";
/// Sessions in `agent.sessions`.
pub const MAX_SESSIONS: usize = 50;
/// A thread's or session's `step`.
pub const MAX_STEP_BYTES: usize = 120;
/// A session's `waiting_for`.
pub const MAX_WAITING_FOR_BYTES: usize = 80;
/// Steps in a thread's `plan`.
pub const MAX_PLAN_STEPS: usize = 20;
/// A plan step's `text`.
pub const MAX_PLAN_TEXT_BYTES: usize = 200;
/// An `agent.export` text (§4).
pub const MAX_EXPORT_BYTES: usize = 2 * 1024 * 1024;
/// An `agent.export.meta`'s `file_name`.
pub const MAX_EXPORT_NAME_BYTES: usize = 128;

/// Bytes in an `agent`, `folder`, `thread` or `token` id (`[a-z0-9]`).
pub const MAX_ID_BYTES: usize = 40;
/// Bytes in an item's id.
pub const MAX_ITEM_ID_BYTES: usize = 96;
pub const MAX_PROMPT_BYTES: usize = 8192;
/// `label`, `name`, a thread's `folder`, `login_hint`, a tool's `name`.
pub const MAX_LABEL_BYTES: usize = 64;
/// A thread's `title`, an ask's `thread_title`.
pub const MAX_TITLE_BYTES: usize = 80;
/// An ask's or a tool step's `title`.
pub const MAX_ASK_TITLE_BYTES: usize = 200;
pub const MAX_SUMMARY_BYTES: usize = 280;
pub const MAX_ERROR_BYTES: usize = 200;
/// A thread's `error_code`: `[a-z0-9_]`.
pub const MAX_ERROR_CODE_BYTES: usize = 40;
pub const MAX_REASON_BYTES: usize = 300;
pub const MAX_ITEM_TEXT_BYTES: usize = 16384;
pub const MAX_TOOL_DETAIL_BYTES: usize = 4096;
pub const MAX_TOOL_OUTPUT_BYTES: usize = 2048;
pub const MAX_COMMAND_BYTES: usize = 2048;
pub const MAX_DIFF_BYTES: usize = 8192;
pub const MAX_PATH_BYTES: usize = 512;
pub const MAX_DELTA_BYTES: usize = 4096;
/// `delta` events a second to one phone; later text is joined.
pub const MAX_DELTAS_PER_SEC: u32 = 10;
pub const MAX_AGENTS: usize = 8;
pub const MAX_FOLDERS: usize = 64;
pub const MAX_MODES: usize = 8;
/// Bytes in a mode or another short wire word.
pub const MAX_WORD_BYTES: usize = 32;
/// Threads in the `agent.threads` answer.
pub const MAX_THREADS: usize = 50;
/// Items an `agent.read` answer has when it doesn't say how many.
pub const MAX_ITEMS: usize = 50;
/// Items in an `agent.read` answer, and the most it asks for. A page larger
/// than a frame comes in parts (`docs/protocol/v1.md` §4.4).
pub const MAX_PAGE_ITEMS: usize = 200;
/// Runs of steps a page leaves out ([`AgentLeftOut`](super::AgentLeftOut)).
pub const MAX_LEFT_OUT: usize = 200;
/// Files one run names, and all runs of a page.
pub const MAX_LEFT_FILES: usize = 100;
pub const MAX_LEFT_FILES_IN_PAGE: usize = 400;
/// Asks in one `agent.read` answer.
pub const MAX_ASKS: usize = 16;
/// Questions in one `agent.read` answer (a thread has at most 2 waiting).
pub const MAX_PAGE_QUESTIONS: usize = 4;

// ---- §5, `agent.control` ----

/// Models an agent lists in the catalog.
pub const MAX_MODELS: usize = 40;
/// A model's `id`, as the agent's CLI takes it.
pub const MAX_MODEL_ID_BYTES: usize = 64;
/// A model's `name`.
pub const MAX_MODEL_NAME_BYTES: usize = 64;
/// A model's `note` (its description).
pub const MAX_MODEL_NOTE_BYTES: usize = 120;
/// Effort levels a model lists.
pub const MAX_EFFORTS: usize = 8;
/// An effort level (`low`, `xhigh`, …): `[a-z0-9_]`.
pub const MAX_EFFORT_BYTES: usize = 16;
/// Words in an agent's `can`.
pub const MAX_CAN: usize = 16;
/// Usage windows an agent reports.
pub const MAX_LIMITS: usize = 4;
/// A usage window's name (`five_hour`, `300`).
pub const MAX_LIMIT_WINDOW_BYTES: usize = 32;
/// Messages waiting in a thread's queue.
pub const MAX_QUEUED: usize = 5;
/// A queued message's `text`, and an `agent.queue` edit.
pub const MAX_QUEUED_TEXT_BYTES: usize = 16384;
/// A queued message's id: 16 lowercase hex digits.
pub const QUEUED_ID_BYTES: usize = 16;
/// Images one message carries.
pub const MAX_IMAGES: usize = 4;
/// An image's id: 32 lowercase hex digits.
pub const IMAGE_ID_BYTES: usize = 32;
/// An image's `name`: a file name, never a path.
pub const MAX_IMAGE_NAME_BYTES: usize = 128;
/// The bytes of one image a phone sends (`agent.image.meta`'s `bytes`).
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// A thumbnail (`agent.image.thumb`): a JPEG.
pub const MAX_THUMB_BYTES: usize = 150 * 1024;
/// A thumbnail's longest side when the phone doesn't say, and the range it may ask for.
pub const THUMB_DEFAULT_PX: u32 = 512;
pub const MIN_THUMB_PX: u32 = 64;
pub const MAX_THUMB_PX: u32 = 1024;
/// Asks in one question.
pub const MAX_QUESTION_ASKS: usize = 4;
/// An ask's `id`, and an answer's.
pub const MAX_ASK_ID_BYTES: usize = 64;
/// An ask's `header`.
pub const MAX_ASK_HEADER_BYTES: usize = 40;
/// An ask's `text`.
pub const MAX_ASK_TEXT_BYTES: usize = 500;
/// Options of one ask, and labels of one answer.
pub const MAX_OPTIONS: usize = 6;
/// An option's `label`, and each of an answer's `labels`.
pub const MAX_OPTION_LABEL_BYTES: usize = 80;
/// An option's `note`.
pub const MAX_OPTION_NOTE_BYTES: usize = 200;
/// An answer's `other`: the user's own words.
pub const MAX_OTHER_BYTES: usize = 500;
/// Slash commands in `agent.commands`.
pub const MAX_COMMANDS: usize = 300;
/// A slash command's `name`, without the `/`.
pub const MAX_COMMAND_NAME_BYTES: usize = 64;
/// A slash command's `note`.
pub const MAX_COMMAND_NOTE_BYTES: usize = 200;
/// A slash command's `hint` (its arguments).
pub const MAX_COMMAND_HINT_BYTES: usize = 80;
/// File hits in `agent.files`, and the default a request gets.
pub const MAX_FILE_HITS: usize = 50;
pub const DEFAULT_FILE_HITS: u32 = 20;
/// An `agent.files` query.
pub const MAX_FILE_QUERY_BYTES: usize = 128;
/// A file hit's `path`, relative to the folder.
pub const MAX_FILE_PATH_BYTES: usize = 512;
/// A draft's `key`: a thread id, or `new:` and a folder id.
pub const MAX_DRAFT_KEY_BYTES: usize = 64;
/// A draft's `text`.
pub const MAX_DRAFT_TEXT_BYTES: usize = 16384;
/// The start of a draft key for a new thread in a folder.
pub const DRAFT_NEW_PREFIX: &str = "new:";
/// The tool step a `question` item becomes for a phone without
/// [`CONTROL`]: its name and title.
pub const QUESTION_TOOL_NAME: &str = "question";
pub const QUESTION_TOOL_TITLE: &str = "Question";
/// The tool step the plan file's edit becomes for any phone: its name
/// and title (its path and content stay on the PC).
pub const PLAN_TOOL_NAME: &str = "plan";
pub const PLAN_TOOL_TITLE: &str = "Plan";

/// What an agent can do (`can`). Receivers read a word they don't know as absent.
pub mod can {
    pub const PLAN: &str = "plan";
    pub const QUESTIONS: &str = "questions";
    pub const STEER: &str = "steer";
    pub const IMAGES: &str = "images";
    pub const MCP_SWITCH: &str = "mcp_switch";
    pub const COMMANDS: &str = "commands";
    /// A fork from the latest message (§6).
    pub const FORK: &str = "fork";
    /// A fork, rewind or edit from an earlier message (§6).
    pub const FORK_AT: &str = "fork_at";
    pub const ALL: &[&str] = &[PLAN, QUESTIONS, STEER, IMAGES, MCP_SWITCH, COMMANDS, FORK, FORK_AT];
}

/// A usage window's `state`. Receivers read a word they don't know as [`OK`](limit_state::OK).
pub mod limit_state {
    pub const OK: &str = "ok";
    pub const WARN: &str = "warn";
    pub const REACHED: &str = "reached";
    pub const ALL: &[&str] = &[OK, WARN, REACHED];
}

/// How a user message reached a running thread (`via`). Receivers read a
/// word they don't know as absent: an ordinary message.
pub mod via {
    /// Sent while it worked, and read at the agent's next step.
    pub const STEER: &str = "steer";
    /// Waited in the queue for the turn before it to end.
    pub const QUEUE: &str = "queue";
    pub const ALL: &[&str] = &[STEER, QUEUE];
}

/// A `plan` item's state. Receivers read a word they don't know as absent.
pub mod plan_state {
    pub const PROPOSED: &str = "proposed";
    pub const IMPLEMENTED: &str = "implemented";
    pub const REPLACED: &str = "replaced";
    pub const ALL: &[&str] = &[PROPOSED, IMPLEMENTED, REPLACED];
}

/// `agent.send`'s `dispatch`: what a message sent while a turn runs does.
pub mod dispatch {
    /// The PC's choice: it waits its turn.
    pub const AUTO: &str = "auto";
    /// Read by the agent at its next step (queued when it can't be steered).
    pub const STEER: &str = "steer";
    /// Waits for the running turn to end.
    pub const QUEUE: &str = "queue";
    pub const ALL: &[&str] = &[AUTO, STEER, QUEUE];
}

/// `agent.queue`'s `op`.
pub mod queue_op {
    pub const EDIT: &str = "edit";
    pub const REMOVE: &str = "remove";
    pub const SEND_NOW: &str = "send_now";
    pub const ALL: &[&str] = &[EDIT, REMOVE, SEND_NOW];
}

/// How a question ended (`agent.questioned`).
pub mod questioned {
    pub const ANSWERED: &str = "answered";
    pub const DISMISSED: &str = "dismissed";
    pub const EXPIRED: &str = "expired";
    pub const CANCELLED: &str = "cancelled";
    pub const ALL: &[&str] = &[ANSWERED, DISMISSED, EXPIRED, CANCELLED];
}

/// A slash command's `kind`. Receivers read a word they don't know as
/// [`COMMAND`](command_kind::COMMAND).
pub mod command_kind {
    pub const COMMAND: &str = "command";
    pub const SKILL: &str = "skill";
    pub const ALL: &[&str] = &[COMMAND, SKILL];
}

/// A thread's `state`.
pub mod state {
    pub const WORKING: &str = "working";
    pub const WAITING: &str = "waiting";
    pub const DONE: &str = "done";
    pub const FAILED: &str = "failed";
    pub const INTERRUPTED: &str = "interrupted";
    pub const ALL: &[&str] = &[WORKING, WAITING, DONE, FAILED, INTERRUPTED];
}

/// A thread's `mode`, and each catalog agent's `modes`
/// (`docs/protocol/agents.md` §5.1). Names and descriptions never cross:
/// each client words them per agent; a word it doesn't know shows as is.
pub mod mode {
    /// Asks before what the CLI asks about: Claude's "Manual", Codex's
    /// "Ask for approval".
    pub const ASK: &str = "ask";
    /// Edits without asking, still asks before commands: Claude's
    /// "Accept edits".
    pub const ACCEPT_EDITS: &str = "accept_edits";
    /// The CLI decides each action itself: Claude's "Auto", Codex's
    /// "Approve for me".
    pub const AUTO: &str = "auto";
    /// Changes nothing; writes a plan for the user to implement (§5).
    pub const PLAN: &str = "plan";
    /// Nothing is asked: Claude's "Bypass permissions", Codex's "Full access".
    pub const FULL: &str = "full";
    pub const ALL: &[&str] = &[ASK, ACCEPT_EDITS, AUTO, PLAN, FULL];
    /// The words before 0.1.31, for `ask` and `accept_edits`.
    pub const OLD_SUPERVISED: &str = "supervised";
    pub const OLD_AUTO_EDIT: &str = "auto_edit";
    /// The modes a phone without [`CONTROL`](super::CONTROL) knows: the old words.
    pub const LEGACY: &[&str] = &[OLD_SUPERVISED, OLD_AUTO_EDIT];

    /// `word` in today's words: an old word as its new one, any other as is.
    pub fn canonical(word: &str) -> &str {
        match word {
            OLD_SUPERVISED => ASK,
            OLD_AUTO_EDIT => ACCEPT_EDITS,
            other => other,
        }
    }

    /// `word` as a phone without [`CONTROL`](super::CONTROL) knows it:
    /// `accept_edits` as `auto_edit`, everything else as `supervised`,
    /// the one word every such phone knows.
    pub fn legacy(word: &str) -> &'static str {
        match canonical(word) {
            ACCEPT_EDITS => OLD_AUTO_EDIT,
            _ => OLD_SUPERVISED,
        }
    }
}

/// An item's `kind`.
pub mod item {
    pub const USER: &str = "user";
    pub const ASSISTANT: &str = "assistant";
    pub const TOOL: &str = "tool";
    pub const NOTICE: &str = "notice";
    /// The agent thinking; sent only to phones that offer
    /// [`ITEMS2`](super::ITEMS2).
    pub const REASONING: &str = "reasoning";
    /// A plan the agent wrote in plan mode; sent only to phones that
    /// offer [`CONTROL`](super::CONTROL).
    pub const PLAN: &str = "plan";
    /// Questions the agent asked the user; sent only to phones that
    /// offer [`CONTROL`](super::CONTROL).
    pub const QUESTION: &str = "question";
    pub const ALL: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE, REASONING, PLAN, QUESTION];
    /// The kinds a phone without [`ITEMS2`](super::ITEMS2) takes.
    pub const LEGACY: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE];
    /// The kinds a phone without [`CONTROL`](super::CONTROL) takes.
    pub const ITEMS2: &[&str] = &[USER, ASSISTANT, TOOL, NOTICE, REASONING];
}

/// An assistant item's `phase`. Receivers read a word they don't know as absent.
pub mod phase {
    /// Said on the way: more work follows in the turn.
    pub const INTERIM: &str = "interim";
    /// The turn's answer.
    pub const FINAL: &str = "final";
    pub const ALL: &[&str] = &[INTERIM, FINAL];
}

/// A tool step's `class`. Receivers read a word they don't know as absent.
pub mod tool_class {
    pub const COMMAND: &str = "command";
    pub const EDIT: &str = "edit";
    pub const READ: &str = "read";
    pub const SEARCH: &str = "search";
    pub const WEB: &str = "web";
    pub const MCP: &str = "mcp";
    pub const AGENT: &str = "agent";
    pub const TASKS: &str = "tasks";
    pub const OTHER: &str = "other";
    /// The edit that wrote a plan-mode plan to its file outside the
    /// folder: a phone gets it as a bare step, never its path or content.
    pub const PLAN: &str = "plan";
    pub const ALL: &[&str] = &[COMMAND, EDIT, READ, SEARCH, WEB, MCP, AGENT, TASKS, OTHER, PLAN];
}

/// A tool step's `status`.
pub mod tool {
    pub const RUNNING: &str = "running";
    pub const OK: &str = "ok";
    pub const ERROR: &str = "error";
    pub const DENIED: &str = "denied";
    pub const ALL: &[&str] = &[RUNNING, OK, ERROR, DENIED];
}

/// A tool step's review's `status` (`AgentToolReview`): what the
/// agent's own reviewer decided.
pub mod review {
    pub const APPROVED: &str = "approved";
    pub const DENIED: &str = "denied";
    pub const TIMED_OUT: &str = "timed_out";
    pub const ABORTED: &str = "aborted";
    pub const ALL: &[&str] = &[APPROVED, DENIED, TIMED_OUT, ABORTED];
}

/// An ask's `kind`.
pub mod ask {
    pub const COMMAND: &str = "command";
    pub const EDIT: &str = "edit";
    pub const OTHER: &str = "other";
    pub const ALL: &[&str] = &[COMMAND, EDIT, OTHER];
}

/// An `agent.event`'s `kind`.
pub mod event {
    pub const STATE: &str = "state";
    pub const DELTA: &str = "delta";
    pub const ITEM: &str = "item";
    pub const DONE: &str = "done";
    pub const REMOVED: &str = "removed";
    pub const ALL: &[&str] = &[STATE, DELTA, ITEM, DONE, REMOVED];
}

/// How a turn ended (`done` events).
pub mod outcome {
    pub const DONE: &str = "done";
    pub const FAILED: &str = "failed";
    pub const INTERRUPTED: &str = "interrupted";
    pub const ALL: &[&str] = &[DONE, FAILED, INTERRUPTED];
}

/// How an ask ended (`agent.asked`).
pub mod asked {
    pub const ALLOWED: &str = "allowed";
    pub const DENIED: &str = "denied";
    pub const EXPIRED: &str = "expired";
    pub const CANCELLED: &str = "cancelled";
    pub const ALL: &[&str] = &[ALLOWED, DENIED, EXPIRED, CANCELLED];
}

/// `agent.answer`'s `decision`.
pub mod decision {
    pub const ALLOW: &str = "allow";
    pub const DENY: &str = "deny";
    pub const ALL: &[&str] = &[ALLOW, DENY];
}

/// `agent.answer`'s `scope`: only `once` is answered; `thread` is refused.
pub mod scope {
    pub const ONCE: &str = "once";
    pub const THREAD: &str = "thread";
}

/// A plan step's `status`.
pub mod plan_status {
    pub const PENDING: &str = "pending";
    pub const IN_PROGRESS: &str = "in_progress";
    pub const COMPLETED: &str = "completed";
    pub const ALL: &[&str] = &[PENDING, IN_PROGRESS, COMPLETED];
}

/// A session's `state` (§3).
pub mod session_state {
    pub const WORKING: &str = "working";
    /// Waiting for an answer in the app it runs in, as the agent reported.
    pub const NEEDS_YOU: &str = "needs_you";
    /// It looks like it waits for an answer, inferred from its file: never
    /// counted with [`NEEDS_YOU`].
    pub const MAY_NEED_YOU: &str = "may_need_you";
    pub const IDLE: &str = "idle";
    /// No process has it open.
    pub const ENDED: &str = "ended";
    pub const ALL: &[&str] = &[WORKING, NEEDS_YOU, MAY_NEED_YOU, IDLE, ENDED];
}

/// Where a session runs (§3). Receivers read a word they don't know as
/// [`OTHER`](session_source::OTHER).
pub mod session_source {
    pub const TERMINAL: &str = "terminal";
    pub const DESKTOP_APP: &str = "desktop_app";
    pub const OTHER: &str = "other";
    pub const ALL: &[&str] = &[TERMINAL, DESKTOP_APP, OTHER];
}

/// Why a session can't be continued here (§3).
pub mod session_blocked {
    /// Something still has it open.
    pub const OPEN: &str = "open";
    /// Its folder isn't one of the PC's agent folders.
    pub const FOLDER: &str = "folder";
    /// The agent can't run now (not installed or signed out).
    pub const AGENT: &str = "agent";
    pub const ALL: &[&str] = &[OPEN, FOLDER, AGENT];
}
