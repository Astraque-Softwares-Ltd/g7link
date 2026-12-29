// SPDX-License-Identifier: GPL-3.0-or-later
//! The thread or session the page shows, without I/O: its items, the requests
//! and questions it waits on, and its composer.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use g7_agents::api::{
    self, Approval, ApprovalOutcome, Command, Draft, FileHit, ImageRef, Item, Origin, OriginKind, Question,
    QuestionOutcome,
};
use g7_agents_render::{self as render, GuardEvent};

use super::{DELTA_EVERY, ModelRow, ROW_TEXT, RowOp, control, history};

// ---- The open view (pure) ----

/// One item of the open view, its text cut to [`ROW_TEXT`] bytes, with
/// whether its text is still arriving and what the timeline reads of a tool.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub item: Item,
    /// Text is still arriving.
    pub streaming: bool,
    /// What the tool step does: the host's class, or one read from its name
    /// for a step stored before classes.
    pub(super) class: render::ToolClass,
    /// The file an edit or read is about: the host's path, or one read from
    /// the title of a step stored before paths.
    path: String,
}

/// Never prints the text.
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("seq", &self.item.seq)
            .field("rev", &self.item.rev)
            .field("kind", &self.item.kind)
            .field("streaming", &self.streaming)
            .finish_non_exhaustive()
    }
}

/// `text` cut to [`ROW_TEXT`] bytes, and whether it was cut.
fn capped(text: &str) -> (String, bool) {
    let kept = api::cut(text, ROW_TEXT);
    (kept.to_owned(), kept.len() < text.len())
}

/// A step's class from its tool's name, for steps stored before the host
/// classed them (the same names the host classes).
fn class_of_name(name: &str) -> render::ToolClass {
    use render::ToolClass as C;
    match name {
        "Bash" | "shell" | "exec" | "local_shell" | "commandExecution" => C::Command,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "apply_patch" | "fileChange" => C::Edit,
        "Read" | "NotebookRead" => C::Read,
        "Grep" | "Glob" | "LS" => C::Search,
        "WebSearch" | "WebFetch" | "webSearch" => C::Web,
        "Task" | "Agent" => C::Agent,
        "TodoWrite" => C::Tasks,
        n if n.starts_with("mcp__") => C::Mcp,
        _ => C::Other,
    }
}

fn render_class(class: api::ToolClass) -> render::ToolClass {
    use render::ToolClass as C;
    match class {
        api::ToolClass::Command => C::Command,
        api::ToolClass::Edit => C::Edit,
        api::ToolClass::Read => C::Read,
        api::ToolClass::Search => C::Search,
        api::ToolClass::Web => C::Web,
        api::ToolClass::Mcp => C::Mcp,
        api::ToolClass::Agent => C::Agent,
        api::ToolClass::Tasks => C::Tasks,
        api::ToolClass::Other => C::Other,
        api::ToolClass::Plan => C::Plan,
    }
}

impl Entry {
    pub(crate) fn from_item(item: &Item) -> Self {
        let mut item = item.clone();
        if let Some(text) = item.text.as_mut() {
            let (kept, cut) = capped(text);
            *text = kept;
            item.truncated |= cut;
        }
        if let Some(tool) = item.tool.as_mut() {
            for field in [&mut tool.detail, &mut tool.output] {
                if let Some(text) = field.as_mut() {
                    *text = capped(text).0;
                }
            }
        }
        let (class, path) = match &item.tool {
            Some(tool) => {
                let class = tool.class.map_or_else(|| class_of_name(&tool.name), render_class);
                let path = match &tool.path {
                    Some(path) => path.clone(),
                    // "Edit src/main.rs": the title of a step from before paths.
                    None if tool.class.is_none()
                        && matches!(class, render::ToolClass::Edit | render::ToolClass::Read) =>
                    {
                        tool.title.split_once(' ').map(|(_, p)| p.trim().to_owned()).unwrap_or_default()
                    }
                    None => String::new(),
                };
                (class, path)
            }
            None => (render::ToolClass::Other, String::new()),
        };
        Self { item, streaming: false, class, path }
    }

    pub(super) fn text(&self) -> &str {
        self.item.text.as_deref().unwrap_or_default()
    }

    /// What the timeline reads of it; `None` for a kind it doesn't know.
    pub(super) fn item_in(&self) -> Option<render::ItemIn<'_>> {
        let item = &self.item;
        let kind = match item.kind {
            api::ItemKind::User => render::ItemKind::User,
            api::ItemKind::Assistant => render::ItemKind::Assistant,
            api::ItemKind::Tool => render::ItemKind::Tool,
            api::ItemKind::Notice => render::ItemKind::Notice,
            api::ItemKind::Reasoning => render::ItemKind::Reasoning,
            api::ItemKind::Plan => render::ItemKind::Plan,
            api::ItemKind::Question => render::ItemKind::Question,
            api::ItemKind::Unknown => return None,
        };
        let tool = item.tool.as_ref().map(|t| render::ToolIn {
            name: &t.name,
            title: &t.title,
            class: self.class,
            detail: t.detail.as_deref().unwrap_or_default(),
            path: &self.path,
            status: match t.status {
                api::ToolStatus::Running => render::ToolStatus::Running,
                api::ToolStatus::Ok => render::ToolStatus::Ok,
                api::ToolStatus::Error => render::ToolStatus::Error,
                api::ToolStatus::Denied => render::ToolStatus::Denied,
            },
            output: t.output.as_deref().unwrap_or_default(),
            by_rule: t.by_rule,
            reviewed: t.review.as_ref().is_some_and(|r| r.status == api::ReviewStatus::Approved),
        });
        Some(render::ItemIn {
            seq: item.seq,
            id: &item.id,
            kind,
            ts_ms: item.ts_ms,
            end_ms: item.end_ms,
            rev: item.rev,
            text: self.text(),
            streaming: self.streaming,
            turn: item.turn.unwrap_or(0),
            group: item.group.as_deref(),
            phase: item.phase.map(|p| match p {
                api::Phase::Interim => render::Phase::Interim,
                api::Phase::Final => render::Phase::Final,
            }),
            from: item
                .origin
                .as_ref()
                .filter(|o| o.kind == OriginKind::Phone)
                .and_then(|o| o.device_name.as_deref())
                .unwrap_or_default(),
            deny_of: item.deny_of.as_deref(),
            tool,
            truncated: item.truncated,
            via: match item.via {
                Some(api::Via::Steer) => render::Via::Steer,
                Some(api::Via::Queue) => render::Via::Queue,
                None => render::Via::Turn,
            },
            plan_state: item.plan_state.map(|p| match p {
                api::PlanState::Proposed => render::PlanState::Proposed,
                api::PlanState::Implemented => render::PlanState::Implemented,
                api::PlanState::Replaced => render::PlanState::Replaced,
            }),
            question: item.question.map(|q| render::QuestionIn {
                state: match q.outcome {
                    None => render::QuestionState::Asked,
                    Some(QuestionOutcome::Answered) => render::QuestionState::Answered,
                    Some(QuestionOutcome::Dismissed) => render::QuestionState::Dismissed,
                    Some(QuestionOutcome::Expired | QuestionOutcome::Cancelled) => {
                        render::QuestionState::Expired
                    }
                },
                count: q.count,
                by: item
                    .origin
                    .as_ref()
                    .filter(|o| o.kind == OriginKind::Phone)
                    .and_then(|o| o.device_name.as_deref())
                    .unwrap_or_default(),
            }),
            notice: item.notice.and_then(history::render_notice),
        })
    }
}

/// Where an item goes among items ordered by `seq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// It replaces the item there.
    Replace(usize),
    /// It is new and goes there.
    Insert(usize),
    /// What's there is the same or newer.
    Stale,
}

pub(crate) fn place(entries: &[Arc<Entry>], entry: &Entry) -> Place {
    match entries.binary_search_by_key(&entry.item.seq, |e| e.item.seq) {
        Ok(i) if *entries[i] == *entry || (entries[i].item.rev > entry.item.rev && !entries[i].streaming) => {
            Place::Stale
        }
        Ok(i) => Place::Replace(i),
        Err(i) => Place::Insert(i),
    }
}

/// Adds the part of `text`, which starts at byte `offset` of the item's
/// text, that the item doesn't have yet; true when it added some.
pub(crate) fn append(entry: &mut Entry, offset: usize, text: &str) -> bool {
    let current = entry.item.text.get_or_insert_default();
    let len = current.len();
    if offset > len || offset + text.len() <= len || !text.is_char_boundary(len - offset) {
        return false;
    }
    let new = &text[len - offset..];
    let kept = api::cut(new, ROW_TEXT.saturating_sub(len));
    entry.item.truncated |= kept.len() < new.len();
    entry.streaming = true;
    if kept.is_empty() {
        return false;
    }
    current.push_str(kept);
    true
}

/// What the timeline model applies, in order, on the GUI thread. The page's
/// other properties are read again on [`Changes::AGENTS`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UiUpdate {
    /// The rows changed so.
    Ops(Vec<RowOp>),
    /// The rows are these now.
    Reset(Vec<Arc<ModelRow>>),
}

/// Lets streaming text reach the rows at most 10 times a second.
#[derive(Debug, Default)]
pub(super) struct DeltaGate {
    last: Option<Instant>,
    scheduled: bool,
}

impl DeltaGate {
    /// Text arrived. Returns how long to wait before [`flush`](Self::flush)
    /// when a flush must be scheduled now (none is pending).
    fn push(&mut self, now: Instant) -> Option<Duration> {
        if std::mem::replace(&mut self.scheduled, true) {
            return None;
        }
        Some(self.last.map_or(Duration::ZERO, |last| (last + DELTA_EVERY).saturating_duration_since(now)))
    }

    pub(super) fn flush(&mut self, now: Instant) {
        self.scheduled = false;
        self.last = Some(now);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenKind {
    Thread,
    Session,
    /// A session found on this PC, looked at before it's brought in: its
    /// newest messages, read once (`session.preview`).
    Preview,
}

/// What a delta did to the open view.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DeltaOutcome {
    /// An item began with it.
    New,
    /// Text was added; the rows follow after the wait when one is given.
    Text(Option<Duration>),
    Ignored,
    /// Text before it is missing: read the thread again.
    Gap,
}

/// Requests answered while the view is open that the transcript keeps a
/// line for ("Allowed on Pixel 8 Pro", "Expired").
const RESOLVED_MARKS: usize = 64;
/// Rows the user opened or set to wrap, per view.
const OPEN_KEYS: usize = 512;

/// The thread or session the page shows: its items and what the page did
/// with them.
#[derive(Debug)]
pub(super) struct OpenView {
    pub(super) generation: u64,
    pub(super) kind: OpenKind,
    pub(super) id: String,
    pub(super) entries: Vec<Arc<Entry>>,
    /// The steps between them that weren't read, in order: they're behind
    /// closed folds, or before the newest ones of the turn that runs.
    pub(super) left_out: Vec<render::LeftOut>,
    /// Those of them being read (their `from`).
    pub(super) reading: Vec<u64>,
    /// An item was added at the end since the view was last made to fit.
    pub(super) grew: bool,
    pub(super) asks: Vec<Approval>,
    /// Marks for requests answered while it was open.
    pub(super) resolved: Vec<render::Mark>,
    pub(super) more: bool,
    pub(super) loading: bool,
    /// A read to fill a gap in streaming text is running.
    pub(super) mending: bool,
    pub(super) gate: DeltaGate,
    /// Keys of the rows the user opened.
    pub(super) open_keys: Vec<String>,
    /// Keys of the code blocks the user set to wrap.
    pub(super) wraps: Vec<String>,
    /// Holds a request that arrives while the user types (§P8.2).
    pub(super) guard: render::TypingGuard,
    /// Questions the agent waits on, shown in the dock in turn with the requests.
    pub(super) questions: Vec<Question>,
    /// The answers being given to the question the dock shows.
    pub(super) answering: control::Answering,
    pub(super) composer: Composer,
    /// The thread's turns (`thread.turns`, kept by `thread.turn`), by number.
    pub(super) turns: Arc<Vec<api::TurnInfo>>,
    /// The first files of each recorded turn (`turn.files`), for its Changes row.
    pub(super) turn_paths: Arc<HashMap<u32, Vec<api::TurnFile>>>,
    /// Turns whose files were asked for.
    pub(super) paths_asked: HashSet<u32>,
    /// What the last rewind left as it was: each path and why, in the app's words.
    pub(super) left: Vec<(String, String)>,
    /// The message a search hit opened the thread at, until the page shows it.
    pub(super) focus: Option<u64>,
    /// Counts focus requests, so the page scrolls once per hit.
    pub(super) focus_n: u64,
    /// The first message on screen while the user reads further up (`None`:
    /// the newest are shown): where a phone opens it when it's handed over.
    pub(super) reading_at: Option<u64>,
}

/// The `@` or `/` list over the composer.
#[derive(Debug)]
pub(super) struct Popup {
    pub(super) trigger: control::Trigger,
    pub(super) cursor: u32,
    pub(super) selected: usize,
    pub(super) files: Vec<FileHit>,
    pub(super) more: bool,
    /// A file search is waiting or running.
    pub(super) loading: bool,
    /// Counts searches, so only the latest one's files are shown.
    pub(super) search: u64,
}

impl Popup {
    pub(super) fn new(trigger: control::Trigger, cursor: u32) -> Self {
        Self { trigger, cursor, selected: 0, files: Vec::new(), more: false, loading: false, search: 0 }
    }
}

/// The open thread's composer as the bridge knows it: its text as the page
/// last said, the `@` and `/` lists, the images to send, and its draft.
#[derive(Default)]
pub(super) struct Composer {
    pub(super) text: String,
    pub(super) cursor: u32,
    pub(super) focused: bool,
    pub(super) popup: Option<Popup>,
    /// The agent's commands for `/`, read once each time the composer gets
    /// the keyboard (`None`: not read yet).
    pub(super) commands: Option<Vec<Command>>,
    pub(super) commands_asked: bool,
    /// Images to send with the next message.
    pub(super) images: Vec<ImageRef>,
    /// Images being added.
    pub(super) adding: u32,
    /// Why the last image wasn't added ("" for none): "type", "size",
    /// "model", "count" or "failed".
    pub(super) image_error: &'static str,
    /// The stored draft's revision, as last set or read (0: none).
    pub(super) draft_rev: u64,
    /// The text last saved as the draft.
    pub(super) draft_saved: String,
    /// Counts edits: only the newest one's timer saves the draft.
    pub(super) draft_edit: u64,
    /// A newer draft from another device, offered while the user types,
    /// and the name of where it came from.
    pub(super) offer: Option<(Draft, String)>,
    /// Text the page must put in the composer: how many times it was set,
    /// the text, and the cursor.
    pub(super) set: (u64, String, i32),
    /// Prompts sent from this PC, newest first, for Up (`None`: not read).
    pub(super) history: Option<Vec<String>>,
    /// The prompt Up last showed.
    pub(super) history_at: Option<usize>,
    /// Edit from here put the message back as the draft: it takes the
    /// composer even while the user is in it.
    pub(super) refill: bool,
}

/// Never prints the text, the draft or the history.
impl std::fmt::Debug for Composer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composer")
            .field("bytes", &self.text.len())
            .field("focused", &self.focused)
            .field("popup", &self.popup.as_ref().map(|p| p.trigger.kind))
            .field("images", &self.images.len())
            .field("draft_rev", &self.draft_rev)
            .finish_non_exhaustive()
    }
}

impl Composer {
    /// Puts `text` in the page's composer, the cursor at its end.
    pub(super) fn put(&mut self, text: String) {
        let cursor = i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX);
        self.set = (self.set.0 + 1, text.clone(), cursor);
        self.text = text;
        self.cursor = cursor.unsigned_abs();
        self.popup = None;
    }
}

impl OpenView {
    pub(super) fn new(generation: u64, kind: OpenKind, id: String) -> Self {
        Self {
            generation,
            kind,
            id,
            entries: Vec::new(),
            left_out: Vec::new(),
            reading: Vec::new(),
            grew: false,
            asks: Vec::new(),
            resolved: Vec::new(),
            more: false,
            loading: true,
            mending: false,
            gate: DeltaGate::default(),
            open_keys: Vec::new(),
            wraps: Vec::new(),
            guard: render::TypingGuard::new(),
            questions: Vec::new(),
            answering: control::Answering::default(),
            composer: Composer::default(),
            turns: Arc::default(),
            turn_paths: Arc::default(),
            paths_asked: HashSet::new(),
            left: Vec::new(),
            focus: None,
            focus_n: 0,
            reading_at: None,
        }
    }

    /// The question the dock shows, if it shows one.
    pub(super) fn shown_question(&self) -> Option<&Question> {
        let all = control::waiting(&self.asks, &self.questions);
        match control::shown(&all, |t| self.guard.held(t)).map(|i| all[i]) {
            Some(control::Waiting::Question(q)) => Some(q),
            _ => None,
        }
    }

    /// The answers follow the question the dock shows.
    pub(super) fn follow_question(&mut self) {
        let shown = self.shown_question().cloned();
        self.answering.follow(shown.as_ref(), &self.composer.text);
    }

    pub(super) fn is(&self, kind: OpenKind, id: &str) -> bool {
        self.kind == kind && self.id == id
    }

    /// Applies an item; true when it changed something. One that was left
    /// out is read when it's opened.
    pub(super) fn apply(&mut self, entry: Entry) -> bool {
        !self.is_left_out(entry.item.seq) && self.insert(entry)
    }

    pub(super) fn insert(&mut self, entry: Entry) -> bool {
        match place(&self.entries, &entry) {
            Place::Stale => false,
            Place::Replace(i) => {
                self.entries[i] = Arc::new(entry);
                true
            }
            Place::Insert(i) => {
                self.grew |= i == self.entries.len();
                self.entries.insert(i, Arc::new(entry));
                true
            }
        }
    }

    pub(super) fn delta(
        &mut self,
        seq: u64,
        item_id: &str,
        offset: usize,
        text: &str,
        now: Instant,
    ) -> DeltaOutcome {
        match self.entries.binary_search_by_key(&seq, |e| e.item.seq) {
            Ok(i) => {
                if offset > self.entries[i].text().len() {
                    return DeltaOutcome::Gap;
                }
                if append(Arc::make_mut(&mut self.entries[i]), offset, text) {
                    DeltaOutcome::Text(self.gate.push(now))
                } else {
                    DeltaOutcome::Ignored
                }
            }
            Err(_) if self.is_left_out(seq) => DeltaOutcome::Ignored,
            Err(_) if offset == 0 => {
                let mut entry =
                    Entry::from_item(&Item::new(seq, item_id, api::ItemKind::Assistant, now_ms()));
                append(&mut entry, 0, text);
                entry.streaming = true;
                self.apply(entry);
                DeltaOutcome::New
            }
            Err(_) => DeltaOutcome::Gap,
        }
    }

    /// Opens or closes a row.
    pub(super) fn toggle(&mut self, key: &str) {
        toggle_key(&mut self.open_keys, key);
    }

    /// The marks the timeline puts under tools: requests waiting (held while
    /// the user types), and answered elsewhere or ended. A step a rule
    /// allowed gets the rule's line from the timeline, in place of who
    /// answered.
    pub(super) fn marks(&self) -> Vec<render::Mark> {
        let by_rule = |id: &str| {
            self.entries.iter().any(|e| e.item.id == id && e.item.tool.as_ref().is_some_and(|t| t.by_rule))
        };
        let mut marks: Vec<render::Mark> = self
            .asks
            .iter()
            .filter_map(|a| {
                let kind = if self.guard.held(&a.token) {
                    render::MarkKind::Held
                } else {
                    render::MarkKind::Waiting
                };
                Some(render::Mark { item_id: a.item_id.clone()?, kind, by: String::new() })
            })
            .collect();
        for q in &self.questions {
            let kind =
                if self.guard.held(&q.token) { render::MarkKind::Held } else { render::MarkKind::Waiting };
            marks.push(render::Mark { item_id: q.item_id.clone(), kind, by: String::new() });
        }
        for mark in &self.resolved {
            if !by_rule(&mark.item_id) && !marks.iter().any(|m| m.item_id == mark.item_id) {
                marks.push(mark.clone());
            }
        }
        marks
    }

    /// A request ended: the line its tool keeps, if it says something. Not
    /// for one this PC answered by hand (the tool's line already says it).
    pub(super) fn resolve(&mut self, token: &str, outcome: ApprovalOutcome, by: Option<&Origin>) -> bool {
        let Some(at) = self.asks.iter().position(|a| a.token == token) else { return false };
        let ask = self.asks.remove(at);
        let phone = by.filter(|b| b.kind == OriginKind::Phone).and_then(|b| b.device_name.clone());
        let kind = match (outcome, &phone) {
            (ApprovalOutcome::Allowed, Some(_)) => Some(render::MarkKind::Allowed),
            (ApprovalOutcome::Denied, Some(_)) => Some(render::MarkKind::Denied),
            (ApprovalOutcome::Allowed | ApprovalOutcome::Denied, None) => None,
            (ApprovalOutcome::Expired, _) => Some(render::MarkKind::Expired),
            (ApprovalOutcome::Cancelled, _) => Some(render::MarkKind::Cancelled),
        };
        if let (Some(kind), Some(item_id)) = (kind, ask.item_id) {
            if self.resolved.len() >= RESOLVED_MARKS {
                self.resolved.remove(0);
            }
            self.resolved.push(render::Mark { item_id, kind, by: phone.unwrap_or_default() });
        }
        true
    }

    /// The guard heard of the requests and questions now waiting.
    pub(super) fn guard_requests(&mut self, now_ms: u64) {
        let ids: Vec<&str> = self
            .asks
            .iter()
            .map(|a| a.token.as_str())
            .chain(self.questions.iter().map(|q| q.token.as_str()))
            .collect();
        self.guard.on(GuardEvent::Requests { ids: &ids, now_ms });
        self.follow_question();
    }

    /// Tokens the guard holds, in order.
    pub(super) fn held(&self) -> Vec<String> {
        self.asks
            .iter()
            .map(|a| &a.token)
            .chain(self.questions.iter().map(|q| &q.token))
            .filter(|t| self.guard.held(t))
            .cloned()
            .collect()
    }
}

/// Adds `key` to `keys`, or removes it when it's there; at most
/// [`OPEN_KEYS`], the oldest first out.
pub(super) fn toggle_key(keys: &mut Vec<String>, key: &str) {
    match keys.iter().position(|k| k == key) {
        Some(at) => {
            keys.remove(at);
        }
        None => {
            if keys.len() >= OPEN_KEYS {
                keys.remove(0);
            }
            keys.push(key.to_owned());
        }
    }
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
