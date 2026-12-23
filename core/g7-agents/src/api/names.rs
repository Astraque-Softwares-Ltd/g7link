// SPDX-License-Identifier: MPL-2.0
//! Method, capability and event names.

// ---- Method and event names ----

pub mod method {
    pub const HELLO: &str = "hello";
    pub const AGENTS_LIST: &str = "agents.list";
    pub const FOLDERS_LIST: &str = "folders.list";
    pub const FOLDERS_ADD: &str = "folders.add";
    pub const FOLDERS_REMOVE: &str = "folders.remove";
    pub const PLACES_LIST: &str = "places.list";
    pub const THREADS_LIST: &str = "threads.list";
    pub const THREAD_START: &str = "thread.start";
    pub const THREAD_SEND: &str = "thread.send";
    pub const THREAD_INTERRUPT: &str = "thread.interrupt";
    pub const THREAD_READ: &str = "thread.read";
    pub const THREAD_DELETE: &str = "thread.delete";
    pub const THREAD_TERMINAL_COMMAND: &str = "thread.terminal_command";
    pub const APPROVAL_ANSWER: &str = "approval.answer";
    pub const SUBSCRIBE: &str = "subscribe";
    pub const UNSUBSCRIBE: &str = "unsubscribe";
    pub const UI_VIEWING: &str = "ui.viewing";
    pub const BRIDGE_ASK: &str = "bridge.ask";
    pub const BRIDGE_CANCEL: &str = "bridge.cancel";
    /// Whether the thread's agent gets the phone tools (`{}`).
    pub const BRIDGE_TOOLS: &str = "bridge.tools";
    /// One phone tool the agent called.
    pub const BRIDGE_PHONE: &str = "bridge.phone";
    pub const SESSIONS_LIST: &str = "sessions.list";
    pub const SESSION_READ: &str = "session.read";
    pub const SESSION_WATCH: &str = "session.watch";
    pub const SESSION_CONTINUE: &str = "session.continue";
    pub const SESSIONS_SET_FOLLOWING: &str = "sessions.set_following";
    pub const SETTINGS_GET: &str = "settings.get";
    pub const THREAD_EXPORT: &str = "thread.export";
    // Control (phase 2).
    pub const THREAD_CONFIGURE: &str = "thread.configure";
    pub const QUEUE_EDIT: &str = "queue.edit";
    pub const QUEUE_REMOVE: &str = "queue.remove";
    pub const QUEUE_SEND_NOW: &str = "queue.send_now";
    pub const QUESTION_ANSWER: &str = "question.answer";
    pub const QUESTION_DISMISS: &str = "question.dismiss";
    pub const PLAN_IMPLEMENT: &str = "plan.implement";
    pub const FILES_SEARCH: &str = "files.search";
    pub const COMMANDS_LIST: &str = "commands.list";
    pub const IMAGE_ADD_PATH: &str = "image.add_path";
    pub const IMAGE_BEGIN: &str = "image.begin";
    pub const IMAGE_CHUNK: &str = "image.chunk";
    pub const IMAGE_END: &str = "image.end";
    pub const IMAGE_DROP: &str = "image.drop";
    pub const IMAGE_READ: &str = "image.read";
    pub const DRAFT_SET: &str = "draft.set";
    pub const DRAFT_GET: &str = "draft.get";
    pub const HISTORY_LIST: &str = "history.list";
    pub const FOLDERS_SET: &str = "folders.set";
    pub const SETTINGS_SET: &str = "settings.set";
    // History and undo (phase 3).
    pub const THREAD_TURNS: &str = "thread.turns";
    pub const TURN_FILES: &str = "turn.files";
    pub const TURN_PATCH: &str = "turn.patch";
    pub const REWIND_PREVIEW: &str = "rewind.preview";
    pub const REWIND_APPLY: &str = "rewind.apply";
    pub const REWIND_UNDO: &str = "rewind.undo";
    pub const THREAD_FORK: &str = "thread.fork";
    pub const THREAD_MARK: &str = "thread.mark";
    pub const THREAD_RENAME: &str = "thread.rename";
    pub const THREADS_SEARCH: &str = "threads.search";
    pub const SESSIONS_SCAN: &str = "sessions.scan";
    pub const SESSIONS_IMPORT: &str = "sessions.import";
    pub const IMPORT_CANCEL: &str = "import.cancel";
    pub const SESSION_PREVIEW: &str = "session.preview";
    pub const STORE_INFO: &str = "store.info";
    /// Asks G7 Link to show a thread (the launcher's "Rewind in G7 Link"):
    /// the host sends the `ui.open` event to G7 Link's connections.
    pub const UI_OPEN: &str = "ui.open";
    /// G7 Link says who is at this PC and what its phones show (phase 5);
    /// only to a host that offers `cap::PRESENCE`.
    pub const UI_PRESENCE: &str = "ui.presence";
    // Source control (phase 4): only to a host that offers `cap::GIT`.
    pub const GIT_STATUS: &str = "git.status";
    pub const GIT_PATCH: &str = "git.patch";
    pub const GIT_REVIEW: &str = "git.review";
    pub const GIT_COMMIT: &str = "git.commit";
    pub const GIT_PUSH: &str = "git.push";
    pub const GIT_FETCH: &str = "git.fetch";
    pub const GIT_BRANCHES: &str = "git.branches";
    pub const GIT_SWITCH: &str = "git.switch";
    pub const GIT_JOB: &str = "git.job";
    pub const GIT_STOP: &str = "git.stop";
    pub const WORKTREE_LIST: &str = "worktree.list";
    pub const WORKTREE_REMOVE: &str = "worktree.remove";
    pub const GH_STATUS: &str = "gh.status";
    pub const PR_VIEW: &str = "pr.view";
    pub const PR_CREATE: &str = "pr.create";
    pub const PR_MERGE: &str = "pr.merge";
    pub const PR_READY: &str = "pr.ready";
    pub const PR_METHODS: &str = "pr.methods";
    pub const PR_LIST: &str = "pr.list";
    // Reply on the PC (0.1.21): only to a host that offers `cap::PLACE`.
    pub const SESSION_PLACE: &str = "session.place";
    /// G7 Link ends the process a followed session runs in, to continue the
    /// session here (Move to G7); only to a host that offers `cap::MOVE`.
    pub const SESSION_CLOSE: &str = "session.close";
    /// A launcher or G7 Link asks G7 Link to continue a thread on a phone
    /// (phase 5); only to a host that offers `cap::HANDOFF`.
    pub const UI_HANDOFF: &str = "ui.handoff";
    /// The launcher asks G7 Link for one photo from a phone's camera, and
    /// G7 Link answers with `ui.photo.done`; only to a host that offers `cap::PHOTO`.
    pub const UI_PHOTO: &str = "ui.photo";
    pub const UI_PHOTO_DONE: &str = "ui.photo.done";
    /// The launcher that asked no longer wants the photo (`{}`): its
    /// `ui.photo` answers `cancelled` and G7 Link gets `ui.photo.cancel`.
    pub const UI_PHOTO_STOP: &str = "ui.photo.stop";
    /// G7 Link answers a `ui.phone` event, and says when the user stopped an
    /// agent using an app; only to a host that offers `cap::PHONE_USE`.
    pub const UI_PHONE_DONE: &str = "ui.phone.done";
    pub const UI_PHONE_STOP: &str = "ui.phone.stop";
    /// The user has the app now: the request waits until they give it back.
    pub const UI_PHONE_HOLD: &str = "ui.phone.hold";
    /// G7 Link switches what a phone shows beside a thread (phase 5, wave
    /// 3); only to a host that offers `cap::BESIDE`.
    pub const UI_BESIDE: &str = "ui.beside";
    // Project scripts (phase 6): only to a host that offers `cap::SCRIPTS`.
    pub const SCRIPT_RUN: &str = "script.run";
    pub const SCRIPT_STOP: &str = "script.stop";
    pub const SCRIPT_RUNS: &str = "script.runs";
    pub const SCRIPT_OUTPUT: &str = "script.output";
    // Pull request detail (phase 6): only to a host that offers `cap::PR_DETAIL`.
    pub const PR_DETAIL: &str = "pr.detail";
    pub const PR_DIFF: &str = "pr.diff";
}

/// What a client says it understands (`HelloParams.caps`) and what a host
/// offers (`HelloResult.caps`).
pub mod cap {
    /// The client understands item kind `reasoning` and the item fields
    /// added with it; a client without it gets reasoning as a tool step.
    pub const ITEMS2: &str = "items2";
    /// The host takes `message` with a `deny` answer.
    pub const DENY_MESSAGE: &str = "deny_message";
    /// The host has the phase 2 methods: models and modes, the queue and
    /// steering, questions, plans, files, commands, images, drafts.
    pub const CONTROL: &str = "control";
    /// The client understands item kinds `plan` and `question` and mode
    /// `plan`; a client without it gets them as [`super::Item::legacy`] and
    /// [`super::ThreadInfo::legacy`] make them.
    pub const ITEMS3: &str = "items3";
    /// The host has the thread database and what it brings: `threads.search`,
    /// `thread.mark`, `thread.rename`, `store.info`, `sessions.scan`,
    /// `sessions.import`, `session.preview`, and `threads.list`'s `show`.
    pub const HISTORY: &str = "history";
    /// The host keeps restore points and offers `thread.turns`, `turn.files`,
    /// `turn.patch`, `rewind.*` and `thread.fork`.
    pub const UNDO: &str = "undo";
    /// Host: it takes `ui.presence` from G7 Link and keeps `HostSettings.limit_alarm`.
    /// Client: it gets the `ui.presence` event (a launcher or G7 Link only).
    pub const PRESENCE: &str = "presence";
    /// The host has source control (phase 4): the `git.*`, `worktree.*`,
    /// `gh.status` and `pr.*` methods, the `git.changed` and `git.progress`
    /// events, and the fields that go with them.
    pub const GIT: &str = "git";
    /// The host has `session.place` (reply on the PC, 0.1.21): where a
    /// followed session runs, for G7 Link to find its window.
    pub const PLACE: &str = "place";
    /// Host: it has `ui.handoff`. Client (G7 Link): it takes the `ui.handoff`
    /// event and sends the thread to the phone.
    pub const HANDOFF: &str = "handoff";
    /// Host: it has `ui.photo` and `ui.photo.done`. Client (G7 Link): it
    /// takes the `ui.photo` and `ui.photo.cancel` events.
    pub const PHOTO: &str = "photo";
    /// Host: it has `ui.beside`, and lists the ports a thread's agent
    /// listens on (`ThreadInfo.ports`). Client (G7 Link): it takes the
    /// `ui.beside` event and sends the pane to the phone.
    pub const BESIDE: &str = "beside";
    /// Host: it has project scripts (phase 6): `script.*`, `Folder.scripts`
    /// and `ThreadInfo.runs`. Client: it gets the `script.progress` event.
    pub const SCRIPTS: &str = "scripts";
    /// Host: it has `pr.detail` and `pr.diff`, and `purpose: review`.
    pub const PR_DETAIL: &str = "pr_detail";
    /// Host: Move to G7. `session.place` fills `SessionPlace.continue_block`,
    /// and `session.close` ends the session's process for G7 Link.
    pub const MOVE: &str = "move";
    /// Host: it has `ui.phone.done` and `ui.phone.stop`. Client (G7 Link): a
    /// phone may be reachable for an agent to use an app on; it takes the
    /// `ui.phone` and `ui.phone.cancel` events.
    pub const PHONE_USE: &str = "phone_use";
    /// What this host offers.
    pub const HOST: [&str; 15] = [
        ITEMS2,
        DENY_MESSAGE,
        CONTROL,
        HISTORY,
        UNDO,
        PRESENCE,
        GIT,
        PLACE,
        HANDOFF,
        PHOTO,
        BESIDE,
        SCRIPTS,
        PR_DETAIL,
        MOVE,
        PHONE_USE,
    ];
}

pub mod event {
    pub const THREAD_STATE: &str = "thread.state";
    pub const THREAD_ITEM: &str = "thread.item";
    pub const THREAD_DELTA: &str = "thread.delta";
    pub const APPROVAL_REQUESTED: &str = "approval.requested";
    pub const APPROVAL_RESOLVED: &str = "approval.resolved";
    pub const THREAD_DONE: &str = "thread.done";
    pub const THREAD_REMOVED: &str = "thread.removed";
    pub const AGENTS_CHANGED: &str = "agents.changed";
    pub const FOLDERS_CHANGED: &str = "folders.changed";
    pub const UI_OPEN: &str = "ui.open";
    pub const SESSION_STATE: &str = "session.state";
    pub const SESSION_REMOVED: &str = "session.removed";
    pub const SESSION_ITEM: &str = "session.item";
    pub const SETTINGS_CHANGED: &str = "settings.changed";
    pub const QUESTION_REQUESTED: &str = "question.requested";
    pub const QUESTION_RESOLVED: &str = "question.resolved";
    pub const DRAFT_CHANGED: &str = "draft.changed";
    pub const THREAD_TURN: &str = "thread.turn";
    pub const THREAD_CUT: &str = "thread.cut";
    pub const IMPORT_PROGRESS: &str = "import.progress";
    pub const SESSIONS_SCANNED: &str = "sessions.scanned";
    pub const UI_PRESENCE: &str = "ui.presence";
    pub const GIT_CHANGED: &str = "git.changed";
    pub const GIT_PROGRESS: &str = "git.progress";
    pub const UI_HANDOFF: &str = "ui.handoff";
    pub const UI_PHOTO: &str = "ui.photo";
    pub const UI_PHOTO_CANCEL: &str = "ui.photo.cancel";
    pub const UI_PHONE: &str = "ui.phone";
    pub const UI_PHONE_CANCEL: &str = "ui.phone.cancel";
    pub const UI_BESIDE: &str = "ui.beside";
    pub const SCRIPT_PROGRESS: &str = "script.progress";
}
