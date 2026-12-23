// SPDX-License-Identifier: MPL-2.0
//! The agent host: accepts clients on the private socket (§2), checks each
//! peer is this user, dispatches requests, and fans events out to
//! subscribers.

pub mod agents;
pub mod attachments;
pub mod awake;
pub mod bridge;
pub mod caller;
pub mod catalog;
pub mod claude;
pub mod codex;
pub mod commands;
mod connection;
pub mod db;
pub mod dispatch;
pub mod drafts;
pub mod env;
pub mod export;
pub mod files;
pub mod fork;
mod found;
pub mod git;
mod hub;
pub mod marks;
pub mod notify;
pub mod phone;
pub mod phone_use;
pub mod places;
pub mod plan;
pub mod ports;
pub mod presence;
pub mod questions;
mod requests;
pub mod scm;
pub mod scripts;
pub mod sessions;
pub mod source;
pub mod store;
pub mod threads;
pub mod undo;
pub mod usage;

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::net::UnixListener;
use tokio::sync::{Notify, mpsc};

use crate::api::*;
use crate::client;
use crate::host::agents::{AgentEvent, EventTx, Probe};
use crate::host::notify::{NoteAction, Notifier};
use crate::host::store::{Store, StoreHandle};
use crate::host::threads::Registry;
use found::FoundStoreOf;
use requests::{client_owner, image_error, open_images};

pub use hub::{Caps, Hub};

/// No client and nothing running for this long: the host exits.
pub const IDLE_EXIT: Duration = Duration::from_secs(15 * 60);
/// Requests one connection may have in flight.
const MAX_IN_FLIGHT: usize = 32;
/// Remembered answered tokens, for `ALREADY_ANSWERED`.
const ANSWERED_KEPT: usize = 4096;

/// Where the host keeps things and which binaries it runs.
#[derive(Debug, Clone)]
pub struct Config {
    pub socket: PathBuf,
    /// The socket's directory: the lock, and the MCP configs.
    pub runtime_dir: PathBuf,
    pub data_dir: PathBuf,
    pub claude_bin: Option<PathBuf>,
    pub codex_bin: Option<PathBuf>,
    /// This binary, which Claude starts as `mcp-approve`.
    pub bridge_exe: PathBuf,
    pub notify: bool,
    /// The environment children are built from.
    pub env: Vec<(OsString, OsString)>,
    pub idle_exit: Duration,
    pub agent_idle: Duration,
    pub approval_lifetime_ms: u64,
    /// `$CLAUDE_CONFIG_DIR`, else `~/.claude`: read for sessions started elsewhere.
    pub claude_home: PathBuf,
    /// `$CODEX_HOME`, else `~/.codex`.
    pub codex_home: PathBuf,
    /// `/proc`, or a fake tree in tests.
    pub proc_root: PathBuf,
    /// Follow sessions started outside G7 (off with `G7_AGENTS_NO_SESSIONS=1`).
    pub sessions: bool,
    /// Take logind's inhibitor while an agent works (off with
    /// `G7_AGENTS_NO_KEEP_AWAKE=1`, and in tests).
    pub keep_awake_bus: bool,
}

impl Config {
    /// Where the session reader looks.
    pub fn session_roots(&self) -> sessions::paths::Roots {
        let config = env::lookup(&self.env, "XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::lookup(&self.env, "HOME").map(|h| PathBuf::from(h).join(".config")));
        sessions::paths::Roots {
            claude_home: self.claude_home.clone(),
            codex_home: self.codex_home.clone(),
            proc_root: self.proc_root.clone(),
            claude_app_dir: config.map(|c| c.join("Claude")),
        }
    }
}

impl Config {
    /// From the process environment (§1.3, §2.1, §3).
    pub fn from_env() -> io::Result<Config> {
        let socket = client::socket_path();
        let runtime_dir =
            socket.parent().map(PathBuf::from).ok_or_else(|| io::Error::other("bad socket path"))?;
        let abs = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        // G7_AGENTS_DATA_DIR keeps a test host's threads apart without
        // changing the XDG_DATA_HOME the agents themselves see.
        let data_dir = match abs("G7_AGENTS_DATA_DIR") {
            Some(dir) => dir,
            None => dirs::data_dir().ok_or_else(|| io::Error::other("no data directory"))?.join("g7-agents"),
        };
        let env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        let roots = sessions::paths::Roots::from_env(&env);
        let sessions = roots.is_some() && std::env::var("G7_AGENTS_NO_SESSIONS").map_or(true, |v| v != "1");
        let roots = roots.unwrap_or(sessions::paths::Roots {
            claude_home: PathBuf::from("/nonexistent/.claude"),
            codex_home: PathBuf::from("/nonexistent/.codex"),
            proc_root: PathBuf::from("/proc"),
            claude_app_dir: None,
        });
        Ok(Config {
            socket,
            runtime_dir,
            data_dir,
            claude_bin: abs("G7_AGENTS_CLAUDE_BIN"),
            codex_bin: abs("G7_AGENTS_CODEX_BIN"),
            bridge_exe: std::env::current_exe()?,
            notify: std::env::var("G7_AGENTS_NO_NOTIFY").map_or(true, |v| v != "1"),
            env,
            idle_exit: IDLE_EXIT,
            agent_idle: Duration::from_millis(AGENT_IDLE_MS),
            approval_lifetime_ms: APPROVAL_LIFETIME_MS,
            claude_home: roots.claude_home,
            codex_home: roots.codex_home,
            proc_root: roots.proc_root,
            sessions,
            keep_awake_bus: std::env::var("G7_AGENTS_NO_KEEP_AWAKE").map_or(true, |v| v != "1"),
        })
    }
}

/// How `serve` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Served {
    /// Another host holds the lock.
    AlreadyRunning,
    /// Stopped by the caller or a signal.
    Stopped,
    /// Nothing to do for [`Config::idle_exit`].
    Idle,
}

// ---- The host ----

/// Probe results, refreshed at most every [`PROBE_CACHE_MS`].
#[derive(Debug, Default)]
pub struct ProbeCache {
    pub at: Option<Instant>,
    pub claude: Option<Probe>,
    pub codex: Option<Probe>,
    pub shown: Option<Vec<AgentInfo>>,
    /// Claude's models and commands, and the CLI version they came from.
    pub claude_catalog: Option<(Option<String>, catalog::ClaudeCatalog)>,
}

pub struct Host {
    pub config: Config,
    pub hub: Hub,
    pub store: StoreHandle,
    pub reg: Mutex<Registry>,
    pub probes: tokio::sync::Mutex<ProbeCache>,
    /// Serializes folder changes so each one is saved before the next.
    pub folders_lock: tokio::sync::Mutex<()>,
    pub events: EventTx,
    pub notifier: Option<Notifier>,
    pub hostname: String,
    pub sessions: sessions::Sessions,
    /// `settings.keep_awake`.
    keep_awake: std::sync::atomic::AtomicBool,
    /// `settings.limit_alarm`.
    limit_alarm: std::sync::atomic::AtomicBool,
    /// The phone photo on its way (`ui.photo`).
    pub(crate) photos: Mutex<phone::Photos>,
    phone_use: Mutex<phone_use::PhoneUse>,
    /// The threads whose ports are looked at (§V9.2).
    pub(crate) ports: Mutex<ports::Watch>,
    pub awake: awake::Awake,
    pub usage: Mutex<usage::Usage>,
    pub drafts: Mutex<drafts::Drafts>,
    /// Bumped on each draft change; a save waits for it to settle.
    pub drafts_generation: AtomicU64,
    pub history: Mutex<drafts::History>,
    pub files: files::FileIndex,
    pub commands: Mutex<commands::Commands>,
    /// `None` when the image store couldn't be opened.
    pub images: Option<attachments::ImageStore>,
    /// Each connection's image upload (one at a time).
    pub uploads: Mutex<HashMap<u64, attachments::Upload>>,
    /// Rewind plans handed out and not yet applied.
    pub rewinds: Mutex<undo::RewindTokens>,
    /// Each connection's running search, stopped when it asks again.
    pub searches: Mutex<HashMap<u64, db::Interrupt>>,
    /// The user's `git`, for restore points; `None` when there is none.
    pub git: Option<Arc<git::Git>>,
    /// Source control (phase 4), with the same `git`; `None` without one.
    pub scm: Option<Arc<scm::Scm>>,
    pub source: source::Source,
    /// Project scripts' runs (phase 6).
    pub scripts: scripts::Scripts,
    clients: AtomicUsize,
    next_client: AtomicU64,
    idle_since: Mutex<Instant>,
    shutdown: Notify,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").field("socket", &self.config.socket).finish_non_exhaustive()
    }
}

impl Host {
    pub(crate) fn lock_reg(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.reg.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn lock_commands(&self) -> std::sync::MutexGuard<'_, commands::Commands> {
        self.commands.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Marks activity for the idle exit.
    pub fn touch(&self) {
        *self.idle_since.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    /// Asks `serve` to stop.
    pub fn stop(&self) {
        self.shutdown.notify_one();
    }

    /// The keep-awake setting.
    pub fn keep_awake_on(&self) -> bool {
        self.keep_awake.load(Ordering::SeqCst)
    }

    /// The limit alarm setting.
    pub fn limit_alarm_on(&self) -> bool {
        self.limit_alarm.load(Ordering::SeqCst)
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "This PC".to_owned())
}

/// Runs the host until `stop` resolves, a signal, or the idle timeout.
pub async fn serve(config: Config, stop: impl std::future::Future<Output = ()>) -> io::Result<Served> {
    client::ensure_private_dir(&config.runtime_dir).map_err(|e| io::Error::other(e.to_string()))?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(config.runtime_dir.join("host.lock"))?;
    // A host that is stopping still holds the lock for a moment.
    let mut tries = 0;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if tries < 10 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(Served::AlreadyRunning),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
    // Cut copies a previous host left (§U6.2 step 4); only once the lock is
    // ours, so a second host never removes a running one's.
    fork::sweep(&config.runtime_dir);
    let _ = std::fs::remove_file(&config.socket);
    let listener = UnixListener::bind(&config.socket)?;
    std::fs::set_permissions(&config.socket, std::fs::Permissions::from_mode(0o600))?;

    // The thread database first: it brings in a file store left by an earlier release.
    let mut db = match db::Db::open(&config.data_dir) {
        Ok(db) => Some(db),
        Err(e) => {
            tracing::warn!("couldn't open the thread store: {e}");
            None
        }
    };
    let store = Store::open(config.data_dir.clone())?;
    let registry = Registry::load(&store, db.as_mut(), config.approval_lifetime_ms);
    let settings = store.load_settings();
    let drafts = drafts::Drafts::load(store.load_drafts());
    let history = drafts::History::load(store.load_history());
    let store = StoreHandle::spawn(store, db)?;
    let images = open_images(&config);
    let awake_source = if config.keep_awake_bus { awake::Source::System } else { awake::Source::Off };
    let (events_tx, mut events_rx) = mpsc::unbounded_channel::<(String, u64, AgentEvent)>();
    let (actions_tx, mut actions_rx) = mpsc::unbounded_channel::<NoteAction>();
    let notifier = config.notify.then(|| Notifier::spawn(actions_tx));
    let git = git::Git::new(&config.env);
    let host = Arc::new(Host {
        hub: Hub::default(),
        store,
        reg: Mutex::new(registry),
        probes: tokio::sync::Mutex::new(ProbeCache::default()),
        folders_lock: tokio::sync::Mutex::new(()),
        events: events_tx,
        notifier,
        hostname: hostname(),
        sessions: sessions::Sessions::new(&config),
        keep_awake: std::sync::atomic::AtomicBool::new(settings.keep_awake),
        limit_alarm: std::sync::atomic::AtomicBool::new(settings.limit_alarm),
        photos: Mutex::new(phone::Photos::default()),
        phone_use: Mutex::new(phone_use::PhoneUse::load(&config.data_dir)),
        ports: Mutex::new(ports::Watch::default()),
        awake: awake::Awake::spawn(awake_source, settings.keep_awake, awake::release_delay()),
        usage: Mutex::new(usage::Usage::new(Duration::from_millis(LIMITS_EVENT_MS))),
        drafts: Mutex::new(drafts),
        drafts_generation: AtomicU64::new(0),
        history: Mutex::new(history),
        files: files::FileIndex::default(),
        commands: Mutex::new(commands::Commands::default()),
        images,
        uploads: Mutex::new(HashMap::new()),
        rewinds: Mutex::new(undo::RewindTokens::default()),
        searches: Mutex::new(HashMap::new()),
        scm: git.clone().map(|git| Arc::new(scm::Scm::new(git, &config.env))),
        git,
        source: source::Source::load(&config.data_dir),
        scripts: scripts::Scripts::default(),
        clients: AtomicUsize::new(0),
        next_client: AtomicU64::new(1),
        idle_since: Mutex::new(Instant::now()),
        shutdown: Notify::new(),
        config,
    });
    host.attach_worktrees();
    host.sessions.set_following_loaded(settings.follow_sessions);
    if host.store.has_db() {
        host.sessions.attach_store(Arc::new(FoundStoreOf { host: Arc::downgrade(&host) }));
    }
    // Turns cut short by the last stop, and refs of threads that are gone.
    let recovered = std::mem::take(&mut host.lock_reg().recovered);
    host.recover_turns(recovered);
    host.sweep_orphan_refs();
    host.arm_limit_alarms();
    tracing::info!(pid = std::process::id(), "agent host serving");

    // Agent events, in order, one at a time.
    let pump = {
        let host = host.clone();
        tokio::spawn(async move {
            while let Some((thread_id, generation, event)) = events_rx.recv().await {
                host.on_agent_event(&thread_id, generation, event);
            }
        })
    };
    let actions = {
        let host = Arc::downgrade(&host);
        tokio::spawn(async move {
            while let Some(action) = actions_rx.recv().await {
                let Some(host) = host.upgrade() else { break };
                host.on_note_action(action);
            }
        })
    };
    // The folders of the threads a client shows (§SC3.2).
    let git_poll = {
        let host = Arc::downgrade(&host);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(source::POLL).await;
                let Some(host) = host.upgrade() else { break };
                host.git_poll().await;
            }
        })
    };
    // The ports each running agent listens on (§V9.2).
    let ports_poll = {
        let host = Arc::downgrade(&host);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(ports::FAST_EVERY).await;
                let Some(host) = host.upgrade() else { break };
                host.ports_tick().await;
            }
        })
    };
    // Probe in the background so the first agents.list is quick.
    {
        let host = host.clone();
        tokio::spawn(async move {
            host.agents(false).await;
        });
    }

    let accept = {
        let host = host.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    // Out of open files, say, which fails again at once: give them time to close.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let host = host.clone();
                tokio::spawn(async move { host.connection(stream).await });
            }
        })
    };

    let outcome = {
        let idle = async {
            let mut ticks: u64 = 0;
            loop {
                tokio::time::sleep(Duration::from_secs(5).min(host.config.idle_exit)).await;
                host.check_folders();
                host.wake_snoozed();
                host.expire_presence();
                host.ring_limit_alarms(store::now_ms());
                host.expire_undos();
                host.git_tick();
                host.scripts_tick();
                host.files.sweep();
                host.drop_stale_uploads();
                ticks += 1;
                // Pending images older than a day go, checked every 10 minutes.
                if ticks.is_multiple_of(120)
                    && let Some(images) = host.images.clone()
                {
                    tokio::spawn(async move { images.sweep().await });
                }
                let busy = host.clients.load(Ordering::SeqCst) > 0
                    || host.any_running()
                    || host.source.running_jobs() > 0
                    || host.scripts.running() > 0;
                if busy {
                    host.touch();
                    continue;
                }
                let since = *host.idle_since.lock().unwrap_or_else(|e| e.into_inner());
                if since.elapsed() >= host.config.idle_exit {
                    return Served::Idle;
                }
            }
        };
        let signals = async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
            let mut int = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()).ok();
            tokio::select! {
                _ = async { match term.as_mut() { Some(s) => { s.recv().await; } None => std::future::pending().await } } => {}
                _ = async { match int.as_mut() { Some(s) => { s.recv().await; } None => std::future::pending().await } } => {}
            }
        };
        tokio::select! {
            outcome = idle => outcome,
            () = stop => Served::Stopped,
            () = signals => Served::Stopped,
            () = host.shutdown.notified() => Served::Stopped,
        }
    };
    accept.abort();
    git_poll.abort();
    ports_poll.abort();
    let _ = std::fs::remove_file(&host.config.socket);
    host.sessions.stop();
    host.stop_runs().await;
    host.stop_jobs().await;
    host.shutdown_threads().await;
    host.files.shutdown().await;
    host.save_drafts_now();
    host.store.flush().await;
    pump.abort();
    actions.abort();
    drop(lock);
    tracing::info!("agent host stopped");
    Ok(outcome)
}

impl Host {
    fn on_note_action(self: &Arc<Self>, action: NoteAction) {
        match action {
            NoteAction::Answer { token, allow } => {
                let decision = if allow { Decision::Allow } else { Decision::Deny };
                if let Err(e) = self.approval_answer(&token, decision, Origin::launcher(), None) {
                    tracing::debug!("a notification answer was refused: {}", e.code);
                }
            }
            NoteAction::Open { thread_id } => self.open_ui(&thread_id),
            NoteAction::Stop { thread_id } => {
                let _ = self.thread_interrupt(&thread_id);
            }
        }
    }

    /// Shows a thread: `ui.open` to the launchers, or the launcher's deep
    /// link when none is connected.
    pub fn open_ui(&self, thread_id: &str) {
        if !is_valid_thread_id(thread_id) || self.hub.ui_open(thread_id) > 0 {
            return;
        }
        let child_env = env::child_env(AgentId::Codex, self.config.env.iter().cloned());
        let Some(bin) = agents::resolve_cli("g7linux", None, &child_env) else { return };
        let spawned = tokio::process::Command::new(bin)
            .arg("deeplink")
            .arg(format!("g7linux://agents/thread/{thread_id}"))
            .env_clear()
            .envs(self.config.env.iter().map(|(k, v)| (k, v)))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut child) = spawned {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
}

/// Keeps the newest answered tokens so a late answer gets `ALREADY_ANSWERED`.
#[derive(Debug, Default)]
pub struct Answered {
    order: VecDeque<String>,
    set: std::collections::HashSet<String>,
}

impl Answered {
    pub fn insert(&mut self, token: String) {
        if self.set.insert(token.clone()) {
            self.order.push_back(token);
            if self.order.len() > ANSWERED_KEPT
                && let Some(old) = self.order.pop_front()
            {
                self.set.remove(&old);
            }
        }
    }

    pub fn contains(&self, token: &str) -> bool {
        self.set.contains(token)
    }
}

#[cfg(test)]
use connection::Role;
#[cfg(test)]
pub(crate) use testing::{test_host, test_host_env, test_host_noting};
#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests;
