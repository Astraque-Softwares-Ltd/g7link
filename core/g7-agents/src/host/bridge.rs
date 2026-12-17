// SPDX-License-Identifier: MPL-2.0
//! `g7-agents mcp-approve` (§4.5): the stdio MCP server Claude calls through
//! `--permission-prompt-tool`. Each `tools/call` becomes a `bridge.ask` on
//! the host socket, and the user's answer goes back to Claude.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use crate::api::{
    self, BridgeAskResult, BridgeBehavior, BridgePhoneResult, BridgeToolsResult, ClientKind, HelloParams,
};
use crate::client::{Client, ClientError, SOCKET_ENV};
use crate::lines::{self, LineRead};

pub const TOKEN_ENV: &str = "G7_AGENTS_BRIDGE_TOKEN";
/// `arguments` larger than this are denied without asking.
pub const MAX_ARGUMENTS: usize = 200_000;
/// A line from Claude, at most.
const MAX_IN_LINE: usize = 16 * 1024 * 1024;

pub const DENY_USER: &str = "The user denied this.";
pub const DENY_NO_HOST: &str = "The approval service is not running.";
pub const DENY_TOO_LARGE: &str = "Too large to review.";

/// What to do with one line from Claude.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Reply(Value),
    Ask {
        id: Value,
        tool_name: String,
        input: Value,
        tool_use_id: String,
    },
    /// A phone tool ([`super::phone_use`]).
    Phone {
        id: Value,
        tool: String,
        input: Value,
        tool_use_id: String,
    },
    Cancel {
        tool_use_id: String,
    },
    Nothing,
}

/// The tool result Claude reads: one text block whose text is JSON.
pub fn decision_reply(id: &Value, behavior: BridgeBehavior, message: Option<&str>) -> Value {
    let body = match behavior {
        BridgeBehavior::Allow => json!({"behavior": "allow"}),
        BridgeBehavior::Deny => json!({"behavior": "deny", "message": message.unwrap_or(DENY_USER)}),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": body.to_string()}]}})
}

/// [`decision_reply`] for the host's answer, with the tool's updated input
/// when it allows one (a question's answers).
pub fn result_reply(id: &Value, result: &BridgeAskResult) -> Value {
    let body = match (result.behavior, &result.updated_input) {
        (BridgeBehavior::Allow, Some(input)) => json!({"behavior": "allow", "updatedInput": input}),
        (behavior, _) => return decision_reply(id, behavior, result.message.as_deref()),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": body.to_string()}]}})
}

/// [`BridgePhoneResult`] as the agent reads it: the text, then the picture.
fn phone_reply(id: &Value, result: &BridgePhoneResult) -> Value {
    let mut content = vec![json!({"type": "text", "text": result.text})];
    if let (Some(mime), Some(data)) = (&result.mime, &result.data) {
        content.push(json!({"type": "image", "mimeType": mime, "data": data}));
    }
    json!({"jsonrpc": "2.0", "id": id, "result": {"content": content, "isError": result.error}})
}

/// The tools for an app on the phone, listed where G7 Link is or was open.
fn phone_tools() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({"name": name, "description": description,
            "inputSchema": {"type": "object", "properties": properties, "required": required}})
    };
    let place = |axis: &str| json!({"type": "number", "description": format!("{axis} in pixels of the last picture")});
    let number =
        || json!({"type": "integer", "description": "Its number in the last list of what's on the app"});
    vec![
        tool(
            "phone_open",
            "Open an app the user is building on their real phone, to see it and try it. It runs on a screen \
             of its own, and only debug builds and Expo Go can be opened. The user is asked the first time. \
             Answers with a picture of the app and a numbered list of what's on it.",
            json!({"app": {"type": "string", "description": "The app's name or package"}}),
            &["app"],
        ),
        tool("phone_look", "A new picture of the app open on the phone, and what's on it.", json!({}), &[]),
        tool(
            "phone_tap",
            "Tap something in the app open on the phone: by its number in the last list, or by x and y when \
             it isn't listed. Answers with the app as it is afterwards.",
            json!({"number": number(), "x": place("From the left"), "y": place("From the top"),
                "target": {"type": "string", "description": "What you tap, as it reads on the screen"},
                "long": {"type": "boolean", "description": "Press and hold"}}),
            &["target"],
        ),
        tool(
            "phone_type",
            "Type into the focused field of the app open on the phone. Tap the field first. Letters, digits \
             and common symbols only.",
            json!({"text": {"type": "string"}}),
            &["text"],
        ),
        tool(
            "phone_scroll",
            "Scroll the app open on the phone, or one part of it by its number in the last list.",
            json!({"direction": {"type": "string", "enum": ["up", "down", "left", "right"]},
                "number": number()}),
            &["direction"],
        ),
        tool("phone_back", "Press Back in the app open on the phone.", json!({}), &[]),
        tool(
            "phone_log",
            "The newest lines the app itself logged on the phone: a crash and its stack, or what the code \
             prints. Works after the app closed, too.",
            json!({}),
            &[],
        ),
        tool("phone_close", "Close the app on the phone when you're done with it.", json!({}), &[]),
    ]
}

fn error_reply(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The protocol, without I/O.
#[derive(Debug, Default)]
pub struct BridgeCore {
    /// `tools/call` request ids waiting for the user, and their tool use ids.
    asking: HashMap<String, String>,
    cancelled: HashSet<String>,
    /// The phone tools are listed.
    pub phone: bool,
}

fn key(id: &Value) -> String {
    id.to_string()
}

impl BridgeCore {
    pub fn handle(&mut self, msg: &Value) -> Action {
        let id = msg.get("id").filter(|id| !id.is_null());
        let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
        let params = msg.get("params").unwrap_or(&Value::Null);
        let Some(id) = id else {
            if method == "notifications/cancelled"
                && let Some(request) = params.get("requestId")
            {
                let request = key(request);
                if let Some(tool_use_id) = self.asking.remove(&request) {
                    self.cancelled.insert(request);
                    return Action::Cancel { tool_use_id };
                }
            }
            return Action::Nothing;
        };
        match method {
            "initialize" => {
                let version = params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18"));
                Action::Reply(json!({"jsonrpc": "2.0", "id": id, "result": {
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "g7", "version": env!("CARGO_PKG_VERSION")},
                }}))
            }
            "tools/list" => {
                let mut tools = vec![json!({
                    "name": "approve",
                    "description": "Ask the user to approve a tool call.",
                    "inputSchema": {"type": "object", "properties": {
                        "tool_name": {"type": "string"},
                        "input": {"type": "object"},
                        "tool_use_id": {"type": "string"},
                    }, "required": ["tool_name", "input"]},
                })];
                if self.phone {
                    tools.extend(phone_tools());
                }
                Action::Reply(json!({"jsonrpc": "2.0", "id": id, "result": {"tools": tools}}))
            }
            "ping" => Action::Reply(json!({"jsonrpc": "2.0", "id": id, "result": {}})),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
                let phone = self.phone && name.starts_with("phone_");
                if name != "approve" && !phone {
                    return Action::Reply(error_reply(id, -32602, "unknown tool"));
                }
                let args = params.get("arguments").unwrap_or(&Value::Null);
                if args.to_string().len() > MAX_ARGUMENTS {
                    return Action::Reply(decision_reply(id, BridgeBehavior::Deny, Some(DENY_TOO_LARGE)));
                }
                let meta_id = || {
                    params.get("_meta").and_then(|m| m.get("claudecode/toolUseId")).and_then(Value::as_str)
                };
                if phone {
                    // Its own id when the agent gives none, so a cancel finds it.
                    let tool_use_id = meta_id().map_or_else(|| format!("phone-{}", key(id)), str::to_owned);
                    let tool_use_id = api::cut(&tool_use_id, api::MAX_BRIDGE_TOOL_USE_ID).to_owned();
                    self.asking.insert(key(id), tool_use_id.clone());
                    return Action::Phone {
                        id: id.clone(),
                        tool: api::cut(name, api::MAX_BRIDGE_TOOL_NAME).to_owned(),
                        input: args.clone(),
                        tool_use_id,
                    };
                }
                let tool_name = args.get("tool_name").and_then(Value::as_str).unwrap_or_default();
                let tool_name = api::cut(tool_name, api::MAX_BRIDGE_TOOL_NAME).to_owned();
                let tool_use_id =
                    args.get("tool_use_id").and_then(Value::as_str).or_else(meta_id).unwrap_or_default();
                let tool_use_id = api::cut(tool_use_id, api::MAX_BRIDGE_TOOL_USE_ID).to_owned();
                let input = args.get("input").cloned().unwrap_or_else(|| json!({}));
                self.asking.insert(key(id), tool_use_id.clone());
                Action::Ask { id: id.clone(), tool_name, input, tool_use_id }
            }
            _ => Action::Reply(error_reply(id, -32601, "method not found")),
        }
    }

    /// Whether request `id` still wants its answer.
    fn wants(&mut self, id: &Value) -> bool {
        let k = key(id);
        self.asking.remove(&k);
        !self.cancelled.remove(&k)
    }

    /// The host answered: the line for Claude, unless the request was
    /// cancelled meanwhile.
    pub fn answered(&mut self, id: &Value, answer: Result<BridgeAskResult, ()>) -> Option<Value> {
        if !self.wants(id) {
            return None;
        }
        Some(match answer {
            Ok(result) => result_reply(id, &result),
            Err(()) => decision_reply(id, BridgeBehavior::Deny, Some(DENY_NO_HOST)),
        })
    }
}

async fn write_line(out: &Mutex<tokio::io::Stdout>, value: &Value) {
    let mut line = value.to_string();
    line.push('\n');
    let mut out = out.lock().await;
    let _ = out.write_all(line.as_bytes()).await;
    let _ = out.flush().await;
}

/// Runs the bridge on stdin/stdout until Claude closes stdin.
pub async fn run() -> std::io::Result<()> {
    let socket = std::env::var_os(SOCKET_ENV).map(PathBuf::from);
    let token = std::env::var(TOKEN_ENV).ok();
    let client = match (socket, token) {
        (Some(socket), Some(token)) => {
            let hello =
                HelloParams { bridge_token: Some(token), ..HelloParams::new(ClientKind::Bridge, &[]) };
            match Client::connect(&socket, hello).await {
                Ok((client, _events)) => Some(client),
                Err(e) => {
                    tracing::warn!("the approval bridge couldn't reach the agent host: {e}");
                    None
                }
            }
        }
        _ => None,
    };
    let phone = match &client {
        Some(client) => client
            .call_value(api::method::BRIDGE_TOOLS, json!({}), Some(crate::client::REQUEST_TIMEOUT))
            .await
            .ok()
            .and_then(|v| serde_json::from_value::<BridgeToolsResult>(v).ok())
            .is_some_and(|tools| tools.phone),
        None => false,
    };
    let core = Arc::new(std::sync::Mutex::new(BridgeCore { phone, ..BridgeCore::default() }));
    let out = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut buf = Vec::new();
    loop {
        match lines::read_line(&mut reader, &mut buf, MAX_IN_LINE).await? {
            LineRead::Line => {}
            LineRead::Eof | LineRead::TooLong => break,
        }
        let Ok(msg) = serde_json::from_slice::<Value>(&buf) else { continue };
        let action = core.lock().unwrap_or_else(|e| e.into_inner()).handle(&msg);
        match action {
            Action::Nothing => {}
            Action::Reply(reply) => write_line(&out, &reply).await,
            Action::Ask { id, tool_name, input, tool_use_id } => {
                let client = client.clone();
                let core = core.clone();
                let out = out.clone();
                tokio::spawn(async move {
                    let answer = match client {
                        Some(client) => {
                            let params =
                                json!({"tool_name": tool_name, "input": input, "tool_use_id": tool_use_id});
                            match client.call_value(api::method::BRIDGE_ASK, params, None).await {
                                Ok(value) => serde_json::from_value::<BridgeAskResult>(value).map_err(|_| ()),
                                Err(ClientError::Remote(e)) => {
                                    tracing::warn!("the agent host refused an approval: {}", e.code);
                                    Err(())
                                }
                                Err(_) => Err(()),
                            }
                        }
                        None => Err(()),
                    };
                    let reply = core.lock().unwrap_or_else(|e| e.into_inner()).answered(&id, answer);
                    if let Some(reply) = reply {
                        write_line(&out, &reply).await;
                    }
                });
            }
            Action::Phone { id, tool, input, tool_use_id } => {
                let client = client.clone();
                let core = core.clone();
                let out = out.clone();
                tokio::spawn(async move {
                    let params = json!({"tool": tool, "input": input, "tool_use_id": tool_use_id});
                    let answer = match client {
                        Some(client) => client.call_value(api::method::BRIDGE_PHONE, params, None).await.ok(),
                        None => None,
                    };
                    let result = answer.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_else(|| {
                        BridgePhoneResult { text: DENY_NO_HOST.into(), error: true, ..Default::default() }
                    });
                    if core.lock().unwrap_or_else(|e| e.into_inner()).wants(&id) {
                        write_line(&out, &phone_reply(&id, &result)).await;
                    }
                });
            }
            Action::Cancel { tool_use_id } => {
                // Inline, so a cancel just before Claude closes stdin still arrives.
                if let Some(client) = &client {
                    let params = json!({"tool_use_id": tool_use_id});
                    let _ = client
                        .call_value(api::method::BRIDGE_CANCEL, params, Some(crate::client::REQUEST_TIMEOUT))
                        .await;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses the text block of a tool result, so `{"behavior": "allow"}`
    /// and `{"behavior":"allow"}` compare equal.
    fn normalize(mut v: Value) -> Value {
        if let Some(text) = v.pointer_mut("/result/content/0/text")
            && let Some(s) = text.as_str()
            && let Ok(parsed) = serde_json::from_str::<Value>(s)
        {
            *text = parsed;
        }
        if let Some(version) = v.pointer_mut("/result/serverInfo/version") {
            *version = json!("*");
        }
        v
    }

    #[test]
    fn replays_the_capture() {
        let log = include_str!("../../tests/fixtures/claude-mcp-approve.log");
        let mut entries: Vec<(bool, Value)> = Vec::new();
        for line in log.lines() {
            if let Some(rest) = line.strip_prefix("IN  ") {
                entries.push((true, serde_json::from_str(rest).unwrap()));
            } else if let Some(rest) = line.strip_prefix("OUT ") {
                entries.push((false, serde_json::from_str(rest).unwrap()));
            }
        }
        let mut core = BridgeCore::default();
        let mut produced: Vec<Value> = Vec::new();
        let mut expected: Vec<Value> = Vec::new();
        let mut asks = Vec::new();
        let mut cancels = Vec::new();
        for (i, (incoming, msg)) in entries.iter().enumerate() {
            if !incoming {
                expected.push(msg.clone());
                continue;
            }
            match core.handle(msg) {
                Action::Reply(reply) => produced.push(reply),
                Action::Ask { id, tool_name, tool_use_id, .. } => {
                    asks.push((tool_name, tool_use_id));
                    // The stub host answers as the capture did, if it did.
                    if let Some((false, out)) = entries.get(i + 1) {
                        let text = out.pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
                        let answer: BridgeAskResult = serde_json::from_str(text).unwrap();
                        produced.extend(core.answered(&id, Ok(answer)));
                    }
                }
                Action::Cancel { tool_use_id } => cancels.push(tool_use_id),
                Action::Phone { .. } => panic!("the capture has no phone"),
                Action::Nothing => {}
            }
        }
        assert_eq!(produced.len(), expected.len());
        for (ours, theirs) in produced.into_iter().zip(expected) {
            if theirs.pointer("/result/tools").is_some() {
                // The capture's stub listed no tools; ours lists `approve`, and no phone.
                assert_eq!(ours.pointer("/result/tools/0/name"), Some(&json!("approve")));
                assert_eq!(ours.pointer("/result/tools/1"), None);
                assert_eq!(ours["id"], theirs["id"]);
                continue;
            }
            assert_eq!(normalize(ours), normalize(theirs));
        }
        assert_eq!(asks.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Write", "Bash", "Bash"]);
        assert_eq!(cancels, ["toolu_01YKsx3mzGkW8veWFK5sKNPF"]);
        // An answer that arrives after the cancel is not sent.
        assert_eq!(
            core.answered(&json!(2), Ok(BridgeAskResult { message: None, ..BridgeAskResult::deny("") })),
            None
        );
    }

    #[test]
    fn the_phone_tools_come_with_g7_link() {
        let call = |id: u32, meta: Value| {
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":"phone_tap","arguments":{"x":3,"y":4,"target":"Save"},"_meta":meta}})
        };
        let mut without = BridgeCore::default();
        let Action::Reply(refused) = without.handle(&call(1, json!({}))) else { panic!() };
        assert_eq!(refused["error"]["code"], -32602);

        let mut core = BridgeCore { phone: true, ..BridgeCore::default() };
        let Action::Reply(list) = core.handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})) else {
            panic!()
        };
        let names: Vec<&str> =
            list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "approve",
                "phone_open",
                "phone_look",
                "phone_tap",
                "phone_type",
                "phone_scroll",
                "phone_back",
                "phone_log",
                "phone_close"
            ]
        );
        assert_eq!(names[1..], crate::host::phone_use::TOOLS, "what Codex is given by name");
        let Action::Phone { id, tool, input, tool_use_id } =
            core.handle(&call(2, json!({"claudecode/toolUseId": "toolu_1"})))
        else {
            panic!()
        };
        assert_eq!((tool.as_str(), tool_use_id.as_str(), &input["x"]), ("phone_tap", "toolu_1", &json!(3)));
        assert!(core.wants(&id));
        let picture = BridgePhoneResult {
            text: "Done.".into(),
            mime: Some("image/png".into()),
            data: Some("AAAA".into()),
            error: false,
        };
        assert_eq!(
            phone_reply(&id, &picture),
            json!({"jsonrpc":"2.0","id":2,"result":{"isError":false,"content":[
                {"type":"text","text":"Done."},{"type":"image","mimeType":"image/png","data":"AAAA"}]}})
        );
        // An agent that gives no id of its own can still take a call back.
        let Action::Phone { tool_use_id, .. } = core.handle(&call(3, json!({}))) else { panic!() };
        let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}});
        assert_eq!(core.handle(&cancel), Action::Cancel { tool_use_id });
        assert!(!core.wants(&json!(3)), "taken back");
    }

    #[test]
    fn oversized_arguments_are_denied_unasked() {
        let mut core = BridgeCore::default();
        let big = "x".repeat(MAX_ARGUMENTS + 1);
        let msg = json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"approve","arguments":{"tool_name":"Write","input":{"content":big}}}});
        let Action::Reply(reply) = core.handle(&msg) else { panic!() };
        let text = reply.pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            json!({"behavior":"deny","message":DENY_TOO_LARGE})
        );
    }

    #[test]
    fn host_unreachable_denies() {
        let mut core = BridgeCore::default();
        let msg = json!({"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"approve","arguments":{"tool_name":"Bash","input":{}}}});
        assert!(matches!(core.handle(&msg), Action::Ask { .. }));
        let reply = core.answered(&json!("a"), Err(())).unwrap();
        assert_eq!(reply["id"], json!("a"));
        assert!(reply.pointer("/result/content/0/text").unwrap().as_str().unwrap().contains(DENY_NO_HOST));
        assert_eq!(
            core.handle(&json!({"jsonrpc":"2.0","id":9,"method":"ping"})),
            Action::Reply(json!({"jsonrpc":"2.0","id":9,"result":{}}))
        );
        assert!(
            matches!(core.handle(&json!({"jsonrpc":"2.0","id":10,"method":"resources/list"})), Action::Reply(r) if r["error"]["code"] == -32601)
        );
    }
}
