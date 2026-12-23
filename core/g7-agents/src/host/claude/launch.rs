// SPDX-License-Identifier: MPL-2.0
//! Starting Claude: session ids, its arguments, a cut copy, and the process.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{ClaudeDriver, MCP_SERVER, PERMISSION_TOOL};
use crate::api::Mode;
use crate::host::agents::{AgentProcess, LaunchSettings, UserInput};
use crate::host::catalog;

/// A new v4 UUID for `--session-id`.
pub fn new_session_id() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

/// A session id as `--resume` accepts it: a UUID.
pub fn is_session_id(id: &str) -> bool {
    id.len() == 36
        && id
            .char_indices()
            .all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// The permission mode flag's value. `ask` is Claude's "Manual", passed as
/// `default`: older CLIs don't know `manual`. `bypassPermissions` needs no
/// `--allow-dangerously-skip-permissions` when the process starts in it,
/// fresh or resumed (spike 2); a mode never changes on a live process.
pub fn permission_mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Ask => "default",
        Mode::AcceptEdits => "acceptEdits",
        Mode::Auto => "auto",
        Mode::Plan => "plan",
        Mode::Full => "bypassPermissions",
    }
}

/// The arguments for one process (§Q4.2): a new session or a resumed one,
/// with the thread's mode, model and effort, and the user's MCP servers
/// unless the folder's switch is off. A model or effort that isn't one we
/// can pass safely is left out (the CLI's default applies).
pub fn args(settings: &LaunchSettings, mcp_config: &Path, session_id: &str, resume: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-mode",
        permission_mode(settings.mode),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(model) = settings.model.as_deref().filter(|m| catalog::valid_model_id(m)) {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    if let Some(effort) = settings.effort.as_deref().and_then(catalog::effort_word) {
        args.extend(["--effort".to_owned(), effort.to_owned()]);
    }
    if !settings.mcp {
        args.push("--strict-mcp-config".to_owned());
    }
    args.push("--mcp-config".to_owned());
    args.push(mcp_config.to_string_lossy().into_owned());
    args.extend(["--permission-prompt-tool".to_owned(), PERMISSION_TOOL.to_owned()]);
    args.push(if resume { "--resume" } else { "--session-id" }.to_owned());
    args.push(session_id.to_owned());
    args
}

/// The arguments for a process that continues a copy of a session
/// (§U6.2): `resume` is the session's id, or the absolute path of a cut
/// copy of its transcript. `--fork-session` only ever goes with `--resume`.
pub fn fork_args(settings: &LaunchSettings, mcp_config: &Path, resume: &str) -> Vec<String> {
    let mut args = args(settings, mcp_config, resume, true);
    args.push("--fork-session".to_owned());
    args
}

/// The arguments of the check that Claude can open a copy (reconcile §5):
/// the catalog probe's flags with the copy to open, no MCP server and no
/// message. Nothing is written while no message is sent [spike S-3.6, 3.7].
pub fn check_args(empty_mcp_config: &Path, resume: &str) -> Vec<String> {
    let mut args = catalog::claude_probe_args(empty_mcp_config);
    args.retain(|a| a != "--no-session-persistence");
    args.extend(["--resume".to_owned(), resume.to_owned(), "--fork-session".to_owned()]);
    args
}

/// What the check's answer says: `Some(true)` the copy opened (Claude
/// answered `request_id`), `Some(false)` it didn't (a `result` came first,
/// or the answer was an error), `None` not yet [spike S-3.7, 3.8, 3.9].
pub fn check_answer(line: &Value, request_id: &str) -> Option<bool> {
    match line.get("type").and_then(Value::as_str) {
        Some("control_response") => {
            let response = line.get("response")?;
            if response.get("request_id").and_then(Value::as_str) != Some(request_id) {
                return None;
            }
            Some(response.get("subtype").and_then(Value::as_str) == Some("success"))
        }
        Some("result") => Some(false),
        _ => None,
    }
}

/// A cut copy of a session's transcript (§U6.2 step 2): a 0600 file named
/// `<16 hex>.jsonl` in the host's runtime directory, removed when this is
/// dropped. It is never parsed beyond the lines' `uuid` and never logged.
#[derive(Debug)]
pub struct CutFile {
    pub(super) path: PathBuf,
}

impl CutFile {
    /// A new, empty cut file in `dir`, and the file to write it through.
    /// Never an existing file, nor a link (`create_new` is `O_EXCL`).
    pub fn create(dir: &Path) -> std::io::Result<(CutFile, std::fs::File)> {
        let name: u64 = rand::random();
        let path = dir.join(format!("{name:016x}{CUT_SUFFIX}"));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        Ok((CutFile { path }, file))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for CutFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

const CUT_SUFFIX: &str = ".jsonl";

/// A name [`CutFile::create`] makes.
pub fn is_cut_name(name: &str) -> bool {
    name.strip_suffix(CUT_SUFFIX).is_some_and(|hex| {
        hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// How the next process of a thread starts from a copy of a session.
#[derive(Debug)]
pub struct ForkStart {
    /// The session the copy is made from.
    pub from: String,
    /// What `--resume` gets: `from`, or the path of `cut`.
    pub resume: String,
    /// Removed once Claude reports the copy's id, or when the process ends.
    pub cut: Option<CutFile>,
}

/// Writes the MCP config that starts our approval bridge, mode 0600.
pub fn write_mcp_config(
    path: &Path,
    bridge_exe: &Path,
    socket: &Path,
    bridge_token: &str,
) -> std::io::Result<()> {
    let config = json!({"mcpServers": {MCP_SERVER: {
        "type": "stdio",
        "command": bridge_exe.to_string_lossy(),
        "args": ["mcp-approve"],
        "env": {"G7_AGENTS_SOCKET": socket.to_string_lossy(), "G7_AGENTS_BRIDGE_TOKEN": bridge_token},
    }}});
    let _ = std::fs::remove_file(path);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(config.to_string().as_bytes())?;
    file.sync_all()
}

/// Everything one Claude process needs.
#[derive(Debug, Clone)]
pub struct Launch {
    pub bin: PathBuf,
    pub cwd: PathBuf,
    /// Used by [`spawn`]; [`spawn_with`] takes the full settings.
    pub mode: Mode,
    pub session_id: String,
    pub resume: bool,
    pub mcp_config: PathBuf,
    pub bridge_exe: PathBuf,
    pub socket: PathBuf,
    pub bridge_token: String,
    pub env: Vec<(OsString, OsString)>,
    pub first_text: String,
    /// The process continues a copy of a session (§U6.2): `session_id`
    /// and `resume` are then not used. Start it with [`spawn_session`].
    pub fork: Option<ForkFrom>,
}

/// A thread's pending copy, for [`Launch::fork`]: made with
/// [`crate::host::fork::launch_fork`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkFrom {
    /// [`crate::host::fork::LaunchHint::encode`].
    pub hint: String,
    /// Where Claude keeps its transcripts (`$CLAUDE_CONFIG_DIR` or `~/.claude`).
    pub claude_home: PathBuf,
    /// Where the cut copy goes: `cut/` in the host's runtime directory.
    pub cut_dir: PathBuf,
}

/// Starts a Claude process for a thread with only its mode set.
pub fn spawn(
    launch: &Launch,
) -> std::io::Result<(AgentProcess, tokio::sync::mpsc::Receiver<crate::host::agents::OutLine>)> {
    spawn_with(launch, &LaunchSettings::new(launch.mode))
}

/// Starts a Claude process that continues a copy of a session (§U6.2):
/// `launch.session_id` is what `--resume` gets ([`ForkStart::resume`]).
pub fn spawn_fork(
    launch: &Launch,
    settings: &LaunchSettings,
) -> std::io::Result<(AgentProcess, tokio::sync::mpsc::Receiver<crate::host::agents::OutLine>)> {
    write_mcp_config(&launch.mcp_config, &launch.bridge_exe, &launch.socket, &launch.bridge_token)?;
    let args = fork_args(settings, &launch.mcp_config, &launch.session_id);
    let spawned = AgentProcess::spawn(&launch.bin, &args, &launch.cwd, &launch.env);
    if spawned.is_err() {
        let _ = std::fs::remove_file(&launch.mcp_config);
    }
    spawned
}

/// Starts a Claude process for a thread and its driver, sending `first`
/// (§Q4.2). With [`Launch::fork`] the process continues a copy of a session
/// (§U6.2): the cut copy is made first when the copy ends at a mark, the
/// process runs with `--resume <session or cut> --fork-session`, and the
/// copy's id comes with Claude's first `system/init` ([`Step::NativeId`]).
/// A copy that can't be made is an error and starts nothing (its message:
/// what went wrong, for the user).
pub fn spawn_session(
    launch: &Launch,
    settings: &LaunchSettings,
    first: UserInput,
) -> std::io::Result<(AgentProcess, tokio::sync::mpsc::Receiver<crate::host::agents::OutLine>, ClaudeDriver)>
{
    let Some(from) = &launch.fork else {
        let (process, lines) = spawn_with(launch, settings)?;
        let driver =
            ClaudeDriver::with_settings(launch.cwd.clone(), launch.session_id.clone(), settings, first);
        return Ok((process, lines, driver));
    };
    let start = crate::host::fork::claude_fork_start(from, &launch.cwd)?;
    let forked = Launch { session_id: start.resume.clone(), resume: true, fork: None, ..launch.clone() };
    let (process, lines) = spawn_fork(&forked, settings)?;
    Ok((process, lines, ClaudeDriver::forking(launch.cwd.clone(), settings, first, start)))
}

/// Starts a Claude process for a thread with its settings (§Q4.2). Not
/// for a [`Launch::fork`]: that needs [`spawn_session`].
pub fn spawn_with(
    launch: &Launch,
    settings: &LaunchSettings,
) -> std::io::Result<(AgentProcess, tokio::sync::mpsc::Receiver<crate::host::agents::OutLine>)> {
    if launch.fork.is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a copy starts with spawn_session",
        ));
    }
    write_mcp_config(&launch.mcp_config, &launch.bridge_exe, &launch.socket, &launch.bridge_token)?;
    let args = args(settings, &launch.mcp_config, &launch.session_id, launch.resume);
    let spawned = AgentProcess::spawn(&launch.bin, &args, &launch.cwd, &launch.env);
    if spawned.is_err() {
        let _ = std::fs::remove_file(&launch.mcp_config);
    }
    spawned
}
