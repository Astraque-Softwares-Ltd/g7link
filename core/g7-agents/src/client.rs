// SPDX-License-Identifier: MPL-2.0
//! Clients of the host socket: [`Client`] for tokio, [`BlockingClient`] for
//! plain threads, the socket path, and starting the host on demand. A host
//! older than this build (or whose program an upgrade replaced) is swapped
//! for the current one once no thread runs on it.

#[macro_use]
mod methods;

mod blocking;
pub mod calls;
mod host_process;
mod paths;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::{mpsc, oneshot};

use crate::api::*;
use crate::lines::{self, LineRead};
use host_process::is_not_running;

pub use blocking::BlockingClient;
pub use host_process::{HostProcess, Outdated, is_older};
pub use paths::{
    check_private_dir, default_runtime_dir, ensure_private_dir, euid, find_host_binary, socket_path,
    spawn_host, state_dir,
};

/// Overrides the socket path (tests, and the approval bridge).
pub const SOCKET_ENV: &str = "G7_AGENTS_SOCKET";
/// Overrides where the host binary is looked for first.
pub const BIN_ENV: &str = "G7_AGENTS_BIN";
/// How long a request waits for its reply, unless it says otherwise.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request that runs git or forks an agent's session waits
/// (`rewind.*`, `turn.files`, `turn.patch`).
pub const SLOW_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a `thread.start` that makes a worktree waits: the worktree's
/// own time limit and the repository's lock.
pub const WORKTREE_REQUEST_TIMEOUT: Duration = Duration::from_secs(180);
/// After spawning the host, how long connecting is retried, and how often.
pub const SPAWN_WAIT: Duration = Duration::from_secs(3);
pub const SPAWN_RETRY: Duration = Duration::from_millis(50);
/// Events buffered for a client that isn't reading them; later ones are
/// dropped until it catches up.
pub const EVENT_BUFFER: usize = 4096;
/// This build's version: a host reporting an older one is replaced.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How long a host that was asked to stop gets to stop its agents and exit.
pub const STOP_WAIT: Duration = Duration::from_secs(25);
/// How often a stopping host is looked at until it has exited.
const EXIT_POLL: Duration = Duration::from_millis(50);
/// Threads looked at to learn whether any runs (the host keeps at most 200).
const RUNNING_PAGES: usize = 3;
const PROC: &str = "/proc";
/// The host's program file name, in every package.
const HOST_EXE_NAME: &str = "g7-agents";
/// What the kernel appends to `/proc/<pid>/exe` once the file is gone.
const DELETED: &[u8] = b" (deleted)";
const MAX_STAT: u64 = 4096;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("the agent host is not installed")]
    NotInstalled,
    #[error("the agent host did not start")]
    NotStarted,
    #[error("the running agent host could not be stopped")]
    NotStopped,
    #[error("{0} is not private to this user")]
    Insecure(PathBuf),
    #[error("the connection to the agent host closed")]
    Closed,
    #[error("the agent host did not answer in time")]
    Timeout,
    #[error("unexpected reply from the agent host: {0}")]
    Protocol(String),
    #[error(transparent)]
    Remote(#[from] RpcError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl ClientError {
    /// The host's error code, for errors the host returned.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Remote(e) => Some(e.code),
            _ => None,
        }
    }

    /// The host can't be reached (not installed, not running, gone).
    pub fn is_unreachable(&self) -> bool {
        matches!(self, Self::NotInstalled | Self::NotStarted | Self::Closed | Self::Io(_) | Self::Timeout)
    }

    /// The host doesn't have the method: it is older than this build.
    pub fn is_unknown_method(&self) -> bool {
        matches!(self, Self::Remote(e) if e.code == ErrorCode::BadRequest && e.message == UNKNOWN_METHOD)
    }
}

type SpawnFn = dyn Fn() -> Result<(), ClientError> + Send + Sync;

/// Where the host listens, how it is started, and which version is current.
#[derive(Clone)]
pub struct Launch {
    pub socket: PathBuf,
    /// A host reporting an older version is replaced.
    pub version: String,
    spawn: Arc<SpawnFn>,
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launch")
            .field("socket", &self.socket)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Launch {
    /// This build's: [`socket_path`], [`VERSION`], and the binary
    /// [`find_host_binary`] finds, started with [`spawn_host`].
    pub fn current() -> Launch {
        Launch {
            socket: socket_path(),
            version: VERSION.to_owned(),
            spawn: Arc::new(|| {
                let bin = find_host_binary().ok_or(ClientError::NotInstalled)?;
                spawn_host(&bin).map_err(ClientError::from)
            }),
        }
    }

    /// A host on `socket` that `spawn` starts (tests, or another binary).
    pub fn new(
        socket: PathBuf,
        version: impl Into<String>,
        spawn: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> Launch {
        Launch {
            socket,
            version: version.into(),
            spawn: Arc::new(move || spawn().map_err(ClientError::from)),
        }
    }

    fn spawn(&self) -> Result<(), ClientError> {
        (self.spawn)()
    }
}

/// When [`Client::replace`] may stop an outdated host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Only while no thread is working or waiting on it.
    Idle,
    /// Now: its running threads stop (the user agreed to that).
    Now,
}

// ---- Typed calls ----

/// One method call: its name, its params, and how to read its result.
pub struct Call<T> {
    pub method: &'static str,
    pub params: Value,
    /// How long it waits for its reply.
    pub timeout: Duration,
    parse: fn(Value) -> Result<T, serde_json::Error>,
}

impl<T> std::fmt::Debug for Call<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call").field("method", &self.method).finish_non_exhaustive()
    }
}

impl<T> Call<T> {
    fn new<P: Serialize>(
        method: &'static str,
        params: &P,
        parse: fn(Value) -> Result<T, serde_json::Error>,
    ) -> Self {
        Self {
            method,
            params: serde_json::to_value(params).unwrap_or(Value::Null),
            timeout: REQUEST_TIMEOUT,
            parse,
        }
    }

    /// Waits [`SLOW_REQUEST_TIMEOUT`] for its reply.
    fn slow(self) -> Self {
        Self { timeout: SLOW_REQUEST_TIMEOUT, ..self }
    }

    pub fn parse(&self, value: Value) -> Result<T, ClientError> {
        (self.parse)(value).map_err(|e| ClientError::Protocol(e.to_string()))
    }
}

fn unit(_: Value) -> Result<(), serde_json::Error> {
    Ok(())
}

fn parse_as<T: DeserializeOwned>(value: Value) -> Result<T, serde_json::Error> {
    serde_json::from_value(value)
}

fn encode_request(id: u64, method: &str, params: Value) -> Result<String, ClientError> {
    let mut line = serde_json::to_string(&Request { id, method: method.to_owned(), params })
        .map_err(|e| ClientError::Protocol(e.to_string()))?;
    if line.len() > MAX_LINE {
        return Err(ClientError::Remote(RpcError::new(ErrorCode::BadRequest, "request too large")));
    }
    line.push('\n');
    Ok(line)
}

fn into_result(response: Response) -> Result<Value, ClientError> {
    match (response.result, response.error) {
        (_, Some(error)) => Err(ClientError::Remote(error)),
        (Some(result), None) => Ok(result),
        (None, None) => Ok(Value::Object(Default::default())),
    }
}

fn hello_params(client: ClientKind) -> HelloParams {
    HelloParams::new(client, &[])
}

fn no_hello() -> HelloResult {
    HelloResult { version: 0, host_version: String::new(), pid: 0, caps: Vec::new() }
}

// ---- Async client ----

type Pending = HashMap<u64, oneshot::Sender<Result<Value, ClientError>>>;

struct Shared {
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    /// `None` once the connection has closed.
    pending: Mutex<Option<Pending>>,
    next_id: AtomicU64,
    reader: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.lock().unwrap_or_else(|e| e.into_inner()).take() {
            reader.abort();
        }
    }
}

/// Events from the host, in the order it sent them. Ends when the
/// connection closes.
#[derive(Debug)]
pub struct Events {
    rx: mpsc::Receiver<Event>,
}

impl Events {
    pub async fn recv(&mut self) -> Option<Event> {
        self.rx.recv().await
    }

    pub fn try_recv(&mut self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}

/// A connection to the host for tokio code. Cheap to clone; the connection
/// closes when the last clone is dropped. Needs a tokio runtime.
#[derive(Clone)]
pub struct Client {
    shared: Arc<Shared>,
    /// What this client said, for saying it again to a replacement host.
    params: HelloParams,
    hello: HelloResult,
    /// The host process, when it could be told for sure.
    process: Option<HostProcess>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("hello", &self.hello).finish_non_exhaustive()
    }
}

impl Client {
    /// Connects to the socket at `path` and says `hello`.
    pub async fn connect(path: &Path, hello: HelloParams) -> Result<(Client, Events), ClientError> {
        if let Some(dir) = path.parent()
            && !check_private_dir(dir)?
        {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        let stream = UnixStream::connect(path).await?;
        // The kernel's word for who serves the socket, to check the pid `hello` gives.
        let peer = stream.peer_cred().ok().and_then(|cred| cred.pid());
        let (read, write) = stream.into_split();
        let (events_tx, events_rx) = mpsc::channel(EVENT_BUFFER);
        let shared = Arc::new(Shared {
            writer: tokio::sync::Mutex::new(write),
            pending: Mutex::new(Some(HashMap::new())),
            next_id: AtomicU64::new(1),
            reader: Mutex::new(None),
        });
        let reader = tokio::spawn(read_loop(BufReader::new(read), Arc::downgrade(&shared), events_tx));
        *shared.reader.lock().unwrap_or_else(|e| e.into_inner()) = Some(reader);
        let mut client = Client { shared, params: hello.clone(), hello: no_hello(), process: None };
        let value = client
            .call_value(
                method::HELLO,
                serde_json::to_value(&hello).unwrap_or_default(),
                Some(REQUEST_TIMEOUT),
            )
            .await?;
        client.hello = serde_json::from_value(value).map_err(|e| ClientError::Protocol(e.to_string()))?;
        // Read while the connection is open, so the pid is still the host's.
        client.process = peer
            .filter(|&pid| u32::try_from(pid).ok() == Some(client.hello.pid))
            .and_then(|_| HostProcess::read(Path::new(PROC), client.hello.pid));
        Ok((client, Events { rx: events_rx }))
    }

    /// Connects to the host, starting it first if it isn't running (§1.3).
    /// An outdated host that runs no thread is stopped and the current one
    /// started instead; one with threads running is kept, and
    /// [`Client::outdated`] says so.
    pub async fn connect_or_spawn(client: ClientKind) -> Result<(Client, Events), ClientError> {
        Client::connect_or_spawn_with(&Launch::current(), client).await
    }

    /// [`Client::connect_or_spawn`] for the host `launch` describes.
    pub async fn connect_or_spawn_with(
        launch: &Launch,
        kind: ClientKind,
    ) -> Result<(Client, Events), ClientError> {
        Client::connect_or_spawn_as(launch, hello_params(kind)).await
    }

    /// [`Client::connect_or_spawn_with`] saying `hello` (its capabilities,
    /// say), to this host and to one that replaces it.
    pub async fn connect_or_spawn_as(
        launch: &Launch,
        hello: HelloParams,
    ) -> Result<(Client, Events), ClientError> {
        let (client, events) = match Client::connect(&launch.socket, hello.clone()).await {
            Err(ClientError::Io(e)) if is_not_running(&e) => {
                launch.spawn()?;
                // A host just started is the one this build finds; it isn't replaced again.
                return Client::connect_started(launch, &hello).await;
            }
            other => other?,
        };
        match client.replace(launch, When::Idle).await {
            Ok(Some(replaced)) => Ok(replaced),
            Ok(None) => Ok((client, events)),
            Err(e) => {
                tracing::warn!(error = %e, "the outdated agent host wasn't replaced");
                Ok((client, events))
            }
        }
    }

    /// Connects to a host that was just started, retrying for [`SPAWN_WAIT`].
    async fn connect_started(launch: &Launch, hello: &HelloParams) -> Result<(Client, Events), ClientError> {
        let deadline = Instant::now() + SPAWN_WAIT;
        loop {
            tokio::time::sleep(SPAWN_RETRY).await;
            match Client::connect(&launch.socket, hello.clone()).await {
                Err(ClientError::Io(e)) if is_not_running(&e) && Instant::now() < deadline => continue,
                Err(ClientError::Io(e)) if is_not_running(&e) => return Err(ClientError::NotStarted),
                other => return other,
            }
        }
    }

    /// What the host said to `hello`.
    pub fn host(&self) -> &HelloResult {
        &self.hello
    }

    /// The host process, when it could be told for sure (a `g7-agents` of
    /// this user, the pid `hello` gave matching the socket's peer).
    pub fn process(&self) -> Option<&HostProcess> {
        self.process.as_ref()
    }

    /// Why this host should give way to one of `version` ([`VERSION`] for
    /// this build), if it should.
    pub fn outdated(&self, version: &str) -> Option<Outdated> {
        if is_older(&self.hello.host_version, version) {
            Some(Outdated::Older)
        } else if self.process.as_ref().is_some_and(HostProcess::exe_replaced) {
            Some(Outdated::Replaced)
        } else {
            None
        }
    }

    /// Threads working or waiting on this host.
    pub async fn running_threads(&self) -> Result<usize, ClientError> {
        const PAGE: u32 = 100;
        let mut running = 0;
        let mut before = None;
        for _ in 0..RUNNING_PAGES {
            let page = self.threads_list(Some(PAGE), before).await?;
            running += page.iter().filter(|t| t.state.is_running()).count();
            if page.len() < PAGE as usize {
                break;
            }
            before = page.last().map(|t| t.updated_ms);
        }
        Ok(running)
    }

    /// Replaces this host when it is outdated for `launch` and `when` allows:
    /// stops it (SIGTERM to the process read at connect, verified again),
    /// waits until it has exited, starts the current one and connects to it.
    /// `Ok(None)` when it is current, or threads run on it and `when` is
    /// [`When::Idle`]: it's kept, to be replaced once they finish.
    pub async fn replace(
        &self,
        launch: &Launch,
        when: When,
    ) -> Result<Option<(Client, Events)>, ClientError> {
        let Some(why) = self.outdated(&launch.version) else { return Ok(None) };
        if when == When::Idle && self.running_threads().await? > 0 {
            return Ok(None);
        }
        let process = self.process.as_ref().ok_or(ClientError::NotStopped)?;
        tracing::info!(
            ?why,
            host = %self.hello.host_version,
            ours = %launch.version,
            pid = process.pid,
            "replacing the agent host"
        );
        process.terminate(Path::new(PROC))?;
        if !process.exited(Path::new(PROC), STOP_WAIT).await {
            return Err(ClientError::NotStopped);
        }
        launch.spawn()?;
        Client::connect_started(launch, &self.params).await.map(Some)
    }

    /// Sends a request and waits for its result, at most `timeout` (none:
    /// forever).
    pub async fn call_value(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, ClientError> {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let line = encode_request(id, method, params)?;
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.shared.pending.lock().unwrap_or_else(|e| e.into_inner());
            match pending.as_mut() {
                Some(map) => map.insert(id, tx),
                None => return Err(ClientError::Closed),
            };
        }
        let forget = |shared: &Shared| {
            if let Some(map) = shared.pending.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                map.remove(&id);
            }
        };
        let write = async {
            let mut writer = self.shared.writer.lock().await;
            writer.write_all(line.as_bytes()).await
        };
        if let Err(e) = write.await {
            forget(&self.shared);
            return Err(e.into());
        }
        let reply = match timeout {
            Some(limit) => match tokio::time::timeout(limit, rx).await {
                Ok(reply) => reply,
                Err(_) => {
                    forget(&self.shared);
                    return Err(ClientError::Timeout);
                }
            },
            None => rx.await,
        };
        reply.unwrap_or(Err(ClientError::Closed))
    }

    /// Runs a typed call, waiting its [`Call::timeout`].
    pub async fn run<T>(&self, call: Call<T>) -> Result<T, ClientError> {
        let value = self.call_value(call.method, call.params.clone(), Some(call.timeout)).await?;
        call.parse(value)
    }

    with_calls!(async_methods);
}

async fn read_loop(
    mut reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    shared: Weak<Shared>,
    events: mpsc::Sender<Event>,
) {
    let mut buf = Vec::new();
    loop {
        match lines::read_line(&mut reader, &mut buf, MAX_REPLY_LINE).await {
            Ok(LineRead::Line) => {}
            Ok(LineRead::Eof | LineRead::TooLong) | Err(_) => break,
        }
        let Ok(text) = std::str::from_utf8(&buf) else { continue };
        match ServerLine::parse(text) {
            Ok(ServerLine::Response(response)) => {
                let Some(shared) = shared.upgrade() else { break };
                let waiter = shared
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                    .and_then(|map| map.remove(&response.id));
                // A reply nobody waits for (timed out, or never asked) is dropped.
                if let Some(waiter) = waiter {
                    let _ = waiter.send(into_result(response));
                }
            }
            Ok(ServerLine::Event(line)) => {
                if let Some(event) = Event::from_line(&line)
                    && events.try_send(event).is_err()
                {
                    tracing::warn!("agent host events are not being read; dropped one");
                }
            }
            Err(_) => tracing::debug!("ignored a line from the agent host that isn't JSON"),
        }
    }
    if let Some(shared) = shared.upgrade() {
        // Dropping the waiters makes every outstanding call fail with Closed.
        shared.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

/// A typed result from a raw value (for callers of `call_value`).
pub fn parse_result<T: DeserializeOwned>(value: Value) -> Result<T, ClientError> {
    serde_json::from_value(value).map_err(|e| ClientError::Protocol(e.to_string()))
}

#[cfg(test)]
mod tests;
