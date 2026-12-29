// SPDX-License-Identifier: MPL-2.0
//! Claude transcript lines (`~/.claude/projects/<folder>/<uuid>.jsonl`) to
//! items, and the facts the state guess needs when Claude's own status file
//! isn't there.
//!
//! Only `user`, `assistant`, `system` and `custom-title` lines are looked
//! at; every other type (requests, copies of messages, bookkeeping) is
//! ignored by its `type` alone. Side-chain and meta lines are skipped.
//! The entry Claude writes as the user's when a turn is stopped
//! (`[Request interrupted by user]`) ends the turn: it is no prompt. So does
//! the answer Claude makes up for such a turn when the session is resumed
//! ("No response requested."): it is no answer.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use crate::api::{self, Item, ItemKind, SessionState, ToolStatus};
use crate::host::claude;
use crate::host::sessions::paths::parse_rfc3339_ms;
use crate::host::sessions::tail::Line;
use crate::host::sessions::{
    MAX_BLOCKS, MAX_OPEN_TOOLS, block_seq, epoch_ms, first_line, is_wrapper, text_item,
};
use crate::host::threads::{UNFINISHED_OUTPUT, tool_item};

/// Tools whose call, left open and quiet, is most likely a permission prompt.
const ASKING_TOOLS: &[&str] = &["Bash", "Write", "Edit", "MultiEdit", "NotebookEdit"];

/// The whole text of the user entry Claude writes when the user stops a
/// turn, or stops it at a tool call.
const INTERRUPT_MARKERS: [&str; 2] =
    ["[Request interrupted by user]", "[Request interrupted by user for tool use]"];
/// The `model` of an assistant entry Claude wrote itself: an API error, or
/// [`NO_RESPONSE`].
const SYNTHETIC_MODEL: &str = "<synthetic>";
/// The whole text of the answer Claude writes, on resume, for a turn that
/// got none.
const NO_RESPONSE: &str = "No response requested.";
/// Shown for a message that's only an image, as Claude writes one.
const IMAGE: &str = "[Image]";
/// Around text the user pasted, with an id before the `>`.
const PASTE_MARKS: [&str; 2] = ["<pasted_content", "</pasted_content"];

/// The user's own words in `content`, which `origin` sent: its texts without
/// what Claude's apps put around them, or [`IMAGE`]. `None` when it's none of
/// the user's.
fn typed(content: &Value, origin: Option<&Value>) -> Option<String> {
    let by = origin.and_then(|o| str_of(o, "kind"));
    if matches!(by, Some("task-notification" | "peer")) {
        return None;
    }
    let human = by == Some("human");
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts = blocks.iter().filter(|b| str_of(b, "type") == Some("text")).filter_map(|b| str_of(b, "text"));
    let words: Vec<String> =
        content.as_str().into_iter().chain(texts).filter_map(|t| own_words(t, human)).collect();
    if words.is_empty() {
        let image = human && blocks.iter().any(|b| str_of(b, "type") == Some("image"));
        return image.then(|| IMAGE.to_owned());
    }
    Some(words.join("\n"))
}

/// `text` without the reminders before it and the marks around what was
/// pasted; `None` when nothing is left, or only a wrapper.
fn own_words(text: &str, human: bool) -> Option<String> {
    let mut words = text;
    while let Some(reminder) = words.trim_start().strip_prefix("<system-reminder>") {
        words = reminder.split_once("</system-reminder>")?.1.trim_start();
    }
    let mut out = String::with_capacity(words.len());
    while let Some((before, mark)) =
        PASTE_MARKS.iter().filter_map(|m| words.split_once(m)).min_by_key(|(b, _)| b.len())
    {
        let Some((_, after)) = mark.split_once('>').filter(|(id, _)| id.len() < 64) else { break };
        out.push_str(before);
        words = after;
    }
    out.push_str(words);
    // The app's own tags have a hyphen (`<command-name>`); HTML the user wrote about has none.
    let tag = |t: &str| t.trim_start().split(['>', ' ']).next().is_some_and(|tag| tag.contains('-'));
    (!out.trim().is_empty() && !(is_wrapper(&out) && (!human || tag(&out)))).then_some(out)
}

/// The last conversational line seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Last {
    #[default]
    Nothing,
    User,
    ToolResult,
    Assistant {
        end_turn: bool,
        /// The line's tool call: its id and tool name.
        tool: Option<(String, String)>,
        text: bool,
    },
    StopHook {
        after_end_turn: bool,
    },
    ApiError,
    /// The turn ended unanswered: the user stopped it, or Claude closed it
    /// on resume.
    Stopped,
    /// The usage limit stopped the turn (an assistant entry marked as an API
    /// error with `error: "rate_limit"`): when the entry says it resets
    /// (Unix ms, unchecked) and the entry's time. Only a later user or
    /// assistant entry ends it.
    Limited {
        resets_ms: Option<u64>,
        at: u64,
    },
}

/// What an assistant entry Claude marks as an API error (`isApiErrorMessage`) is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiError {
    /// The usage limit, and when it resets as the entry says.
    Limit(Option<u64>),
    Other,
}

/// Claude's own stand-in answer for a turn that got none ([`NO_RESPONSE`]).
fn is_no_response(message: &Value) -> bool {
    let only_it = |blocks: &Vec<Value>| match blocks.as_slice() {
        [block] => str_of(block, "type") == Some("text") && str_of(block, "text") == Some(NO_RESPONSE),
        _ => false,
    };
    str_of(message, "model") == Some(SYNTHETIC_MODEL)
        && message.get("content").and_then(Value::as_array).is_some_and(only_it)
}

fn api_error(v: &Value) -> Option<ApiError> {
    if v.get("isApiErrorMessage").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    if str_of(v, "error") != Some("rate_limit") && str_of(v, "apiError") != Some("usage_limit_reached") {
        return Some(ApiError::Other);
    }
    let resets = [
        "/apiErrorParams/rate_limit_info/resetsAt",
        "/apiErrorParams/quotaLimits/resetsAt",
        "/quotaLimits/resetsAt",
    ]
    .iter()
    .find_map(|at| v.pointer(at).and_then(epoch_ms));
    Some(ApiError::Limit(resets))
}

/// Reads one Claude transcript, line by line.
#[derive(Debug, Default)]
pub struct ClaudeTail {
    /// For showing paths relative to the working directory.
    cwd: PathBuf,
    /// Tool steps waiting for their result, by tool use id, with how each is shown as a step.
    open_tools: HashMap<String, (Item, String)>,
    last: Last,
    pub custom_title: Option<String>,
    pub first_user_text: Option<String>,
    /// The `cwd` of the last conversational line.
    pub line_cwd: Option<String>,
    pub last_assistant_text: Option<String>,
    pub last_seq: u64,
    /// Where the first prompt was typed (`entrypoint`: `cli`, `claude-desktop`, …).
    pub entrypoint: Option<String>,
}

/// An `entrypoint` is kept up to this many bytes.
const MAX_ENTRYPOINT: usize = 32;

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

impl ClaudeTail {
    pub fn new(cwd: Option<PathBuf>) -> Self {
        Self { cwd: cwd.unwrap_or_default(), ..Self::default() }
    }

    /// Feeds one line; returns the items it made or changed.
    pub fn feed(&mut self, line: &Line, mtime_ms: u64) -> Vec<Item> {
        let Ok(v) = serde_json::from_slice::<Value>(&line.bytes) else { return Vec::new() };
        self.feed_value(&v, line.offset, mtime_ms)
    }

    /// [`ClaudeTail::feed`] of a line already parsed, which starts at `offset`.
    pub fn feed_value(&mut self, v: &Value, offset: u64, mtime_ms: u64) -> Vec<Item> {
        let kind = str_of(v, "type").unwrap_or_default();
        if kind == "custom-title" {
            if let Some(title) = str_of(v, "customTitle").map(str::trim).filter(|t| !t.is_empty()) {
                self.custom_title = Some(api::clean_cut(title, api::MAX_TITLE).0);
            }
            return Vec::new();
        }
        if !matches!(kind, "user" | "assistant" | "system" | "attachment") {
            return Vec::new();
        }
        // A sub-agent's lines, notes nobody typed, and the summary Claude
        // goes on from after it compacted the chat.
        let is = |flag: &str| v.get(flag).and_then(Value::as_bool) == Some(true);
        if is("isSidechain") || is("isMeta") || is("isCompactSummary") {
            return Vec::new();
        }
        let ts = str_of(v, "timestamp").and_then(parse_rfc3339_ms).unwrap_or(mtime_ms);
        if let Some(cwd) = str_of(v, "cwd").filter(|c| c.starts_with('/')) {
            self.line_cwd = Some(cwd.to_owned());
            if self.cwd.as_os_str().is_empty() {
                self.cwd = PathBuf::from(cwd);
            }
        }
        let items = match kind {
            "user" => self.user(v, offset, ts),
            "assistant" => self.assistant(v, offset, ts),
            "attachment" => self.queued(v, offset, ts).into_iter().collect(),
            _ => {
                self.system(v);
                Vec::new()
            }
        };
        if let Some(seq) = items.iter().map(|i| i.seq).max() {
            self.last_seq = self.last_seq.max(seq);
        }
        items
    }

    fn user(&mut self, v: &Value, offset: u64, ts: u64) -> Vec<Item> {
        let mut out = Vec::new();
        let content = v.get("message").and_then(|m| m.get("content"));
        let text = content.and_then(|c| typed(c, v.get("origin")));
        let stopped = text.as_deref().is_some_and(|t| INTERRUPT_MARKERS.contains(&t));
        if let Some(text) = text.filter(|_| !stopped) {
            out.push(self.message(v, &text, offset, ts));
            self.last = Last::User;
        }
        let rejected =
            v.get("permissionDecision").and_then(|d| str_of(d, "decision")).is_some_and(|d| d == "reject");
        let blocks = content.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for block in blocks.iter().filter(|b| str_of(b, "type") == Some("tool_result")) {
            self.last = Last::ToolResult;
            let Some((mut item, _)) = str_of(block, "tool_use_id").and_then(|id| self.open_tools.remove(id))
            else {
                continue;
            };
            let status = if rejected {
                ToolStatus::Denied
            } else if block.get("is_error").and_then(Value::as_bool) == Some(true) {
                ToolStatus::Error
            } else {
                ToolStatus::Ok
            };
            let output = match block.get("content") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(parts)) => {
                    parts.iter().filter_map(|p| str_of(p, "text")).collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            };
            item.rev += 1;
            if let Some(tool) = item.tool.as_mut() {
                tool.status = status;
                if !output.is_empty() {
                    let (output, cut) = api::clean_tail(&output, api::MAX_TOOL_OUTPUT);
                    tool.output = Some(output);
                    item.truncated |= cut;
                }
            }
            out.push(item);
        }
        if stopped {
            out.extend(self.stop_turn());
        }
        out
    }

    /// A message the user sent, on line `v`.
    fn message(&mut self, v: &Value, text: &str, offset: u64, ts: u64) -> Item {
        if self.first_user_text.is_none() {
            self.first_user_text = Some(text.to_owned());
            self.entrypoint = str_of(v, "entrypoint").map(|e| api::cut(e, MAX_ENTRYPOINT).to_owned());
        }
        let uuid = str_of(v, "uuid").unwrap_or("line");
        text_item(block_seq(offset, 0), &format!("u-{uuid}"), ItemKind::User, text, ts)
    }

    /// What the user sent while Claude worked: it reaches Claude between two
    /// steps, as an attachment.
    fn queued(&mut self, v: &Value, offset: u64, ts: u64) -> Option<Item> {
        let sent = v.get("attachment").filter(|a| str_of(a, "type") == Some("queued_command"))?;
        if str_of(sent, "commandMode") != Some("prompt") {
            return None;
        }
        let text = typed(sent.get("prompt")?, sent.get("origin"))?;
        Some(self.message(v, &text, offset, ts))
    }

    /// Ends the turn unanswered; returns the steps it left running, closed
    /// as threads close them.
    fn stop_turn(&mut self) -> Vec<Item> {
        self.last = Last::Stopped;
        let mut stopped: Vec<Item> = self
            .open_tools
            .drain()
            .map(|(_, (mut item, _))| {
                item.rev += 1;
                if let Some(tool) = item.tool.as_mut() {
                    tool.status = ToolStatus::Error;
                    tool.output = Some(UNFINISHED_OUTPUT.to_owned());
                }
                item
            })
            .collect();
        stopped.sort_by_key(|i| i.seq);
        stopped
    }

    fn assistant(&mut self, v: &Value, offset: u64, ts: u64) -> Vec<Item> {
        let mut out = Vec::new();
        let error = api_error(v);
        let Some(message) = v.get("message") else {
            if let Some(ApiError::Limit(resets_ms)) = error {
                self.last = Last::Limited { resets_ms, at: ts };
            }
            return out;
        };
        if error.is_none() && is_no_response(message) {
            return self.stop_turn();
        }
        let message_id = str_of(message, "id").unwrap_or("message");
        let block_index = v.get("apiBlockIndex").and_then(Value::as_u64);
        let end_turn = str_of(message, "stop_reason") == Some("end_turn");
        let mut tool = None;
        let mut text = false;
        let blocks = message.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for (i, block) in blocks.iter().enumerate().take(MAX_BLOCKS) {
            let seq = block_seq(offset, i);
            match str_of(block, "type") {
                Some("text") => {
                    let body = str_of(block, "text").unwrap_or_default();
                    if body.trim().is_empty() {
                        continue;
                    }
                    let id = format!("{message_id}:{}", block_index.unwrap_or(i as u64));
                    out.push(text_item(seq, &id, ItemKind::Assistant, body, ts));
                    // The summary stays the last answer, not the limit's notice.
                    if !matches!(error, Some(ApiError::Limit(_))) {
                        self.last_assistant_text = Some(body.to_owned());
                    }
                    text = true;
                }
                Some("tool_use") => {
                    let Some(id) = str_of(block, "id") else { continue };
                    let name = str_of(block, "name").unwrap_or("tool");
                    let spec = claude::tool_spec(name, block.get("input").unwrap_or(&Value::Null), &self.cwd);
                    let mut item = tool_item(seq, id, &spec);
                    item.ts_ms = ts;
                    if self.open_tools.len() >= MAX_OPEN_TOOLS
                        && let Some(oldest) =
                            self.open_tools.iter().min_by_key(|(_, (i, _))| i.seq).map(|(k, _)| k.clone())
                    {
                        self.open_tools.remove(&oldest);
                    }
                    self.open_tools.insert(id.to_owned(), (item.clone(), spec.step()));
                    out.push(item);
                    tool = Some((id.to_owned(), name.to_owned()));
                }
                _ => {}
            }
        }
        self.last = match error {
            Some(ApiError::Limit(resets_ms)) => Last::Limited { resets_ms, at: ts },
            Some(ApiError::Other) => Last::ApiError,
            None => Last::Assistant { end_turn, tool, text },
        };
        out
    }

    fn system(&mut self, v: &Value) {
        if matches!(self.last, Last::Limited { .. }) {
            return;
        }
        match str_of(v, "subtype") {
            Some("stop_hook_summary") => {
                let after_end_turn = matches!(
                    self.last,
                    Last::Assistant { end_turn: true, .. }
                        | Last::StopHook { after_end_turn: true }
                        | Last::Stopped
                );
                self.last = Last::StopHook { after_end_turn };
            }
            Some("api_error") => self.last = Last::ApiError,
            _ => {}
        }
    }

    /// The state as far as the tail shows it, for an open session without a
    /// usable status file. `quiet_ms`: how long the file hasn't changed.
    pub fn guess(&self, quiet_ms: u64) -> SessionState {
        match &self.last {
            Last::Assistant { tool: Some((id, name)), .. }
                if self.open_tools.contains_key(id)
                    && ASKING_TOOLS.contains(&name.as_str())
                    && quiet_ms >= api::SESSION_QUIET_MS =>
            {
                SessionState::NeedsYou
            }
            Last::Assistant { end_turn: true, .. }
            | Last::StopHook { after_end_turn: true }
            | Last::Stopped
            | Last::Limited { .. } => SessionState::Idle,
            _ => SessionState::Working,
        }
    }

    /// The usage limit stopped the last turn and nothing came after it:
    /// when it resets as the entry said (unchecked), and the entry's time.
    pub fn limit(&self) -> Option<(Option<u64>, u64)> {
        match self.last {
            Last::Limited { resets_ms, at } => Some((resets_ms, at)),
            _ => None,
        }
    }

    /// What the session is doing while it works: the newest running tool
    /// (its description, else its title), else "Writing" right after text.
    pub fn step(&self) -> Option<String> {
        if let Some((_, step)) = self.open_tools.values().max_by_key(|(i, _)| i.seq) {
            return Some(step.clone());
        }
        matches!(self.last, Last::Assistant { text: true, end_turn: false, .. }).then(|| "Writing".to_owned())
    }

    /// Tool steps still waiting for a result.
    pub fn open_tool_count(&self) -> usize {
        self.open_tools.len()
    }

    /// The title the transcript gives: the last custom title, else the first
    /// line of the first prompt.
    pub fn title(&self) -> Option<String> {
        self.custom_title.clone().or_else(|| self.first_user_text.as_deref().and_then(first_line))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::host::sessions::tests::{feed_fixture, fixture_lines, fixture_path};

    fn run(name: &str) -> (ClaudeTail, Vec<Item>) {
        let mut tail = ClaudeTail::new(None);
        let items = feed_fixture(name, |line| tail.feed(line, 7));
        (tail, items)
    }

    #[test]
    fn an_idle_session() {
        let (tail, items) = run("claude-idle.jsonl");
        let kinds: Vec<ItemKind> = items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [ItemKind::User, ItemKind::Tool, ItemKind::Assistant]);
        assert_eq!(items[0].id, "u-a0000000-0000-4000-8000-000000000001");
        assert_eq!(items[0].text.as_deref(), Some("List the files in this folder."));
        assert_eq!(items[0].ts_ms, 1_795_000_000_000 + 2_000);
        let tool = items[1].tool.as_ref().unwrap();
        assert_eq!((tool.title.as_str(), tool.status), ("Run command", ToolStatus::Ok));
        assert_eq!(tool.detail.as_deref(), Some("ls"));
        assert_eq!(tool.output.as_deref(), Some("README.md\nsrc"));
        assert_eq!(items[1].rev, 1, "the result updated the step");
        assert_eq!(items[2].id, "msg_02:0");
        assert_eq!(tail.guess(0), SessionState::Idle);
        assert_eq!(tail.step(), None);
        assert_eq!(tail.custom_title.as_deref(), Some("Tidy the readme"));
        assert_eq!(tail.first_user_text.as_deref(), Some("List the files in this folder."));
        assert_eq!(tail.line_cwd.as_deref(), Some("/home/me/code/app"));
        assert!(tail.last_assistant_text.as_deref().unwrap().starts_with("There are two"));
    }

    #[test]
    fn an_open_tool_call_and_bookkeeping_lines() {
        let (tail, items) = run("claude-open-tool.jsonl");
        assert!(
            items.iter().all(|i| matches!(i.kind, ItemKind::User | ItemKind::Assistant | ItemKind::Tool))
        );
        let last = items.last().unwrap();
        let tool = last.tool.as_ref().unwrap();
        assert_eq!((tool.name.as_str(), tool.status), ("Write", ToolStatus::Running));
        assert_eq!(tool.title, "Write notes.txt", "shown relative to the working directory");
        assert_eq!(tail.open_tool_count(), 1);
        assert_eq!(tail.guess(1000), SessionState::Working, "not quiet long enough");
        assert_eq!(tail.guess(api::SESSION_QUIET_MS), SessionState::NeedsYou);
        assert_eq!(tail.step().as_deref(), Some("Write notes.txt"));
        // Bookkeeping lines after the call didn't become items or change the state.
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn a_denied_call() {
        let (tail, items) = run("claude-denied.jsonl");
        let tool = items.iter().rev().find_map(|i| i.tool.as_ref()).unwrap();
        assert_eq!(tool.status, ToolStatus::Denied);
        let error = items.iter().filter_map(|i| i.tool.as_ref()).find(|t| t.status == ToolStatus::Error);
        assert!(error.is_some(), "an error result without a rejection is an error");
        assert_eq!(tail.guess(0), SessionState::Working, "a result came back: Claude goes on");
    }

    #[test]
    fn a_turn_the_usage_limit_stopped_is_not_working() {
        let (mut tail, items) = run("claude-limit.jsonl");
        let texts: Vec<_> = items.iter().filter_map(|i| i.text.as_deref()).collect();
        assert_eq!(texts, ["Tidy the parser.", "I'll start with the lexer.", "You've hit your limit."]);
        assert_eq!(tail.guess(u64::MAX), SessionState::Idle);
        assert_eq!(tail.limit(), Some((Some(1_795_020_000_000), 1_795_003_205_000)));
        assert_eq!(tail.step(), None);
        assert_eq!(
            tail.last_assistant_text.as_deref(),
            Some("I'll start with the lexer."),
            "the summary stays the last answer"
        );
        // The next prompt ends it.
        let line = |offset: u64, text: &str| Line { offset, bytes: text.as_bytes().to_vec() };
        tail.feed(
            &line(9000, r#"{"type":"user","uuid":"u9","message":{"role":"user","content":"Go on."}}"#),
            1,
        );
        assert_eq!((tail.limit(), tail.guess(0)), (None, SessionState::Working));
    }

    #[test]
    fn a_stopped_turn_ends_without_a_prompt() {
        let (tail, items) = run("claude-stopped.jsonl");
        let shown: Vec<(ItemKind, Option<&str>)> =
            items.iter().map(|i| (i.kind, i.text.as_deref())).collect();
        assert_eq!(
            shown,
            [
                (ItemKind::User, Some("Run the slow suite.")),
                (ItemKind::Tool, None),
                (ItemKind::User, Some("Just run the fast one.")),
                (ItemKind::Assistant, Some("Running the fast suite.")),
                (ItemKind::Tool, None),
            ],
            "no bubble for either marker or for Claude's stand-in answer"
        );
        let slow = items[1].tool.as_ref().unwrap();
        assert_eq!((slow.status, slow.output.as_deref()), (ToolStatus::Error, Some("Interrupted by user")));
        let fast = items[4].tool.as_ref().unwrap();
        assert_eq!(
            (fast.status, fast.output.as_deref(), items[4].rev),
            (ToolStatus::Error, Some(UNFINISHED_OUTPUT), 1),
            "the step the stop left running is closed"
        );
        assert_eq!((tail.guess(0), tail.guess(u64::MAX)), (SessionState::Idle, SessionState::Idle));
        assert_eq!((tail.step(), tail.open_tool_count()), (None, 0));
        assert_eq!(tail.last_assistant_text.as_deref(), Some("Running the fast suite."));
        assert_eq!(tail.first_user_text.as_deref(), Some("Run the slow suite."));
    }

    #[test]
    fn each_marker_form_stops_the_turn_and_a_prompt_starts_one() {
        let line = |offset: u64, text: &str| Line { offset, bytes: text.as_bytes().to_vec() };
        let call = r#"{"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"t1","name":"Task","input":{}}],"stop_reason":"tool_use"}}"#;
        for marker in INTERRUPT_MARKERS {
            let as_string =
                json!({"type": "user", "uuid": "s", "message": {"role": "user", "content": marker}});
            let as_block = json!({"type": "user", "uuid": "b", "message": {"role": "user",
                                  "content": [{"type": "text", "text": marker}]}});
            for entry in [as_string, as_block] {
                let mut tail = ClaudeTail::new(None);
                tail.feed(&line(0, call), 1);
                assert_eq!(tail.guess(u64::MAX), SessionState::Working, "a long quiet call works on");
                let made = tail.feed(&line(100, &entry.to_string()), 2);
                assert!(made.iter().all(|i| i.kind == ItemKind::Tool), "{marker}: {made:?}");
                assert_eq!((tail.guess(0), tail.step()), (SessionState::Idle, None), "{marker}");
                // A stop hook after it changes nothing.
                tail.feed(&line(200, r#"{"type":"system","subtype":"stop_hook_summary"}"#), 3);
                assert_eq!(tail.guess(0), SessionState::Idle);
                // The next prompt starts a turn.
                let made = tail.feed(
                    &line(300, r#"{"type":"user","uuid":"u2","message":{"role":"user","content":"Go on."}}"#),
                    4,
                );
                assert_eq!(made.len(), 1);
                assert_eq!((made[0].kind, made[0].text.as_deref()), (ItemKind::User, Some("Go on.")));
                assert_eq!(tail.guess(0), SessionState::Working);
            }
        }
        // Only the whole text is a marker.
        let mut tail = ClaudeTail::new(None);
        let made = tail.feed(
            &line(0, r#"{"type":"user","uuid":"u","message":{"role":"user","content":"[Request interrupted by user] then try again"}}"#),
            1,
        );
        assert_eq!(made.len(), 1);
        assert_eq!(tail.guess(0), SessionState::Working);
        // A stand-in answer with other words, or not Claude's own, is an answer.
        let other = r#"{"type":"assistant","message":{"id":"m2","model":"<synthetic>","content":[{"type":"text","text":"Something else."}],"stop_reason":"stop_sequence"}}"#;
        assert_eq!(tail.feed(&line(100, other), 2).len(), 1);
        let real = r#"{"type":"assistant","message":{"id":"m3","model":"claude-opus-5-5","content":[{"type":"text","text":"No response requested."}],"stop_reason":"stop_sequence"}}"#;
        assert_eq!(tail.feed(&line(200, real), 3).len(), 1);
    }

    #[test]
    fn other_api_errors_and_the_quota_reset_time() {
        let line = |text: &str| Line { offset: 0, bytes: text.as_bytes().to_vec() };
        let mut tail = ClaudeTail::new(None);
        tail.feed(
            &line(r#"{"type":"assistant","isApiErrorMessage":true,"error":"server_error","message":{"id":"m","content":[{"type":"text","text":"Overloaded."}]}}"#),
            1,
        );
        assert_eq!((tail.limit(), tail.guess(0)), (None, SessionState::Working), "as before");
        tail.feed(
            &line(r#"{"type":"assistant","timestamp":"2026-11-18T12:00:05.000Z","isApiErrorMessage":true,"apiError":"usage_limit_reached","quotaLimits":{"resetsAt":1795020000},"message":{"id":"m2","content":[]}}"#),
            1,
        );
        assert_eq!(tail.limit(), Some((Some(1_795_020_000_000), 1_795_003_205_000)));
        let mut tail = ClaudeTail::new(None);
        tail.feed(&line(r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","message":{"id":"m3","content":[]}}"#), 7);
        assert_eq!(tail.limit(), Some((None, 7)), "no reset time said");
        tail.feed(&line(r#"{"type":"system","subtype":"api_error"}"#), 8);
        assert_eq!(tail.limit(), Some((None, 7)), "a system line doesn't end it");
        tail.feed(
            &line(r#"{"type":"assistant","message":{"id":"m4","content":[{"type":"text","text":"Back."}]}}"#),
            9,
        );
        assert_eq!(tail.limit(), None);
    }

    #[test]
    fn noise_makes_nothing() {
        // The fixture's bookkeeping lines with one 300 KB line of filler among them.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("noise.jsonl");
        let fixture = std::fs::read_to_string(fixture_path("claude-noise.jsonl")).unwrap();
        let (head, rest) = fixture.split_at(fixture.find('\n').unwrap() + 1);
        let filler = format!("{{\"type\":\"api-request-blob\",\"blob\":\"{}\"}}\n", "f".repeat(300 * 1024));
        std::fs::write(&path, format!("{head}{filler}{rest}")).unwrap();
        let window = crate::host::sessions::tail::read_window(&path, None, 0).unwrap();
        let mut tail = ClaudeTail::new(None);
        let mut items = Vec::new();
        for line in &window.lines {
            items.extend(tail.feed(line, 7));
        }
        assert!(window.lines.len() >= 7, "the window grew past the long line");
        assert!(items.is_empty());
        assert_eq!(tail.guess(u64::MAX), SessionState::Working);
        assert_eq!(tail.first_user_text, None);
    }

    #[test]
    fn wrappers_side_chains_and_dirty_text() {
        let mut tail = ClaudeTail::new(Some(PathBuf::from("/w")));
        let line = |offset: u64, text: &str| Line { offset, bytes: text.as_bytes().to_vec() };
        let made = tail.feed(
            &line(0, r#"{"type":"user","uuid":"u1","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#),
            1,
        );
        assert!(made.is_empty(), "a command wrapper isn't shown");
        let made = tail.feed(
            &line(100, r#"{"type":"assistant","isSidechain":true,"message":{"id":"m","content":[{"type":"text","text":"inner"}]}}"#),
            1,
        );
        assert!(made.is_empty());
        let made = tail.feed(
            &line(200, r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#),
            1,
        );
        assert!(made.is_empty());
        let long = "é".repeat(api::MAX_ITEM_TEXT);
        let dirty = format!(
            r#"{{"type":"user","uuid":"u2","message":{{"role":"user","content":"a\u001b[31mb\u202ec {long}"}}}}"#
        );
        let made = tail.feed(&line(300, &dirty), 1);
        assert_eq!(made.len(), 1);
        let text = made[0].text.as_deref().unwrap();
        assert!(text.starts_with("a[31mbc "), "control and bidi characters are stripped");
        assert!(made[0].truncated && text.len() <= api::MAX_ITEM_TEXT);
        assert_eq!(made[0].seq, 300 << 6);
        assert_eq!(made[0].ts_ms, 1, "no timestamp: the file's time");
    }

    #[test]
    fn messages_from_the_claude_app_are_the_users_words() {
        let mut tail = ClaudeTail::new(Some(PathBuf::from("/w")));
        let mut said = |v: Value| {
            let made = tail.feed_value(&v, 100, 1);
            assert!(made.iter().all(|i| i.kind == ItemKind::User));
            made.into_iter().map(|i| (i.id, i.text.unwrap())).collect::<Vec<_>>()
        };
        let user = |content: Value| {
            serde_json::json!({ "type": "user", "uuid": "u1", "origin": { "kind": "human" },
                "message": { "role": "user", "content": content } })
        };
        let text = |t: &str| serde_json::json!({ "type": "text", "text": t });
        let note = "<system-reminder>\nLinked sessions now\n</system-reminder>";
        let shown = |t: &str| vec![("u-u1".to_owned(), t.to_owned())];
        // The app puts its notes in a block of their own,
        assert_eq!(said(user([text(note), text("Push both")].into())), shown("Push both"));
        assert_eq!(said(user([text(note), text("One"), text(note), text("Two")].into())), shown("One\nTwo"));
        // or right before the words.
        assert_eq!(said(user(format!("{note}\n\n{note}\nBuild it").into())), shown("Build it"));
        assert_eq!(
            said(user("Why does <system-reminder> show?".into())),
            shown("Why does <system-reminder> show?")
        );
        for nothing in [
            note.to_owned(),
            format!("{note}\n "),
            "<system-reminder>cut off".into(),
            format!("{note}<command-name>/clear</command-name>"),
        ] {
            assert_eq!(said(user([text(&nothing)].into())), []);
        }
        // What was pasted is shown without its marks, HTML as it was written.
        let paste = "Why?\n<pasted_content id=\"a1\">\nerror: x < y > z\n</pasted_content id=\"a1\">\nThanks";
        assert_eq!(said(user(paste.into())), shown("Why?\n\nerror: x < y > z\n\nThanks"));
        assert_eq!(said(user("<pasted_content id=\"b\">log</pasted_content>".into())), shown("log"));
        assert_eq!(said(user("<div> isn't closed".into())), shown("<div> isn't closed"));
        assert_eq!(said(user("<bash-input>ls</bash-input>".into())), []);
        let image = serde_json::json!({ "type": "image", "source": {} });
        assert_eq!(said(user([text(note), image.clone()].into())), shown("[Image]"));
        // Sent while Claude worked.
        let queued = |mode: &str, origin: Value, prompt: Value| {
            serde_json::json!({ "type": "attachment", "uuid": "u1", "attachment": {
                "type": "queued_command", "commandMode": mode, "origin": origin, "prompt": prompt } })
        };
        let human = serde_json::json!({ "kind": "human" });
        assert_eq!(said(queued("prompt", human.clone(), "Also this".into())), shown("Also this"));
        assert_eq!(said(queued("prompt", Value::Null, "Also this".into())), shown("Also this"));
        assert_eq!(said(queued("prompt", human, [image, text("Look")].into())), shown("Look"));
        // Not by the user: a task that ended, another session, the summary of a compacted chat.
        let task = serde_json::json!({ "kind": "task-notification" });
        assert_eq!(said(queued("task-notification", task, "<task-notification>".into())), []);
        assert_eq!(said(queued("prompt", serde_json::json!({ "kind": "peer" }), "Hello".into())), []);
        assert_eq!(
            said(serde_json::json!({ "type": "attachment", "attachment": { "type": "environment" } })),
            []
        );
        let mut summary = user("This session is being continued from a previous conversation".into());
        summary["isCompactSummary"] = true.into();
        assert_eq!(said(summary), []);
        assert_eq!(tail.title().as_deref(), Some("Push both"));
    }

    #[test]
    fn seqs_are_unique_increasing_and_stable() {
        let lines = fixture_lines("claude-idle.jsonl");
        let read = || {
            let mut tail = ClaudeTail::new(None);
            let mut seqs = Vec::new();
            for line in &lines {
                for item in tail.feed(line, 0) {
                    if item.rev == 0 {
                        seqs.push(item.seq);
                    }
                }
            }
            seqs
        };
        let first = read();
        assert!(first.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(first, read());
    }
}
