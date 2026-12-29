// SPDX-License-Identifier: GPL-3.0-or-later
//! Agents on this PC: G7 Link connects to the agent host (`g7-agents`, a
//! private local socket), keeps what the Agents page shows, relays threads
//! and the sessions started on this PC outside G7 to phones with the
//! `agents` and `agent_sessions` toggles through the core
//! (docs/protocol/agents.md), and answers their requests.
//!
//! It connects to a host that is already running at start, without starting
//! one, so the sidebar's count is right; it starts the host when the Agents
//! page is open, the user asked, or a phone may use it.
//!
//! The PC's own notifications about agents come from the host, never from
//! here. A folder's path and a session's working directory never leave the
//! PC: phones get a folder's id and name.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[cfg(test)]
use g7_agents::api::{Item, Mode, State};
use g7_agents::{
    api::{
        self, AgentId, AgentInfo, ErrorCode, Folder, Origin, OriginKind, Question, Session, ThreadInfo,
        ThreadReadParams, ThreadSendParams, UiViewingParams,
    },
    client::{self, Client, ClientError},
};
use g7_agents_render as render;
use g7link_core::{AgentCatalog, AgentFailure, AgentFolderLast, AgentReply, AgentRequest, DeviceId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};

use crate::{core_host, i18n::tr, state::Changes};

mod beside;
mod choices;
mod composer;
mod connection;
mod control;
mod events;
mod exchanges;
mod handoff;
mod history;
mod history_page;
#[cfg(test)]
mod history_tests;
mod images;
pub(crate) mod new_thread;
mod open_view;
mod opening;
mod page;
mod page_requests;
mod page_rows;
mod phone_folders;
mod phone_requests;
pub(crate) mod phone_use;
mod photo;
mod ports;
mod presence;
mod questions;
pub(crate) mod reply;
pub(crate) mod review;
mod rows;
pub(crate) mod scripts;
pub(crate) mod source;
mod source_relay;
#[cfg(test)]
mod source_tests;
mod terminal;
#[cfg(test)]
mod tests;
mod timeline;
mod transcript;
mod view;
mod wire;

pub(crate) use beside::switch as switch_beside;
use choices::{PREFS_FILE, continue_mode, folder_mode, implement_mode, new_form_setting};
pub(crate) use choices::{new_form, pick, set_follow_up};
use composer::{
    THUMB_PX, THUMBS_KEPT, flush_draft, may_send, popup_json, read_draft, read_history, save_draft,
    walk_away_facts,
};
#[cfg(test)]
use composer::{apply_remote_draft, choose, draft_due};
pub(crate) use composer::{
    composer_edited, handoff_to, history_step, popup_choose, popup_close, popup_move, reading_at, use_draft,
};
use connection::{Relay, connected_client, device_name, run, watch_hello};
#[cfg(test)]
use connection::{Want, follow, hello};
use events::{guard_followup, relay_event, upsert_session};
pub(crate) use exchanges::toggle;
use exchanges::wire_left_out;
#[cfg(test)]
use exchanges::{Gather, OPEN_ITEMS, Page};
pub(crate) use history_page::{
    diff_close, diff_open, diff_scope, diff_select, diff_step, diff_uncommitted, edit_from_here, fork_turn,
    import_agent, import_cancel, import_clear, import_close, import_more, import_open, import_pick,
    import_pick_group, import_query, import_start, mark, open_hit, preview_close, preview_open, rename,
    rewind_apply, rewind_choose, rewind_close, rewind_focus, rewind_later, rewind_open, search,
    set_folder_checkpoints, show_shelf, store_info, undo_rewind,
};
use images::{add_image, drop_image_on_host, finish_adding, image_failed, image_room, read_thumb};
pub(crate) use images::{add_images, paste_from_menu, paste_image, remove_image};
pub(crate) use open_view::UiUpdate;
#[cfg(test)]
use open_view::append;
use open_view::{DeltaGate, DeltaOutcome, Entry, OpenKind, OpenView, Popup, now_ms, toggle_key};
pub(crate) use opening::{
    add_folder_and_continue, close, continue_session, delete_thread, load_earlier, open_in_terminal,
    open_session, open_thread,
};
use opening::{load, open_at};
pub(crate) use page::{
    add_folder, attach_ui, page_visible, refresh, remove_folder, restart_host, set_folder_mcp, set_following,
    set_keep_awake, set_limit_alarm, start_host, take_ui, window_active,
};
use page::{added_folder, busy, folder_error, following, sync_viewing, wanted_viewing};
use page_requests::{
    Request, guard_event, new_thread_params, open_id, outdated_host, page_request, request_error,
};
pub(crate) use page_requests::{answer, composer_focus, deny_with_message, send, start_thread, stop_thread};
use page_rows::{
    approval_json, changes_json, full_thread_row, listed_threads, needs_you, session_row, steps_json,
};
#[cfg(test)]
use page_rows::{ask_json, thread_row};
pub(crate) use phone_requests::handle_request;
use phone_requests::{PhoneWatches, draft_changed_here};
#[cfg(test)]
use phone_requests::{WatchConn, WatchPlan, export_reply};
pub(crate) use photo::{cancel as cancel_photo, take as take_photo};
pub(crate) use ports::{open_in_browser as open_server, open_on as open_server_on};
pub(crate) use questions::{
    implement, question_dismiss, question_pick, question_secret, question_send, question_step, queue,
};
use questions::{question_requested, question_resolved};
pub(crate) use rows::{CodePalette, LinkRef, ModelRow, Role, RoleValue, RowOp};
#[cfg(test)]
pub(crate) use rows::{Extra, model_row};
use timeline::{Feed, Render, RenderGate, rerender, reset_rows};
#[cfg(test)]
use timeline::{Snapshot, snapshot};
#[cfg(test)]
use transcript::export_path;
pub(crate) use transcript::{
    copy, copy_markdown, copy_text, drop_export, export_markdown, link, open_link, save_export,
    set_code_colors, toggle_wrap,
};
pub(crate) use view::{
    View, folder_prompt_answer, offers_control, offers_move, offers_places, says_why, view,
};
#[cfg(test)]
use view::{dock_json, limit_told, setup_json};
use view::{editing, shown_path};
#[cfg(test)]
use wire::PHONE_ASK_COMMAND;
use wire::{
    answered_by, asked_outcome, catalog, catalog_folder, error_code, failure, guessed_needs_you, item,
    started_by, this_pc_name, wire_image, wire_last_of, wire_lasts, wire_question, word,
};
pub(crate) use wire::{ask, session, thread};

/// Longest wait between attempts to start and reach the host while it's wanted.
const BACKOFF_MAX: Duration = Duration::from_secs(30);
/// How often a host that isn't running is looked for, without starting it.
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// How long a phone's request waits for the host to be reached.
const CONNECT_WAIT: Duration = Duration::from_secs(4);
/// How long a phone's request may take here; the core gives up at 15 s.
const REQUEST_LIMIT: Duration = Duration::from_secs(12);
/// Threads remembered for asks and finished turns (the host keeps at most 200).
const KNOWN_THREADS: usize = 200;
/// Threads the page lists.
const LISTED_THREADS: usize = 100;
/// Items read from the host at a time: the most it gives.
const READ_PAGE: u32 = 200;
/// An item's text, detail and output are cut to this many bytes.
pub(crate) const ROW_TEXT: usize = 16_384;
/// Updates waiting for the timeline model; past this they make way for one `Reset`.
const UI_QUEUE: usize = 256;
/// Streaming text reaches the timeline at most this often (10 a second).
const DELTA_EVERY: Duration = Duration::from_millis(100);

/// The lists are shown again at most this often.
const LISTS_EVERY: Duration = Duration::from_millis(250);
/// The open view's tool steps shown in its timeline.
const STEPS_SHOWN: usize = 12;
/// A step's detail (its command) as the "Now" card shows it.
const STEP_DETAIL: usize = 400;
/// Host connections kept for phones following a session (one each).
const PHONE_WATCHES: usize = 2;

/// Whether the host can be reached, as the page says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Not looked for yet.
    #[default]
    Idle,
    Connecting,
    Connected,
    /// Installed but not running (and nothing asked to start it).
    NotRunning,
    NotInstalled,
    Failed,
}

// ---- The bridge ----

#[derive(Debug, Default)]
struct BridgeState {
    client: Option<Client>,
    /// Counts connections, so what was told one isn't taken as told the next.
    conn: u64,
    status: Status,
    /// The connected host is older than this build (or an upgrade replaced its
    /// program) and threads ran on it: it's replaced once none runs, or when
    /// the user restarts it.
    outdated: bool,
    /// The host doesn't know `sessions.list` (it's older).
    sessions_unsupported: bool,
    /// The host takes a denial with the user's words (`deny_message`).
    says_why: bool,
    /// The page's side panels the user closed.
    panels: Panels,
    /// The user changed them before the saved ones were read.
    panels_set: bool,
    agents: Vec<AgentInfo>,
    folders: Vec<Folder>,
    threads: HashMap<String, ThreadInfo>,
    /// Sessions started outside G7, in the host's order.
    sessions: Vec<Session>,
    /// The host follows sessions started outside G7 (`None`: not known).
    following: Option<bool>,
    /// The user started the host, or added a folder.
    user_started: bool,
    /// The Agents page is on screen.
    page_open: bool,
    /// G7 Link's window is the active one.
    window_active: bool,
    open: Option<OpenView>,
    /// What `ui.viewing` last told the host on connection `conn`.
    viewing_sent: Option<(u64, UiViewingParams)>,
    /// The page's requests that haven't answered yet.
    busy: u32,
    watches: PhoneWatches,
    next_gen: u64,
    /// An export waiting for the page's save dialog.
    export: Option<PendingExport>,
    /// The host offers phase 2's controls (`cap::CONTROL`): models, the
    /// queue, questions, plans, files, images, drafts.
    control: bool,
    /// The host ends a session's process for Move to G7 (`cap::MOVE`), and
    /// says where sessions run (`cap::PLACE`).
    moves: bool,
    /// Keep this PC awake while an agent works (`None`: not known).
    keep_awake: Option<bool>,
    /// Tell me when a limit resets (`None`: not known, or the host has no
    /// such alarm).
    limit_alarm: Option<bool>,
    /// Questions waiting, by thread, as the host announced them.
    questions: HashMap<String, Vec<Question>>,
    /// The page's own settings (the follow-up key, sticky choices).
    prefs: control::Prefs,
    /// The user changed them before the saved ones were read.
    prefs_set: bool,
    /// The new-thread form: its agent, folder and setting.
    new_form: NewForm,
    /// Image thumbnails as data URLs, by image id.
    thumbs: HashMap<String, String>,
    /// The host keeps threads in its store (`cap::HISTORY`): search, marks,
    /// shelves, bringing in sessions.
    history: bool,
    /// The host keeps restore points (`cap::UNDO`): turns, diffs, rewind, fork.
    undo: bool,
    /// The Archived or Snoozed shelf the list shows instead of the main one.
    shelf: Option<(api::ThreadShow, Vec<ThreadInfo>)>,
    search: history::Search,
    /// "Bring in earlier sessions", while it's open.
    import: Option<history::Import>,
    /// The diff of a turn or of the whole thread, while it's open.
    diff: Option<history::Diff>,
    /// The rewind dialog, while it's open.
    rewind: Option<history::Rewind>,
    /// What the host keeps (`store.info`), for Setup.
    store: Option<api::StoreInfo>,
    /// Source control: the open thread's panel, the Pull Requests list,
    /// worktrees (`cap::GIT`).
    source: source::Source,
    /// Photos from a phone's camera on their way (§V8.4).
    photo: photo::Photos,
    /// Project scripts: the open thread's runs, the run panel, Setup's lists (`cap::SCRIPTS`).
    scripts: scripts::Scripts,
    /// A pull request read in detail, while its view is open (`cap::PR_DETAIL`).
    review: review::Review,
    /// The new-thread form's folder tree (`places.list`).
    places: new_thread::Places,
    /// A phone's folder add someone at this PC is asked about (§15).
    folder_prompt: Option<phone_folders::Prompt>,
    /// Each folder's newest thread as the catalog phones have says it.
    sent_lasts: HashMap<String, AgentFolderLast>,
}

/// What the new-thread form is set to.
#[derive(Debug, Clone, Default)]
struct NewForm {
    agent: Option<AgentId>,
    folder: String,
    setting: control::Setting,
    /// The folder last added from the form: a note says what that allows.
    added: Option<String>,
}

/// Markdown fetched for "Export…", kept until it's saved or the dialog is closed.
#[derive(Default)]
struct PendingExport {
    path: std::path::PathBuf,
    text: String,
}

/// Never prints the transcript.
impl std::fmt::Debug for PendingExport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingExport").field("bytes", &self.text.len()).finish_non_exhaustive()
    }
}

impl BridgeState {
    fn next_gen(&mut self) -> u64 {
        self.next_gen += 1;
        self.next_gen
    }

    fn open_is(&self, kind: OpenKind, id: &str) -> bool {
        self.open.as_ref().is_some_and(|o| o.is(kind, id))
    }
}

#[derive(Debug, Default)]
struct ListsGate {
    last: Option<Instant>,
    scheduled: bool,
}

#[derive(Debug)]
struct Bridge {
    state: Mutex<BridgeState>,
    /// The open view's rows; never locked while `state` is held.
    render: Mutex<Render>,
    render_gate: Mutex<RenderGate>,
    feed: Mutex<Feed>,
    lists: Mutex<ListsGate>,
    wake: Notify,
    /// The user asked to restart an outdated host now.
    restart: Notify,
    /// One `ui.viewing` at a time, so the last one sent is the latest.
    viewing: tokio::sync::Mutex<()>,
    connected: watch::Sender<bool>,
}

impl Bridge {
    fn new() -> Self {
        Self {
            state: Mutex::default(),
            render: Mutex::default(),
            render_gate: Mutex::default(),
            feed: Mutex::default(),
            lists: Mutex::default(),
            wake: Notify::new(),
            restart: Notify::new(),
            viewing: tokio::sync::Mutex::new(()),
            connected: watch::Sender::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BridgeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn feed(&self) -> std::sync::MutexGuard<'_, Feed> {
        self.feed.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn render(&self) -> std::sync::MutexGuard<'_, Render> {
        self.render.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn render_gate(&self) -> std::sync::MutexGuard<'_, RenderGate> {
        self.render_gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_status(&self, status: Status) {
        let was = std::mem::replace(&mut self.lock().status, status);
        if was != status {
            changed();
        }
    }

    fn remember(&self, info: &ThreadInfo) {
        let mut s = self.lock();
        s.threads.insert(info.id.clone(), info.clone());
        if s.threads.len() > KNOWN_THREADS
            && let Some(oldest) = s.threads.values().min_by_key(|t| t.updated_ms).map(|t| t.id.clone())
        {
            s.threads.remove(&oldest);
        }
    }

    fn known(&self, thread_id: &str) -> Option<ThreadInfo> {
        self.lock().threads.get(thread_id).cloned()
    }

    /// Some thread the bridge knows is working or waiting.
    fn any_running(&self) -> bool {
        self.lock().threads.values().any(|t| t.state.is_running())
    }

    fn catalog(&self) -> AgentCatalog {
        let mut s = self.lock();
        let lasts = wire_lasts(s.threads.values());
        let catalog = catalog(&s.agents, &s.folders, &lasts);
        s.sent_lasts = lasts;
        catalog
    }

    /// The catalog again when a folder's newest thread, or what it ran,
    /// changed since phones were sent one (a start, a delete, a new model);
    /// `None` otherwise, so a turn sends nothing.
    fn catalog_if_lasts_changed(&self) -> Option<AgentCatalog> {
        let changed = {
            let s = self.lock();
            wire_lasts(s.threads.values()) != s.sent_lasts
        };
        changed.then(|| self.catalog())
    }

    /// Sends an update to the timeline model, if one is on screen; the rows
    /// are `after` once it's applied.
    fn send_ui(&self, update: UiUpdate, after: &[Arc<ModelRow>]) {
        let waker = {
            let mut feed = self.feed();
            if feed.waker.is_none() {
                return;
            }
            if !feed.push(update, after) {
                return;
            }
            feed.waker.clone()
        };
        if let Some(waker) = waker
            && !waker()
        {
            // The GUI went away; it reads everything again when it's back.
            *self.feed() = Feed::default();
        }
    }
}

fn bridge() -> &'static Bridge {
    static BRIDGE: OnceLock<Bridge> = OnceLock::new();
    BRIDGE.get_or_init(Bridge::new)
}

fn lock() -> std::sync::MutexGuard<'static, BridgeState> {
    bridge().lock()
}

/// The page's properties changed: it reads them again ([`view`]).
fn changed() {
    if let Some(host) = core_host::try_host() {
        host.hub.update(|_| Changes::AGENTS);
    }
}

/// The lists changed: shown again at most every 250 ms.
fn lists_changed() {
    let gate = &bridge().lists;
    let wait = {
        let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
        if g.scheduled {
            return;
        }
        g.scheduled = true;
        g.last.map_or(Duration::ZERO, |last| (last + LISTS_EVERY).saturating_duration_since(Instant::now()))
    };
    if core_host::try_host().is_none() {
        gate.lock().unwrap_or_else(|e| e.into_inner()).scheduled = false;
        return;
    }
    core_host::spawn(async move {
        tokio::time::sleep(wait).await;
        {
            let mut g = gate.lock().unwrap_or_else(|e| e.into_inner());
            g.scheduled = false;
            g.last = Some(Instant::now());
        }
        changed();
    });
}

/// Whether the host binary is on this PC: G7 Link then offers `agent.host`
/// and `agent.sessions`.
pub fn host_installed() -> bool {
    client::find_host_binary().is_some()
}

/// Starts the bridge: it connects to a running host at once, and starts the
/// host when the page, the user or a phone needs it.
pub fn start() {
    core_host::spawn(run());
    presence::start();
    reply::watch_setup();
    source::load_prefs();
    core_host::spawn(async {
        let read = tokio::task::spawn_blocking(|| {
            core_host::try_data_dir()
                .map(|dir| crate::atomic_file::read_json::<Panels>(&dir.join(PANELS_FILE)))
        });
        if let Ok(Some(panels)) = read.await {
            let mut s = lock();
            if !s.panels_set {
                s.panels = Panels::at_start(panels);
            }
            drop(s);
            changed();
        }
        let read = tokio::task::spawn_blocking(|| {
            core_host::try_data_dir()
                .map(|dir| crate::atomic_file::read_json::<control::Prefs>(&dir.join(PREFS_FILE)))
        });
        if let Ok(Some(mut prefs)) = read.await {
            prefs.choices.truncate(control::MAX_CHOICES);
            let mut s = lock();
            if !s.prefs_set {
                s.prefs = prefs;
            }
            drop(s);
            changed();
        }
    });
}

/// The page's side panels the user closed: the thread list, the details
/// beside the transcript, and the app's own sidebar while on this page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Panels {
    #[serde(default)]
    list_hidden: bool,
    #[serde(default)]
    inspector_hidden: bool,
    #[serde(default)]
    nav_hidden: bool,
}

impl Panels {
    /// The panels when the app starts: the thread list always shows (hiding
    /// it lasts until the app quits); the details and the sidebar are as the
    /// user left them.
    fn at_start(saved: Panels) -> Panels {
        Panels { list_hidden: false, ..saved }
    }

    /// These panels with the given ones changed (`None` leaves one as it is).
    fn with(
        self,
        list_hidden: Option<bool>,
        inspector_hidden: Option<bool>,
        nav_hidden: Option<bool>,
    ) -> Panels {
        Panels {
            list_hidden: list_hidden.unwrap_or(self.list_hidden),
            inspector_hidden: inspector_hidden.unwrap_or(self.inspector_hidden),
            nav_hidden: nav_hidden.unwrap_or(self.nav_hidden),
        }
    }
}

const PANELS_FILE: &str = "agents-panels.json";

/// The user shows or hides the thread list, the details or the app's
/// sidebar (`None` leaves one as it is). Saved at once, whole or not at all.
pub fn set_panels(list_hidden: Option<bool>, inspector_hidden: Option<bool>, nav_hidden: Option<bool>) {
    {
        let mut s = lock();
        let was = s.panels;
        s.panels = was.with(list_hidden, inspector_hidden, nav_hidden);
        s.panels_set = true;
        if s.panels == was {
            return;
        }
    }
    changed();
    let Some(dir) = core_host::try_data_dir() else { return };
    core_host::spawn(async move {
        // One save at a time, each of the newest state, so the last is the latest.
        static SAVING: Mutex<()> = Mutex::new(());
        let written = tokio::task::spawn_blocking(move || {
            let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
            let panels = lock().panels;
            crate::atomic_file::write_json(&dir.join(PANELS_FILE), &panels)
        })
        .await;
        if let Ok(Err(error)) = written {
            tracing::warn!(%error, "the Agents page's panels weren't saved");
        }
    });
}

/// Something that decides whether the host is wanted changed (a toggle).
pub fn wake() {
    bridge().wake.notify_one();
}

/// A phone was unpaired: it may have been the one that wanted the host. A
/// phone said what it shows: presence reads it now.
pub fn on_event(event: &g7link_core::NodeEvent) {
    match event {
        g7link_core::NodeEvent::DeviceRemoved(_) => wake(),
        g7link_core::NodeEvent::AgentViewing { .. } => presence::wake(),
        _ => {}
    }
}

/// A phone's photo for an agent ([`crate::continuity_camera::start_for`]):
/// to the host, never the clipboard.
pub(crate) fn photo_arrived(
    dest: &crate::continuity_camera::CaptureDest,
    request_id: &str,
    mime: &str,
    data: &[u8],
) {
    photo::arrived(dest, request_id, mime, data);
}

/// A capture for an agent ended without a photo.
pub(crate) fn photo_ended(
    dest: &crate::continuity_camera::CaptureDest,
    request_id: &str,
    ended: crate::continuity_camera::Ended,
) {
    photo::ended(dest, request_id, ended);
}
