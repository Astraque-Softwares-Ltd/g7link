// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Agents page reads: one struct of properties, built from what the
//! bridge keeps.

use g7_agents::api::{self, AgentInfo, Can, ThreadInfo};
use g7link_core::DeviceId;
use serde_json::{Value, json};

use super::*;

// ---- The Agents page ----

/// Everything the page's `Agents` object shows, read on the GUI thread.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct View {
    pub status: String,
    pub setup: String,
    pub threads: String,
    pub sessions: String,
    pub needs_you: i32,
    pub open_kind: String,
    pub open_id: String,
    pub open_info: String,
    /// The oldest request waiting in the open thread (`{}` for none).
    pub ask: String,
    /// Requests waiting behind it.
    pub asks_waiting: i32,
    pub steps: String,
    pub changes: String,
    pub more: bool,
    pub loading: bool,
    pub busy: bool,
    /// Where the save dialog suggests saving the waiting export ("" for none).
    pub export_path: String,
    /// The host is out of date and threads run on it: restarting finishes the update.
    pub outdated: bool,
    /// The host can't list sessions started on this PC until it's updated.
    pub sessions_unsupported: bool,
    /// A request can be denied with words for the agent.
    pub can_say_why: bool,
    /// The user hid the thread list.
    pub list_hidden: bool,
    /// The user hid the details beside the transcript.
    pub inspector_hidden: bool,
    /// The user hid the app's sidebar while on this page.
    pub nav_hidden: bool,
    /// The question the dock shows, when it shows one rather than a request
    /// (`{}` for none).
    pub question: String,
    /// The open thread's composer: the model control, the queue, the images,
    /// the limit line, a draft offered (JSON).
    pub composer: String,
    /// The `@` or `/` list over the composer (`{}` for none).
    pub popup: String,
    /// Text the composer must take: `{ gen, n, text, cursor }`.
    pub composer_set: String,
    /// The new-thread form's model control, quick picks and folder (JSON).
    pub new_picker: String,
    /// The new-thread form's folder tree, by place (JSON).
    pub places: String,
    /// A phone's folder add being asked about here (JSON, `{}` for none).
    pub folder_prompt: String,
    /// The Archived or Snoozed shelf's threads (JSON; `null` for the main list).
    pub shelf: String,
    /// The list's search and its hits, grouped by thread (JSON).
    pub search: String,
    /// "Bring in earlier sessions" (JSON, `{}` while it's closed).
    pub import: String,
    /// The diff (JSON, `{}` while it's closed).
    pub diff: String,
    /// The rewind dialog (JSON, `{}` while it's closed).
    pub rewind: String,
    /// The message the page scrolls to and lights up: `{ gen, n, item }`.
    pub focus: String,
    /// The open thread's source control: its strip, panel and dialogs (JSON).
    pub git: String,
    /// The Pull Requests view (JSON, `{}` while it's closed).
    pub prs: String,
    /// Setup's Source control and the new thread's worktree fields (JSON).
    pub git_setup: String,
    /// The open thread's Run menu and run panel (JSON, `{}` for none).
    pub runs: String,
    /// The pull request view (JSON, `{}` while it's closed).
    pub pr_detail: String,
}

pub(crate) fn view() -> View {
    let home = dirs::home_dir();
    // Taken first: the rows' lock is never taken while the state's is held,
    // nor presence's.
    let palette = bridge().render().palette.clone();
    let phones = presence::shown();
    // Phones that can take a photo, that a thread can be handed to, and
    // that can open a dev server.
    let cameras = photo::cameras();
    let handoff_phones = handoff::shown_phones();
    let server_phones = ports::phones(&handoff_phones);
    let s = lock();
    let now = now_ms();
    let threads = listed_threads(&s.threads, now);
    let row_of = |t: &ThreadInfo| {
        let mut row = full_thread_row(t, &s.agents, now);
        source::add_folder_strip(&s.source, t, &mut row);
        row
    };
    let open = s.open.as_ref();
    // The phone that shows the open thread or session: "open on Pixel".
    let open_on = |thread: Option<&str>, session: Option<&str>| {
        json!(presence::open_on(&phones, thread, session).unwrap_or_default())
    };
    let open_info = match open {
        Some(o) if o.kind == OpenKind::Thread => s.threads.get(&o.id).map(|t| {
            let mut row = row_of(t);
            row["open_on"] = open_on(Some(&o.id), None);
            // "Continue on <phone>" in its menu.
            row["handoff"] = json!(
                handoff_phones
                    .iter()
                    .map(|(id, name)| json!({ "id": id.to_string(), "name": name }))
                    .collect::<Vec<_>>()
            );
            // "Pixel shows Changes", with a menu to switch it.
            row["beside"] = beside::header(&phones, &o.id);
            // "A server is listening on port 5173".
            row["server"] = ports::line(&ports::of(t), &server_phones);
            row
        }),
        Some(o) if o.kind == OpenKind::Preview => s
            .import
            .as_ref()
            .and_then(|i| i.found.iter().find(|f| f.id == o.id))
            .map(|f| history_page::preview_row(f, &s.folders, home.as_deref())),
        Some(o) => s.sessions.iter().find(|x| x.id == o.id).map(|x| {
            let mut row = session_row(x, home.as_deref());
            // The page may add the folder the session runs in; this stays on the PC.
            row["cwd"] = json!(x.cwd);
            row["open_on"] = open_on(None, Some(&o.id));
            row
        }),
        None => None,
    };
    let (ask, question, asks_waiting) = match open {
        Some(o) => dock_json(o, &s, &palette),
        None => (json!({}), json!({}), 0),
    };
    let composer = match open.filter(|o| o.kind == OpenKind::Thread) {
        Some(o) => composer_json(&s, o, &cameras),
        None => json!({}),
    };
    View {
        status: word(&s.status),
        setup: setup_json(&s, home.as_deref()),
        threads: Value::Array(threads.iter().map(|t| row_of(t)).collect()).to_string(),
        sessions: Value::Array(s.sessions.iter().map(|x| session_row(x, home.as_deref())).collect())
            .to_string(),
        needs_you: needs_you(s.threads.values(), &s.sessions),
        open_kind: match open.map(|o| o.kind) {
            Some(OpenKind::Thread) => "thread".into(),
            Some(OpenKind::Session) => "session".into(),
            Some(OpenKind::Preview) => "preview".into(),
            None => String::new(),
        },
        open_id: open.map(|o| o.id.clone()).unwrap_or_default(),
        open_info: open_info.unwrap_or_else(|| json!({})).to_string(),
        ask: ask.to_string(),
        asks_waiting,
        steps: steps_json(open.map_or(&[][..], |o| &o.entries)).to_string(),
        changes: open.map_or_else(|| json!([]), |o| changes_json(&o.entries, &o.left_out)).to_string(),
        more: open.is_some_and(|o| o.more),
        loading: open.is_some_and(|o| o.loading),
        busy: s.busy > 0,
        export_path: s.export.as_ref().map(|e| e.path.to_string_lossy().into_owned()).unwrap_or_default(),
        outdated: s.outdated,
        sessions_unsupported: s.sessions_unsupported,
        can_say_why: s.says_why && open.is_some_and(|o| o.kind == OpenKind::Thread),
        list_hidden: s.panels.list_hidden,
        inspector_hidden: s.panels.inspector_hidden,
        nav_hidden: s.panels.nav_hidden,
        question: question.to_string(),
        composer: composer.to_string(),
        popup: open.map_or_else(|| json!({}), |o| popup_json(&s, o)).to_string(),
        composer_set: open
            .map_or_else(
                || json!({}),
                |o| {
                    let (n, text, cursor) = &o.composer.set;
                    json!({ "gen": o.generation, "n": n, "text": text, "cursor": cursor })
                },
            )
            .to_string(),
        new_picker: new_thread::picker_json(&s).to_string(),
        places: s.places.json().to_string(),
        folder_prompt: phone_folders::prompt_json(s.folder_prompt.as_ref()).to_string(),
        shelf: s
            .shelf
            .as_ref()
            .map_or(Value::Null, |(_, list)| Value::Array(list.iter().map(row_of).collect()))
            .to_string(),
        search: s.search.json(&s.threads).to_string(),
        import: s
            .import
            .as_ref()
            .map_or_else(|| json!({}), |i| i.json(&s.folders, home.as_deref()))
            .to_string(),
        diff: s.diff.as_ref().map_or_else(|| json!({}), history::Diff::json).to_string(),
        rewind: rewind_json(&s).to_string(),
        focus: open
            .and_then(|o| Some(json!({ "gen": o.generation, "n": o.focus_n, "item": focused(o)?.item.id })))
            .unwrap_or_else(|| json!({}))
            .to_string(),
        git: source::git_json(&s).to_string(),
        prs: source::prs_json(&s).to_string(),
        git_setup: source::setup_json(&s).to_string(),
        runs: scripts::runs_json(&s).to_string(),
        pr_detail: review::json(&s).to_string(),
    }
}

/// The message a search hit is about; a hit among steps left out shows the
/// answer they led to.
pub(super) fn focused(open: &OpenView) -> Option<&Arc<Entry>> {
    let seq = open.focus?;
    let run = open.left_out.iter().find(|l| l.has(seq) && open.is_left_out(seq));
    open.entries.iter().find(|e| match run {
        Some(run) => e.item.seq > run.to,
        None => e.item.seq == seq,
    })
}

/// The rewind dialog, with its thread's agent and folder.
fn rewind_json(s: &BridgeState) -> Value {
    let Some(rewind) = s.rewind.as_ref() else { return json!({}) };
    let info = s.threads.get(&rewind.thread_id);
    rewind.json(
        info.map(|t| t.agent.display_name()).unwrap_or_default(),
        info.map(|t| t.folder_label.as_str()).unwrap_or_default(),
    )
}

/// The dock: the request it shows (`{}` when it shows a question or
/// nothing), the question it shows, and how many more wait behind it.
/// Requests and questions take turns by when they came.
pub(super) fn dock_json(open: &OpenView, s: &BridgeState, palette: &CodePalette) -> (Value, Value, i32) {
    let all = control::waiting(&open.asks, &open.questions);
    let held = |t: &str| open.guard.held(t);
    let Some(at) = control::shown(&all, held) else { return (json!({}), json!({}), 0) };
    let total = all.len();
    let more = i32::try_from(total - 1).unwrap_or(i32::MAX);
    match all[at] {
        control::Waiting::Approval(a) => {
            let mut shown = approval_json(a, at + 1, total, held(&a.token), palette);
            if a.phone.is_some()
                && let Some(thread) = s.threads.get(&a.thread_id)
            {
                // Who gets the pictures.
                shown["phone"]["maker"] = json!(thread.agent.maker());
            }
            (shown, json!({}), more)
        }
        control::Waiting::Question(q) => {
            let mut shown =
                if open.answering.token() == q.token { open.answering.json(q) } else { json!({}) };
            if let Some(ask) = q.asks.get(open.answering.at()).filter(|_| shown.is_object()) {
                // The agent's words as the timeline renders them: escaped, inline code kept.
                shown["styled"] = json!(rows::inline_markup(&ask.text, palette));
                if let Some(options) = shown["options"].as_array_mut() {
                    for (option, o) in options.iter_mut().zip(&ask.options) {
                        option["styled"] = json!(rows::inline_markup(&o.label, palette));
                    }
                }
            }
            let info = s.threads.get(&q.thread_id);
            let question = json!({
                "token": q.token,
                "itemId": q.item_id,
                "secret": q.secret,
                "created_ms": q.created_ms,
                "position": at + 1,
                "total": total,
                "held": held(&q.token),
                "agentName": info.map(|t| t.agent.display_name()).unwrap_or_default(),
                "ask": shown,
            });
            (json!({}), question, more)
        }
    }
}

/// The open thread's composer, as the page draws it around the text.
/// `cameras`: the phones Add image offers a photo from.
fn composer_json(s: &BridgeState, open: &OpenView, cameras: &[(usize, DeviceId, String)]) -> Value {
    let Some(info) = s.threads.get(&open.id) else { return json!({}) };
    let agent = s.agents.iter().find(|a| a.id == info.agent);
    let setting = control::Setting::of_thread(info);
    let c = &open.composer;
    let images: Vec<Value> = c
        .images
        .iter()
        .map(|i| json!({ "id": i.id, "name": i.name, "thumb": s.thumbs.get(&i.id).cloned().unwrap_or_default() }))
        .collect();
    let hint =
        c.commands.as_deref().and_then(|cmds| control::command_hint(&c.text, cmds)).unwrap_or_default();
    let takes_images = s.control && agent.is_some_and(|a| control::takes_images(a, info.model.as_deref()));
    let cameras: Vec<Value> = cameras
        .iter()
        .filter(|_| takes_images)
        .map(|(_, id, name)| json!({ "id": id.to_string(), "name": name }))
        .collect();
    json!({
        "control": s.control,
        "picker": agent.map_or_else(
            || json!({}),
            |a| {
                let mut picker = control::picker_json(a, &setting, info.answered_model.as_deref());
                // What Implement runs in unless another mode is chosen.
                picker["implementMode"] = json!(control::mode_word(implement_mode(s, &info.id)));
                picker["implementModes"] = json!(control::modes_json(a, &setting, implement_mode(s, &info.id), false));
                picker
            },
        ),
        "canSteer": agent.is_some_and(|a| a.can(Can::Steer)),
        "images": takes_images,
        // "Take a photo with <phone>", and the phone a photo is awaited from.
        "cameras": cameras,
        "photoFrom": photo::waiting_for(&s.photo, &open.id).unwrap_or_default(),
        "commands": s.control && agent.is_some_and(|a| a.can(Can::Commands)),
        "queue": control::queue_json(info),
        "limit": control::limit_line(agent),
        "limitTold": limit_told(s.limit_alarm, agent, now_ms()),
        "followUp": word(&s.prefs.follow_up),
        "pending": images,
        "adding": c.adding,
        "imageError": c.image_error,
        "offer": c.offer.as_ref().map(|(_, by)| by.clone()).unwrap_or_default(),
        "hint": hint,
        "questionWaits": !open.questions.is_empty(),
        // Edit from here: the message is back in the composer until it's sent
        // or the rewind is undone ("Editing your message · Cancel").
        "editing": editing(open, info),
        // Ctrl+Shift+D opens this turn's changes (0: no turn changed a file).
        "lastChanged": history::last_changed_turn(&open.turns).unwrap_or(0),
    })
}

/// This PC will say when the agent's reached limit (the one the composer's
/// line shows) resets: its alarm is on, and the CLI gave a time the host
/// arms, within 8 days (§V5). Nothing resumes then; the user sends.
pub(super) fn limit_told(alarm: Option<bool>, agent: Option<&AgentInfo>, now_ms: u64) -> bool {
    let reached = agent.and_then(|a| a.limits.iter().find(|l| l.state == api::LimitState::Reached));
    alarm == Some(true)
        && reached
            .and_then(|l| l.resets_ms)
            .is_some_and(|at| at > now_ms && at - now_ms <= api::LIMIT_ALARM_AHEAD_MS)
}

/// The thread was rewound with Edit from here and can still be undone.
pub(super) fn editing(open: &OpenView, info: &ThreadInfo) -> bool {
    info.undo.is_some_and(|u| u.until_ms > now_ms())
        && open
            .entries
            .iter()
            .rev()
            .find_map(|e| e.item.notice.filter(|n| history::render_notice(*n).is_some_and(rows::is_undoable)))
            .is_some_and(|n| n == api::NoticeKind::EditFromHere)
}

/// Whether the host takes a denial with the user's words: phones are then
/// offered `agent.say_why`.
pub fn says_why() -> bool {
    lock().says_why
}

/// The host offers phase 2's controls, so phones may use them (`agent.control`).
pub fn offers_control() -> bool {
    lock().control
}

/// The host can close a session for Move to G7, so phones may ask for one
/// beside a reply (`agent.move`).
pub fn offers_move() -> bool {
    lock().moves
}

/// The host is connected, so phones may browse this PC's folders and add
/// one (`agent.places`, §15).
pub fn offers_places() -> bool {
    lock().client.is_some()
}

/// Someone at this PC answered a phone's folder add: Allow or Not now.
pub fn folder_prompt_answer(allow: bool) {
    phone_folders::answer(allow);
}

/// What the setup area shows, as JSON: `{ status, following, agents:
/// [...], folders: [...] }`. Only this PC sees the plan, the version and
/// folder paths.
pub(super) fn setup_json(s: &BridgeState, home: Option<&std::path::Path>) -> String {
    let agents: Vec<_> = s
        .agents
        .iter()
        .map(|a| {
            json!({
                "id": a.id.as_str(),
                "name": a.name,
                "installed": a.installed,
                "signedIn": a.signed_in,
                "version": a.version.clone().unwrap_or_default(),
                "auth": a.auth.as_ref().map(word).unwrap_or_default(),
                "plan": a.plan.clone().unwrap_or_default(),
                "loginHint": a.login_hint,
                "problem": a.problem.clone().unwrap_or_default(),
                "limits": control::limits_json(&a.limits),
                "mcpSwitch": a.can(Can::McpSwitch),
            })
        })
        .collect();
    // The most recently used first, with what its newest thread ran.
    let lasts = control::lasts(s.threads.values());
    let folders: Vec<_> = new_thread::by_use(&s.folders)
        .into_iter()
        .map(|f| {
            json!({
                "id": f.id,
                "label": f.label,
                "path": f.path,
                "shownPath": shown_path(&f.path, home),
                "exists": f.exists,
                "usedMs": f.used_ms,
                "repo": f.repo,
                "last": lasts.get(&f.id).map_or(Value::Null, |l| new_thread::last_json(s, l)),
                "mcp": f.mcp,
                "mcpSeen": f.mcp_seen.iter().map(|m| json!({ "agent": m.agent.as_str(), "names": m.names })).collect::<Vec<_>>(),
                "checkpoints": f.checkpoints,
                "followRemote": f.follow_remote,
                "scripts": scripts::folder_json(s, f),
            })
        })
        .collect();
    json!({
        "status": word(&s.status),
        "following": s.following,
        "agents": agents,
        "folders": folders,
        "control": s.control,
        "keepAwake": s.keep_awake,
        "limitAlarm": s.limit_alarm,
        "followUp": word(&s.prefs.follow_up),
        "history": s.history,
        "undo": s.undo,
        // The host keeps project scripts (Setup's Scripts on each folder).
        "scripts": s.scripts.cap,
        // Replies from phones into sessions here: "ready", "extension" (the
        // companion is missing or older than 1.5), "keyboard", or "" (not asked).
        "reply": reply::setup(),
        "store": s.store.map_or_else(|| json!({}), |i| json!({
            "threads": i.threads,
            "archived": i.archived,
            "bytes": i.bytes,
            "checkpointBytes": i.checkpoint_bytes,
            "found": i.found,
        })),
    })
    .to_string()
}

/// `path` with the home folder written `~`.
pub(super) fn shown_path(path: &str, home: Option<&std::path::Path>) -> String {
    let Some(home) = home.and_then(|h| h.to_str()).filter(|h| h.len() > 1) else { return path.to_owned() };
    match path.strip_prefix(home) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}
