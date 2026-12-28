// SPDX-License-Identifier: GPL-3.0-or-later
//! `Agents` and `AgentTimeline`: the Agents page. `Agents` holds the lists,
//! the open thread or session and the setup as properties (JSON QML reads)
//! and takes the page's requests; `AgentTimeline` is the open view's rows as
//! a list model. The rows are computed off the GUI thread
//! (`agents::rerender`); the model applies the exact changes by key, so
//! streaming text changes only its last block.

use std::pin::Pin;

use cxx_qt::Threading;
use cxx_qt_lib::{QString, QUrl};

use crate::{agents, state::Changes};

mod composer;
mod history;
mod page;
mod source;
#[cfg(test)]
mod tests;
mod timeline;

use timeline::AgentTimelineRust;
#[cfg(test)]
use timeline::{USER_ROLE, first_item, role_id, role_value};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// "idle", "connecting", "connected", "not_running", "not_installed" or "failed".
        #[qproperty(QString, status)]
        /// `{ status, following, agents: [...], folders: [...] }` (JSON).
        #[qproperty(QString, setup)]
        /// Threads, waiting first, then the newest (JSON).
        #[qproperty(QString, threads)]
        /// Sessions started on this PC outside G7, in the host's order (JSON).
        #[qproperty(QString, sessions)]
        /// Threads waiting for an answer and sessions that certainly need you.
        #[qproperty(i32, needs_you)]
        /// "", "thread" or "session".
        #[qproperty(QString, open_kind)]
        #[qproperty(QString, open_id)]
        /// The open row, with the same fields as its list row (JSON).
        #[qproperty(QString, open_info)]
        /// The open thread's oldest waiting request (JSON object, `{}` for none).
        #[qproperty(QString, ask)]
        /// How many more of its requests wait behind that one.
        #[qproperty(i32, asks_waiting)]
        /// The open view's newest tool steps, oldest first (JSON).
        #[qproperty(QString, steps)]
        /// The files the open view's edits changed (JSON).
        #[qproperty(QString, changes)]
        /// Earlier items can be read.
        #[qproperty(bool, more)]
        /// A read is running.
        #[qproperty(bool, loading)]
        /// A request is running.
        #[qproperty(bool, busy)]
        /// Where the save dialog suggests saving the waiting export, as a
        /// file URL ("" while none waits).
        #[qproperty(QString, export_file)]
        /// The agent host is out of date and threads run on it; restarting
        /// it finishes the update.
        #[qproperty(bool, outdated)]
        /// The host can't list sessions started on this PC until it's updated.
        #[qproperty(bool, sessions_unsupported)]
        /// The open thread's request can be denied with words for the agent.
        #[qproperty(bool, can_say_why)]
        /// The user hid the thread list (it stays hidden across restarts).
        #[qproperty(bool, list_hidden)]
        /// The user hid the details beside the transcript.
        #[qproperty(bool, inspector_hidden)]
        /// The user hid the app's sidebar while on the Agents page (it
        /// stays hidden across restarts; other pages always show it).
        #[qproperty(bool, nav_hidden)]
        /// The question the dock shows rather than a request (JSON, `{}` for none).
        #[qproperty(QString, question)]
        /// The open thread's composer around its text: the model control,
        /// the queue, the images, the limit line, a draft offered (JSON).
        #[qproperty(QString, composer)]
        /// The `@` or `/` list over the composer (JSON, `{}` for none).
        #[qproperty(QString, popup)]
        /// Text the composer must take: `{ gen, n, text, cursor }` (JSON).
        #[qproperty(QString, composer_set)]
        /// The new-thread form's model control, quick picks and folder (JSON).
        #[qproperty(QString, new_picker)]
        /// The new-thread form's folder tree: `{ "<place>": { entries, more, loading, failed } }` (JSON).
        #[qproperty(QString, places)]
        /// A phone's folder add someone at this PC is asked about:
        /// `{ id, device, deviceName, place, name }` (JSON, `{}` for none).
        #[qproperty(QString, folder_prompt)]
        /// The Archived or Snoozed shelf's threads (JSON; `null` for the main list).
        #[qproperty(QString, shelf)]
        /// The list's search and its hits by thread (JSON).
        #[qproperty(QString, search)]
        /// "Bring in earlier sessions" (JSON, `{}` while it's closed).
        #[qproperty(QString, bring_in)]
        /// The diff (JSON, `{}` while it's closed).
        #[qproperty(QString, diff)]
        /// The rewind dialog (JSON, `{}` while it's closed).
        #[qproperty(QString, rewind)]
        /// The message to scroll to and light up: `{ gen, n, item }` (JSON).
        #[qproperty(QString, focus)]
        /// The open thread's source control: strip, panel, dialogs (JSON, `{}` for none).
        #[qproperty(QString, git)]
        /// The Pull Requests view (JSON, `{}` while it's closed).
        #[qproperty(QString, prs)]
        /// Setup's Source control and the new thread's worktree (JSON).
        #[qproperty(QString, git_setup)]
        /// The open thread's Run menu and run panel (JSON, `{}` for none).
        #[qproperty(QString, runs)]
        /// The pull request view (JSON, `{}` while it's closed).
        #[qproperty(QString, pr_detail)]
        type Agents = super::AgentsRust;

        /// The page is on screen (or left).
        #[qinvokable]
        fn page_visible(self: &Agents, visible: bool);
        /// The window is the active one (or stopped being it, or was hidden).
        #[qinvokable]
        fn window_active(self: &Agents, active: bool);
        #[qinvokable]
        fn start_host(self: &Agents);
        /// Restarts an outdated host now (the user agreed its threads stop).
        #[qinvokable]
        fn restart_host(self: &Agents);
        #[qinvokable]
        fn refresh(self: &Agents);
        /// Adds a folder by its local path (after the user confirmed it).
        #[qinvokable]
        fn add_folder(self: &Agents, path: &QString);
        #[qinvokable]
        fn remove_folder(self: &Agents, id: &QString);
        /// Adds the folder a session runs in (confirmed), then continues the session.
        #[qinvokable]
        fn add_folder_and_continue(self: &Agents, path: &QString, session_id: &QString);
        /// The new-thread form's "Open the folder dialog…": adds the folder and selects it.
        #[qinvokable]
        fn add_folder_for_new_thread(self: &Agents, path: &QString);
        /// Reads the folders in a place of the form's tree ("": the roots) from `offset`.
        #[qinvokable]
        fn read_places(self: &Agents, place: &QString, offset: i32);
        /// Adds a folder of the form's tree (by place) and selects it.
        #[qinvokable]
        fn add_place(self: &Agents, place: &QString);
        /// The answer to a phone's folder add: Allow, or Not now.
        #[qinvokable]
        fn folder_prompt_answer(self: &Agents, allow: bool);
        /// Turns following sessions started outside G7 on or off.
        #[qinvokable]
        fn set_following(self: &Agents, on: bool);
        #[qinvokable]
        fn open_thread(self: &Agents, id: &QString);
        #[qinvokable]
        fn open_session(self: &Agents, id: &QString);
        #[qinvokable]
        fn close(self: &Agents);
        /// Starts a thread in `mode` (one of the agent's: "ask", "accept_edits",
        /// "auto", "plan", "full") and opens it.
        #[qinvokable]
        fn start(self: &Agents, agent: &QString, folder_id: &QString, prompt: &QString, mode: &QString);
        /// Sends the composer's message; while the agent works it steers or
        /// waits its turn by the user's setting, `other` (Alt+Enter) the other.
        #[qinvokable]
        fn send(self: &Agents, text: &QString, other: bool);
        /// Stops the open thread's turn.
        #[qinvokable]
        fn stop(self: &Agents);
        /// Answers an approval: "allow", "deny" or "allow_thread".
        #[qinvokable]
        fn answer(self: &Agents, token: &QString, decision: &QString);
        #[qinvokable]
        fn delete_thread(self: &Agents, id: &QString);
        /// Deletes a thread; `remove_worktree`: its worktree too.
        #[qinvokable]
        fn delete_thread_with(self: &Agents, id: &QString, remove_worktree: bool);
        #[qinvokable]
        fn open_in_terminal(self: &Agents);
        #[qinvokable]
        fn load_earlier(self: &Agents);
        #[qinvokable]
        fn continue_session(self: &Agents, id: &QString);
        #[qinvokable]
        fn copy(self: &Agents, text: &QString);
        /// Copies the open thread or session as Markdown.
        #[qinvokable]
        fn copy_markdown(self: &Agents);
        /// Gets the open thread or session as Markdown; `exportFile` then
        /// says where the save dialog starts.
        #[qinvokable]
        fn export_markdown(self: &Agents);
        /// Saves the waiting export to the file the dialog chose.
        #[qinvokable]
        fn save_export(self: &Agents, url: &QString);
        /// The save dialog closed without saving.
        #[qinvokable]
        fn drop_export(self: &Agents);
        /// Opens or closes a row (a tool, a group, a thought, the fold, a file).
        #[qinvokable]
        fn toggle(self: &Agents, key: &QString);
        /// Wraps a code block's long lines, or stops.
        #[qinvokable]
        fn toggle_wrap(self: &Agents, key: &QString);
        /// Copies a row's source: a code block, a command, an output; with
        /// `i:<item id>`, a whole message. False when there's nothing.
        #[qinvokable]
        fn copy_text(self: &Agents, key: &QString) -> bool;
        /// The composer's text or cursor changed (`typed`: by the user, not
        /// the page). The cursor is in UTF-16 units, as QML counts.
        #[qinvokable]
        fn composer_edited(self: &Agents, text: &QString, cursor: i32, typed: bool);
        /// Moves the `@` or `/` list's selection.
        #[qinvokable]
        fn popup_move(self: &Agents, by: i32);
        /// Inserts a row of the list (`-1`: the selected one): `{ text,
        /// cursor, action }` for the composer ("" when nothing was chosen).
        #[qinvokable]
        fn popup_choose(self: &Agents, index: i32) -> QString;
        #[qinvokable]
        fn popup_close(self: &Agents);
        /// Up (`older`) or Down through prompts sent from this PC:
        /// `{ text }`, or "" when there's nothing that way.
        #[qinvokable]
        fn history_step(self: &Agents, older: bool) -> QString;
        /// Takes the draft another device offered.
        #[qinvokable]
        fn use_draft(self: &Agents);
        /// Adds pictures to the next message, as a JSON list of file URLs.
        #[qinvokable]
        fn add_images(self: &Agents, urls: &QString);
        /// Adds the clipboard's image to the next message; false when it has none.
        #[qinvokable]
        fn paste_image(self: &Agents) -> bool;
        #[qinvokable]
        fn remove_image(self: &Agents, id: &QString);
        /// Add image's Paste: the clipboard's image, or a line saying why not.
        #[qinvokable]
        fn paste_from_menu(self: &Agents);
        /// "Take a photo with <phone>" (`device`: its id, as `cameras` lists it).
        #[qinvokable]
        fn take_photo(self: &Agents, device: &QString);
        /// The strip's Cancel while a photo is awaited.
        #[qinvokable]
        fn cancel_photo(self: &Agents);
        /// "Continue on <phone>" (`device`: its id, as `handoff` lists it).
        #[qinvokable]
        fn handoff(self: &Agents, device: &QString);
        /// The phone beside the PC (`device`: its id, as `beside` names it)
        /// shows `pane` of the open thread: "changes", "plan" or "requests".
        #[qinvokable]
        fn beside(self: &Agents, device: &QString, pane: &QString);
        /// "Open in browser": the open thread's dev server on `port`.
        #[qinvokable]
        fn open_server(self: &Agents, port: i32);
        /// "Open on <phone>" (`device`: its id, as `server` lists it).
        #[qinvokable]
        fn open_server_on(self: &Agents, port: i32, device: &QString);
        /// The first message on screen ("" while the newest are shown).
        #[qinvokable]
        fn reading_at(self: &Agents, item_id: &QString);
        /// The new-thread form shows this agent and folder.
        #[qinvokable]
        fn new_form(self: &Agents, agent: &QString, folder: &QString);
        /// A pick in the model control (`what`: "model", "custom", "effort",
        /// "mode"), for the new-thread form or the open thread.
        #[qinvokable]
        fn pick(self: &Agents, new_form: bool, what: &QString, value: &QString);
        /// While it works, a new message "steer"s it or "queue"s.
        #[qinvokable]
        fn set_follow_up(self: &Agents, word: &QString);
        /// "send_now", "remove" or "edit" (with `text`) a queued message.
        #[qinvokable]
        fn queue(self: &Agents, op: &QString, id: &QString, text: &QString);
        /// Implements a plan in `mode`, any of the agent's modes but "plan"
        /// ("": the one the folder remembers for the agent).
        #[qinvokable]
        fn implement(self: &Agents, item_id: &QString, mode: &QString);
        /// Picks an option of the shown ask (one past them: "Something else").
        #[qinvokable]
        fn question_pick(self: &Agents, index: i32);
        /// The secret ask's masked field changed.
        #[qinvokable]
        fn question_secret(self: &Agents, text: &QString);
        /// The next ask (`next`) or the one before.
        #[qinvokable]
        fn question_step(self: &Agents, next: bool);
        #[qinvokable]
        fn question_send(self: &Agents);
        #[qinvokable]
        fn question_dismiss(self: &Agents);
        /// A folder's "Use my MCP servers here".
        #[qinvokable]
        fn set_folder_mcp(self: &Agents, id: &QString, on: bool);
        /// "Keep this PC awake while an agent works".
        #[qinvokable]
        fn set_keep_awake(self: &Agents, on: bool);
        /// "Tell me when a limit resets".
        #[qinvokable]
        fn set_limit_alarm(self: &Agents, on: bool);
        /// The composer gained or lost the keyboard.
        #[qinvokable]
        fn composer_focus(self: &Agents, focused: bool);
        /// Denies the request with the user's words for the agent.
        #[qinvokable]
        fn deny_with_message(self: &Agents, token: &QString, text: &QString);
        /// Where a row's link `index` goes, as JSON `{ href, text, shown }`
        /// ("" for none): `href` with its host in ASCII, `shown` when its
        /// text is its target (it opens without asking).
        #[qinvokable]
        fn link_target(self: &Agents, key: &QString, index: i32) -> QString;
        /// Opens a row's link `index` (after the page showed where it goes).
        #[qinvokable]
        fn open_link(self: &Agents, key: &QString, index: i32);
        /// The theme's colours for code, as JSON `{ keyword: "#…", … }`.
        #[qinvokable]
        fn set_code_colors(self: &Agents, json: &QString);
        /// Hides or shows the thread list; remembered.
        #[qinvokable]
        fn hide_list(self: &Agents, hidden: bool);
        /// Hides or shows the details beside the transcript; remembered.
        #[qinvokable]
        fn hide_inspector(self: &Agents, hidden: bool);
        /// Hides or shows the app's sidebar on the Agents page; remembered.
        #[qinvokable]
        fn hide_nav(self: &Agents, hidden: bool);
        /// The list shows "main", "archived" or "snoozed".
        #[qinvokable]
        fn show_shelf(self: &Agents, shelf: &QString);
        /// Marks threads (a JSON list of ids, at most 50): "pin", "unpin",
        /// "archive", "unarchive", "unread", "read", "snooze" (until
        /// `until_ms`) or "unsnooze".
        #[qinvokable]
        fn mark(self: &Agents, ids: &QString, what: &QString, until_ms: f64);
        #[qinvokable]
        fn rename(self: &Agents, id: &QString, title: &QString);
        /// Searches threads 150 ms after the last change.
        #[qinvokable]
        fn search_threads(self: &Agents, query: &QString, archived: bool);
        /// Opens a search hit's thread at its message (`seq` "0": the newest).
        #[qinvokable]
        fn open_hit(self: &Agents, thread: &QString, seq: &QString);
        /// "Bring in earlier sessions" opens: the host looks for sessions.
        #[qinvokable]
        fn import_open(self: &Agents);
        #[qinvokable]
        fn import_close(self: &Agents);
        #[qinvokable]
        fn import_query(self: &Agents, query: &QString);
        /// "all", "claude" or "codex".
        #[qinvokable]
        fn import_agent(self: &Agents, agent: &QString);
        #[qinvokable]
        fn import_more(self: &Agents);
        #[qinvokable]
        fn import_pick(self: &Agents, id: &QString);
        /// Picks every session of a folder, or leaves them.
        #[qinvokable]
        fn import_pick_group(self: &Agents, key: &QString);
        #[qinvokable]
        fn import_clear(self: &Agents);
        /// Brings in the sessions picked, or only `only`.
        #[qinvokable]
        fn import_start(self: &Agents, only: &QString);
        #[qinvokable]
        fn import_cancel(self: &Agents);
        /// Looks at a session before bringing it in.
        #[qinvokable]
        fn preview_open(self: &Agents, id: &QString);
        #[qinvokable]
        fn preview_close(self: &Agents);
        /// Opens what a turn changed, at `path` ("" for its first file).
        #[qinvokable]
        fn diff_open(self: &Agents, turn: i32, path: &QString);
        /// "turn" or "thread".
        #[qinvokable]
        fn diff_scope(self: &Agents, scope: &QString);
        #[qinvokable]
        fn diff_select(self: &Agents, index: i32);
        /// The next (1) or previous (-1) file.
        #[qinvokable]
        fn diff_step(self: &Agents, by: i32);
        #[qinvokable]
        fn diff_close(self: &Agents);
        /// Opens the dialog that asks before rewinding to before `turn`.
        #[qinvokable]
        fn rewind_open(self: &Agents, turn: i32);
        /// "both", "conversation" or "files".
        #[qinvokable]
        fn rewind_choose(self: &Agents, choice: &QString);
        /// "Also undo the changes made after the agent finished".
        #[qinvokable]
        fn rewind_later(self: &Agents, on: bool);
        /// The Rewind button gained or lost the keyboard.
        #[qinvokable]
        fn rewind_focus(self: &Agents, focused: bool);
        /// Rewind: "click", or "key" (counts only on the button reached with Tab).
        #[qinvokable]
        fn rewind_apply(self: &Agents, how: &QString);
        #[qinvokable]
        fn rewind_close(self: &Agents);
        /// The conversation back to before `turn`, its message in the composer.
        #[qinvokable]
        fn edit_from_here(self: &Agents, turn: i32);
        /// Undoes the open thread's last rewind.
        #[qinvokable]
        fn undo_rewind(self: &Agents);
        /// A new thread from the open one, through `turn`; it opens.
        #[qinvokable]
        fn fork_turn(self: &Agents, turn: i32);
        /// A folder's "Keep a restore point for each turn".
        #[qinvokable]
        fn set_folder_checkpoints(self: &Agents, id: &QString, on: bool);
        /// Reads what the host keeps, for Setup.
        #[qinvokable]
        fn store_info(self: &Agents);
        /// Starts a thread in a new worktree on `branch`, from `base` ("" for
        /// the folder's current commit).
        #[qinvokable]
        fn start_worktree(
            self: &Agents,
            agent: &QString,
            folder_id: &QString,
            prompt: &QString,
            mode: &QString,
            branch: &QString,
            base: &QString,
        );
        /// A worktree branch for a new thread from its first words.
        #[qinvokable]
        fn worktree_branch(self: &Agents, words: &QString) -> QString;
        /// Whether `name` may be a new branch (the host checks again).
        #[qinvokable]
        fn branch_name_ok(self: &Agents, name: &QString) -> bool;
        /// The source-control panel opens (it reads, fetches) or closes.
        #[qinvokable]
        fn git_panel(self: &Agents, open: bool);
        /// Fetches and reads the status and pull request again.
        #[qinvokable]
        fn git_refresh(self: &Agents);
        #[qinvokable]
        fn git_tick(self: &Agents, path: &QString, on: bool);
        #[qinvokable]
        fn git_tick_all(self: &Agents, on: bool);
        /// A field changed: "message", "title" or "body".
        #[qinvokable]
        fn git_field(self: &Agents, which: &QString, text: &QString);
        /// "Use the thread's title" in the commit message.
        #[qinvokable]
        fn git_use_title(self: &Agents);
        /// "Use <agent>'s message": "message" or "pr".
        #[qinvokable]
        fn git_use_offer(self: &Agents, which: &QString);
        /// "Ask <agent> to write it": "commit" or "pr".
        #[qinvokable]
        fn git_ask(self: &Agents, purpose: &QString);
        /// Commits the ticked files (`all`: every file, past the list's 2,000).
        #[qinvokable]
        fn git_commit(self: &Agents, all: bool);
        /// "Reload" after the files changed.
        #[qinvokable]
        fn git_reload(self: &Agents);
        /// Stops the running commit or push.
        #[qinvokable]
        fn git_stop(self: &Agents);
        /// Pushes, to `remote` ("" for the branch's own).
        #[qinvokable]
        fn git_push(self: &Agents, remote: &QString);
        #[qinvokable]
        fn git_branch_menu(self: &Agents, open: bool);
        #[qinvokable]
        fn git_branch_query(self: &Agents, query: &QString);
        /// Switches (`create`: a new branch; `carry`: with the changes, confirmed).
        #[qinvokable]
        fn git_switch(self: &Agents, branch: &QString, create: bool, carry: bool);
        /// "New branch first…": the push follows the new branch.
        #[qinvokable]
        fn git_new_branch_then_push(self: &Agents);
        /// The pull request dialog opens or closes.
        #[qinvokable]
        fn pr_form(self: &Agents, open: bool);
        /// Opens a pull request (after a push when the branch isn't pushed).
        #[qinvokable]
        fn pr_create(self: &Agents, title: &QString, body: &QString, base: &QString, draft: bool);
        #[qinvokable]
        fn pr_merge_open(self: &Agents);
        /// "squash", "merge" or "rebase".
        #[qinvokable]
        fn pr_merge_method(self: &Agents, method: &QString);
        /// "I've looked".
        #[qinvokable]
        fn pr_merge_looked(self: &Agents, on: bool);
        /// The Merge button gained or lost the keyboard.
        #[qinvokable]
        fn pr_merge_focus(self: &Agents, focused: bool);
        /// Merge: "click", or "key" (counts only on the button reached with Tab).
        #[qinvokable]
        fn pr_merge(self: &Agents, how: &QString);
        #[qinvokable]
        fn pr_merge_close(self: &Agents);
        /// Mark ready.
        #[qinvokable]
        fn pr_ready(self: &Agents);
        /// Opens a pull request's or check's page, on a signed-in GitHub host only.
        #[qinvokable]
        fn open_pr_url(self: &Agents, url: &QString);
        /// The Pull Requests list: "mine", "review" or "folder" (`folder_id`, "" for the open thread's).
        #[qinvokable]
        fn prs_open(self: &Agents, show: &QString, folder_id: &QString);
        #[qinvokable]
        fn prs_close(self: &Agents);
        #[qinvokable]
        fn prs_refresh(self: &Agents);
        /// Setup's Source control: the GitHub CLI (`refresh`: "Check again") and the worktrees.
        #[qinvokable]
        fn git_setup_read(self: &Agents, refresh: bool);
        /// A folder's "Keep in step with the remote".
        #[qinvokable]
        fn set_follow_remote(self: &Agents, id: &QString, on: bool);
        /// Removes a worktree's folder (its branch stays), or forgets a missing one.
        #[qinvokable]
        fn worktree_remove(self: &Agents, id: &QString, forget: bool);
        /// Removes the open thread's worktree.
        #[qinvokable]
        fn worktree_remove_open(self: &Agents);
        /// The branches a new worktree in `folder_id` may start from.
        #[qinvokable]
        fn read_bases(self: &Agents, folder_id: &QString);
        /// The new-thread form drops a failed worktree's lines.
        #[qinvokable]
        fn creating_clear(self: &Agents);
        /// A quote chip of rows `first`..`last` of the diff's file.
        #[qinvokable]
        fn quote_add(self: &Agents, first: i32, last: i32);
        #[qinvokable]
        fn quote_remove(self: &Agents, index: i32);
        /// Opens what isn't committed in the open thread's folder, at `path`.
        #[qinvokable]
        fn diff_uncommitted(self: &Agents, path: &QString);
        /// The run panel opens (it reads the thread's runs) or closes.
        #[qinvokable]
        fn run_panel(self: &Agents, open: bool);
        /// Runs one of the open thread's folder's scripts (a person's press).
        #[qinvokable]
        fn script_run(self: &Agents, script_id: &QString);
        #[qinvokable]
        fn script_stop(self: &Agents, run: &QString);
        /// Shows a run's output.
        #[qinvokable]
        fn run_select(self: &Agents, run: &QString);
        /// "Copy output": the run's kept lines.
        #[qinvokable]
        fn run_copy(self: &Agents, run: &QString);
        /// "Add to message": the run's newest lines into the composer; nothing is sent.
        #[qinvokable]
        fn run_quote(self: &Agents, run: &QString);
        /// Saves a folder's whole script list: `[{ id?, name, command }]`.
        #[qinvokable]
        fn scripts_save(self: &Agents, folder_id: &QString, json: &QString);
        /// A folder's "Phones can run these".
        #[qinvokable]
        fn set_phone_scripts(self: &Agents, folder_id: &QString, on: bool);
        /// The pull request view: `repo` and `number` from a list row, or ""
        /// and 0 for the open thread's own.
        #[qinvokable]
        fn pr_detail_open(self: &Agents, repo: &QString, number: i32);
        #[qinvokable]
        fn pr_detail_close(self: &Agents);
        #[qinvokable]
        fn pr_detail_refresh(self: &Agents);
        /// Opens a changed file of the pull request in the diff view.
        #[qinvokable]
        fn pr_detail_file(self: &Agents, path: &QString);
        /// "Ask <agent> to review it": one message in the view's thread.
        #[qinvokable]
        fn pr_ask_review(self: &Agents);
        /// "Ask in a new thread…": a new thread in `folder_id` with `agent`, in
        /// `mode`, that reviews pull request `number` of `repo` (the host checks both).
        #[qinvokable]
        fn pr_review_new_thread(
            self: &Agents,
            agent: &QString,
            folder_id: &QString,
            mode: &QString,
            repo: &QString,
            number: i32,
        );
    }

    impl cxx_qt::Threading for Agents {}
    impl cxx_qt::Initialize for Agents {}

    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    unsafe extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, count)]
        type AgentTimeline = super::AgentTimelineRust;
    }

    // Inherited from QAbstractListModel.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(
            self: Pin<&mut AgentTimeline>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut AgentTimeline>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(
            self: Pin<&mut AgentTimeline>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut AgentTimeline>);
        #[inherit]
        #[cxx_name = "beginResetModel"]
        unsafe fn begin_reset_model(self: Pin<&mut AgentTimeline>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        unsafe fn end_reset_model(self: Pin<&mut AgentTimeline>);
        #[inherit]
        fn index(self: &AgentTimeline, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut AgentTimeline>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );
    }

    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &AgentTimeline, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &AgentTimeline) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &AgentTimeline, parent: &QModelIndex) -> i32;
        /// The row of a key, or -1.
        #[qinvokable]
        #[cxx_name = "rowOfKey"]
        fn row_of_key(self: &AgentTimeline, key: &QString) -> i32;
        /// The first row of an item, or -1.
        #[qinvokable]
        #[cxx_name = "rowOfItem"]
        fn row_of_item(self: &AgentTimeline, item_id: &QString) -> i32;
        /// The item of the row at `row` or the first one after it that has
        /// one ("" for none).
        #[qinvokable]
        #[cxx_name = "itemIdAt"]
        fn item_id_at(self: &AgentTimeline, row: i32) -> QString;
        /// The key of the row at `row` ("" for none).
        #[qinvokable]
        #[cxx_name = "keyAt"]
        fn key_at(self: &AgentTimeline, row: i32) -> QString;
        /// The open thread's rows are about to change: the page notes what the
        /// reader sees. Not when they're all replaced.
        #[qsignal]
        #[cxx_name = "rowsChanging"]
        fn rows_changing(self: Pin<&mut AgentTimeline>);
        /// All of those changes are in: the page puts the reader back there.
        #[qsignal]
        #[cxx_name = "rowsSettled"]
        fn rows_settled(self: Pin<&mut AgentTimeline>);
    }

    impl cxx_qt::Threading for AgentTimeline {}
    impl cxx_qt::Initialize for AgentTimeline {}
}

#[derive(Default)]
pub struct AgentsRust {
    status: QString,
    setup: QString,
    threads: QString,
    sessions: QString,
    needs_you: i32,
    open_kind: QString,
    open_id: QString,
    open_info: QString,
    ask: QString,
    asks_waiting: i32,
    steps: QString,
    changes: QString,
    more: bool,
    loading: bool,
    busy: bool,
    export_file: QString,
    outdated: bool,
    sessions_unsupported: bool,
    can_say_why: bool,
    list_hidden: bool,
    inspector_hidden: bool,
    nav_hidden: bool,
    question: QString,
    composer: QString,
    popup: QString,
    composer_set: QString,
    new_picker: QString,
    places: QString,
    folder_prompt: QString,
    shelf: QString,
    search: QString,
    bring_in: QString,
    diff: QString,
    rewind: QString,
    focus: QString,
    git: QString,
    prs: QString,
    git_setup: QString,
    runs: QString,
    pr_detail: QString,
    /// What was last shown, to set only what changed.
    last: Option<agents::View>,
}

impl cxx_qt::Initialize for qobject::Agents {
    fn initialize(self: Pin<&mut Self>) {
        super::subscribe(self.qt_thread(), Changes::AGENTS, Self::refresh_view);
        self.refresh_view();
    }
}

/// `href` as the page shows and opens it: an internationalised host in its
/// ASCII (punycode) form, everything else percent-encoded.
fn ascii_url(href: &str) -> String {
    let url = QUrl::from(&QString::from(href));
    if !url.is_valid() {
        return href.to_owned();
    }
    String::from_utf8_lossy(url.to_encoded().as_slice()).into_owned()
}
