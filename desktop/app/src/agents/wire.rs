// SPDX-License-Identifier: GPL-3.0-or-later
//! What phones get of agents, folders, threads, items, sessions and requests:
//! never a path or a plan.

use std::collections::HashMap;

use g7_agents::{
    api::{
        self, AgentId, AgentInfo, Approval, ApprovalOutcome, ErrorCode, Folder, ImageRef, Item, Origin,
        OriginKind, Question, Session, SessionState, ThreadInfo,
    },
    client::ClientError,
};
use g7link_core::{
    AgentAsk, AgentCatalog, AgentCatalogAgent, AgentCatalogFolder, AgentContext, AgentFailure,
    AgentFolderLast, AgentImage, AgentItem, AgentItemQuestion, AgentLimit, AgentMcp, AgentModel,
    AgentPlanStep, AgentPort, AgentQuestion, AgentQuestionAsk, AgentQuestionOption, AgentQueued,
    AgentRunBrief, AgentScript, AgentSession, AgentSessionLimit, AgentThread, AgentTool, AgentToolReview,
    DeviceId, agent,
};
use serde::Serialize;

use super::{control, history, lock, new_thread};
use crate::core_host;

// ---- Mapping (pure) ----

/// A wire word for one of the host's enums (they serialize as snake_case words).
pub(super) fn word<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// A folder's newest thread as phones get it (§15); `None` when it can't be sent.
fn wire_last(l: control::FolderLast) -> Option<AgentFolderLast> {
    AgentFolderLast {
        agent: l.agent.as_str().to_owned(),
        model: l.model,
        effort: l.effort,
        title: l.title,
        branch: l.branch,
    }
    .sanitized()
}

/// Each folder's newest thread as phones get it, by folder id.
pub(super) fn wire_lasts<'a>(
    threads: impl IntoIterator<Item = &'a ThreadInfo>,
) -> HashMap<String, AgentFolderLast> {
    control::lasts(threads).into_iter().filter_map(|(id, l)| Some((id, wire_last(l)?))).collect()
}

/// Folder `id`'s newest thread as phones get it.
pub(super) fn wire_last_of(id: &str) -> Option<AgentFolderLast> {
    control::folder_last(lock().threads.values(), id).and_then(wire_last)
}

/// A folder as phones get it: its id and name, never its path; `last`, its
/// newest thread.
pub(crate) fn catalog_folder(f: &Folder, last: Option<AgentFolderLast>) -> AgentCatalogFolder {
    AgentCatalogFolder {
        id: f.id.clone(),
        label: f.label.clone(),
        checkpoints: f.checkpoints,
        follow_remote: f.follow_remote,
        phone_scripts: f.phone_scripts,
        script_count: u8::try_from(f.scripts.len().min(api::MAX_SCRIPTS)).unwrap_or(u8::MAX),
        // A command reaches a phone only from a folder whose phones may run it.
        scripts: if f.phone_scripts {
            f.scripts
                .iter()
                .take(api::MAX_SCRIPTS)
                .map(|x| AgentScript { id: x.id.clone(), name: x.name.clone(), command: x.command.clone() })
                .collect()
        } else {
            Vec::new()
        },
        used: f.used_ms,
        repo: f.repo,
        last,
        modes: f
            .last_modes
            .iter()
            .map(|m| g7link_core::AgentFolderMode { agent: m.agent.as_str().to_owned(), mode: word(&m.mode) })
            .collect(),
    }
}

/// The catalog phones get: the agents with the modes each offers (a phone
/// may choose any), and the folders on this PC now, the most recently used
/// first and at most the wire's limit, each with its newest thread (`lasts`,
/// from [`wire_lasts`]) and the mode each agent last ran there.
pub(crate) fn catalog(
    agents: &[AgentInfo],
    folders: &[Folder],
    lasts: &HashMap<String, AgentFolderLast>,
) -> AgentCatalog {
    AgentCatalog {
        agents: agents
            .iter()
            .map(|a| AgentCatalogAgent {
                id: a.id.as_str().to_owned(),
                name: a.name.clone(),
                installed: a.installed,
                signed_in: a.signed_in,
                login_hint: a.login_hint.clone(),
                auth: a.auth.as_ref().map(word),
                models: a.models.iter().take(agent::MAX_MODELS).map(wire_model).collect(),
                can: a.can.iter().map(word).collect(),
                limits: a.limits.iter().take(agent::MAX_LIMITS).map(wire_limit).collect(),
                modes: a.modes.iter().take(agent::MAX_MODES).map(word).collect(),
            })
            .collect(),
        folders: new_thread::by_use(folders)
            .into_iter()
            .filter(|f| f.exists)
            .take(agent::MAX_FOLDERS)
            .map(|f| catalog_folder(f, lasts.get(&f.id).cloned()))
            .collect(),
        // Each phone's own `agent_push`: the core sets it for the phone it sends to.
        push: false,
        // Each phone's own `agent_folders`, likewise.
        add_folders: false,
    }
}

/// A model as phones get it: the note cut to the wire's limit.
fn wire_model(m: &api::ModelInfo) -> AgentModel {
    AgentModel {
        id: m.id.clone(),
        name: m.name.clone(),
        note: m.note.as_deref().map(|n| api::cut(n, agent::MAX_MODEL_NOTE_BYTES).to_owned()),
        is_default: m.default,
        efforts: m.efforts.clone(),
        default_effort: m.default_effort.clone(),
        images: m.images,
        short: m.short,
        exact: m.exact.clone(),
    }
}

/// A usage window as phones get it: the window, its use, its reset, its state; nothing else.
fn wire_limit(l: &api::Limit) -> AgentLimit {
    AgentLimit { window: l.window.clone(), used_pct: l.used_pct, resets: l.resets_ms, state: word(&l.state) }
}

pub(super) fn wire_image(i: &ImageRef) -> AgentImage {
    AgentImage { id: i.id.clone(), name: i.name.clone(), bytes: i.bytes, w: i.w, h: i.h }
}

/// A question as phones get it: a secret one without its asks.
pub(crate) fn wire_question(q: &Question, info: Option<&ThreadInfo>) -> AgentQuestion {
    let asks = if q.secret {
        Vec::new()
    } else {
        q.asks
            .iter()
            .map(|a| AgentQuestionAsk {
                id: a.id.clone(),
                header: a.header.clone(),
                text: a.text.clone(),
                multi: a.multi,
                other: a.other,
                secret: a.secret,
                options: a
                    .options
                    .iter()
                    .map(|o| AgentQuestionOption { label: o.label.clone(), note: o.note.clone() })
                    .collect(),
            })
            .collect()
    };
    AgentQuestion {
        token: q.token.clone(),
        thread: q.thread_id.clone(),
        thread_title: info.map(|t| t.title.clone()).unwrap_or_default(),
        agent: info.map_or(AgentId::Claude, |t| t.agent).as_str().to_owned(),
        item: q.item_id.clone(),
        secret: q.secret,
        asks,
        created: q.created_ms,
        expires: q.expires_ms,
    }
}

/// The phone that started a thread, if one did.
pub(super) fn started_by(info: &ThreadInfo) -> Option<DeviceId> {
    (info.origin.kind == OriginKind::Phone).then(|| info.origin.device_id.as_deref()?.parse().ok()).flatten()
}

/// The host's error code as a wire word: lowercase `[a-z0-9_]`, at most 40 bytes.
pub(super) fn error_code(code: &str) -> String {
    code.chars()
        .take(agent::MAX_ERROR_CODE_BYTES)
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect()
}

/// A thread as `phone` sees it (`from_phone` says whether it started it).
pub(crate) fn thread(info: &ThreadInfo, phone: Option<&DeviceId>) -> AgentThread {
    let mut wire = AgentThread {
        id: info.id.clone(),
        agent: info.agent.as_str().to_owned(),
        folder: info.folder_label.clone(),
        title: info.title.clone(),
        state: word(&info.state),
        mode: word(&info.mode),
        from_phone: phone.is_some() && started_by(info).as_ref() == phone,
        updated: info.updated_ms,
        asks: info.pending,
        summary: info.summary.clone(),
        error: info.error.as_ref().map(|e| e.message.clone()),
        error_code: info.error.as_ref().map(|e| error_code(&e.code)).filter(|c| !c.is_empty()),
        step: info.step.clone(),
        since: (info.state_since_ms > 0).then_some(info.state_since_ms),
        plan: info.plan.as_ref().map(|plan| {
            plan.iter()
                .map(|step| AgentPlanStep { text: step.text.clone(), status: word(&step.status) })
                .collect()
        }),
        model: info.model.clone(),
        effort: info.effort.clone(),
        answered_model: info.answered_model.clone(),
        queued: info
            .queued
            .iter()
            .map(|q| AgentQueued {
                id: q.id.clone(),
                text: q.text.clone(),
                truncated: false,
                by_name: (q.origin.kind == OriginKind::Phone).then(|| q.origin.device_name.clone()).flatten(),
                images: q.images.iter().map(wire_image).collect(),
                created: q.created_ms,
            })
            .collect(),
        queue_held: info.queue_held,
        context: info.context.map(|c| AgentContext { used: c.used, max: c.max }),
        // Counts only: a server's name never reaches a phone.
        mcp: info.mcp.as_ref().map(|m| AgentMcp {
            on: m.on,
            servers: u16::try_from(m.names.len())
                .unwrap_or(u16::MAX)
                .max(m.connected.saturating_add(m.need_login)),
            connected: m.connected,
            need_login: m.need_login,
        }),
        asking: info.asking,
        // Dev servers: a phone opens one that answers on the network.
        ports: info.ports.iter().map(|p| AgentPort::new(p.port, p.reach == api::Reach::Lan)).collect(),
        // Project scripts' runs (§12): names and states, never a command.
        runs: info
            .runs
            .iter()
            .take(g7link_core::scripts::MAX_THREAD_RUNS)
            .map(|r| AgentRunBrief {
                id: r.id.clone(),
                name: r.name.clone(),
                phase: word(&r.phase),
                exit: r.exit,
            })
            .collect(),
        ..Default::default()
    };
    history::wire_thread_extras(info, &mut wire);
    wire
}

/// An item as phones get it, with every field. The core sends a phone
/// without `agent.items2` a reasoning item as a tool step, and never sends
/// a phone an absolute path (`docs/protocol/agents.md` §2.4).
pub(crate) fn item(item: &Item) -> AgentItem {
    AgentItem {
        seq: item.seq,
        id: item.id.clone(),
        kind: word(&item.kind),
        when: item.ts_ms,
        text: item.text.clone(),
        truncated: item.truncated,
        tool: item.tool.as_ref().map(|t| AgentTool {
            name: t.name.clone(),
            title: t.title.clone(),
            detail: t.detail.clone(),
            status: word(&t.status),
            output: t.output.clone(),
            class: t.class.as_ref().map(word),
            path: t.path.clone(),
            by_rule: t.by_rule,
            review: t.review.as_ref().map(|r| AgentToolReview {
                status: word(&r.status),
                risk: r.risk.clone(),
                rationale: r.rationale.clone(),
            }),
        }),
        turn: item.turn,
        phase: item.phase.as_ref().map(word),
        end: item.end_ms,
        group: item.group.clone(),
        deny_of: item.deny_of.clone(),
        via: item.via.as_ref().map(word),
        images: item.images.iter().map(wire_image).collect(),
        plan_state: item.plan_state.as_ref().map(word),
        question: item.question.map(|q| AgentItemQuestion {
            count: q.count,
            secret: q.secret,
            outcome: q.outcome.as_ref().map(word),
            // Who answered, for a phone: the item's origin.
            by_name: q.outcome.and(item.origin.as_ref()).and_then(|by| answered_by(by, this_pc_name)),
        }),
        notice: item.notice.as_ref().map(word),
    }
}

/// A guessed "needs you", in either of the host's two forms.
pub(super) fn guessed_needs_you(s: &Session) -> bool {
    s.state == SessionState::NeedsYouGuess || (s.state == SessionState::NeedsYou && s.state_guess)
}

/// A session as phones see it: its folder's name, never a path; a guessed
/// "needs you" as `may_need_you`, which is never counted.
pub(crate) fn session(s: &Session) -> AgentSession {
    let state =
        if guessed_needs_you(s) { agent::session_state::MAY_NEED_YOU.to_owned() } else { word(&s.state) };
    AgentSession {
        id: s.id.clone(),
        agent: s.agent.as_str().to_owned(),
        folder: s.folder_label.clone(),
        title: s.title.clone(),
        state,
        guess: s.state_guess || s.state == SessionState::NeedsYouGuess,
        source: word(&s.source),
        updated: s.updated_ms,
        step: s.step.clone(),
        summary: s.summary.clone(),
        waiting_for: s.waiting_for.clone(),
        can_continue: s.can_continue,
        blocked: s.blocked.as_ref().map(word),
        since: (s.state_since_ms > 0).then_some(s.state_since_ms),
        // Stopped at its usage limit: its state stays `idle`.
        limit: s.limit.map(|l| AgentSessionLimit { resets_ms: l.resets_ms }),
    }
}

/// The most of a request's command and change a phone is sent
/// (`docs/protocol/agents.md`, "Limits").
pub(super) const PHONE_ASK_COMMAND: usize = 2048;
const PHONE_ASK_DIFF: usize = 8192;

/// An approval as phones see it: its thread's title and agent added, and cut
/// where it's more than a phone takes. A phone can't allow one that was cut.
pub(crate) fn ask(approval: &Approval, info: Option<&ThreadInfo>) -> AgentAsk {
    let mut truncated = approval.truncated;
    let mut field = |text: &Option<String>, max: usize| {
        text.as_deref().map(|text| {
            truncated |= text.len() > max;
            api::cut(text, max).to_owned()
        })
    };
    let command = field(&approval.command, PHONE_ASK_COMMAND);
    let diff = field(&approval.diff, PHONE_ASK_DIFF);
    AgentAsk {
        token: approval.token.clone(),
        thread: approval.thread_id.clone(),
        thread_title: info.map(|t| t.title.clone()).unwrap_or_default(),
        agent: info.map_or(AgentId::Claude, |t| t.agent).as_str().to_owned(),
        kind: word(&approval.kind),
        title: approval.title.clone(),
        command,
        diff,
        path: approval.path.clone(),
        reason: approval.reason.clone(),
        truncated,
        expires: approval.expires_ms,
        item: approval.item_id.clone(),
        deny_stops: approval.deny_stops,
    }
}

/// The protocol error for a failed host call (contract §6.1).
pub(crate) fn failure(e: &ClientError) -> AgentFailure {
    if e.is_unknown_method() {
        // An older host, until it's replaced.
        return AgentFailure::Unsupported;
    }
    match e.code() {
        Some(ErrorCode::BadRequest) => AgentFailure::BadMessage,
        Some(ErrorCode::NotFound | ErrorCode::AlreadyAnswered) => AgentFailure::NotFound,
        Some(ErrorCode::Denied) => AgentFailure::Denied,
        Some(ErrorCode::Busy | ErrorCode::Limit | ErrorCode::Conflict) => AgentFailure::Busy,
        Some(ErrorCode::Unavailable | ErrorCode::UnsupportedVersion) => AgentFailure::Unsupported,
        Some(ErrorCode::Internal) => AgentFailure::Internal,
        None if e.is_unreachable() => AgentFailure::Unsupported,
        None => AgentFailure::Internal,
    }
}

pub(super) fn asked_outcome(outcome: ApprovalOutcome) -> String {
    word(&outcome)
}

/// Who answered, as phones show it: the phone's name, or this PC's for an
/// answer given here (the launcher, a notification, the CLI).
pub(super) fn answered_by(by: &Origin, this_pc: impl Fn() -> String) -> Option<String> {
    match by.kind {
        OriginKind::Phone => by.device_name.clone().filter(|n| !n.trim().is_empty()),
        OriginKind::Launcher | OriginKind::Cli => Some(this_pc()),
    }
}

pub(super) fn this_pc_name() -> String {
    core_host::try_host()
        .and_then(|host| {
            host.hub.read(|s| match &s.status {
                Some(crate::state::CoreStatus::Ready { name, .. }) => Some(name.clone()),
                _ => None,
            })
        })
        .or_else(|| hostname::get().ok().and_then(|h| h.into_string().ok()))
        .unwrap_or_else(|| "PC".into())
}
