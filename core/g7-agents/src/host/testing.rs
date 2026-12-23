// SPDX-License-Identifier: MPL-2.0
//! A host for tests: no socket, no agents, and connections that only listen.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{Notify, mpsc};

use super::hub::{Caps, ClientSlot, Hub, Outbox, Subscription};
use super::requests::open_images;
use super::{
    Config, Host, IDLE_EXIT, ProbeCache, awake, commands, db, drafts, files, git, notify, phone, ports,
    scripts, sessions, source, undo, usage,
};
use crate::api::*;
use crate::host::notify::Notifier;
use crate::host::store::{Store, StoreHandle};
use crate::host::threads::Registry;

impl Hub {
    /// A connection of `kind` that views `thread_id`; its id.
    pub(crate) fn test_viewer(&self, kind: ClientKind, thread_id: Option<&str>) -> u64 {
        let mut clients = self.lock();
        let id = clients.keys().max().map_or(1, |n| n + 1);
        let mut slot = ClientSlot::new(kind, Caps::default(), Arc::new(Outbox::new()));
        slot.viewing = thread_id.map(str::to_owned);
        clients.insert(id, slot);
        id
    }

    /// A connection subscribed to every thread with `caps`; its id.
    pub(crate) fn test_subscriber(&self, caps: Caps) -> u64 {
        let mut clients = self.lock();
        let id = clients.keys().max().map_or(1, |n| n + 1);
        let mut slot = ClientSlot::new(ClientKind::Test, caps, Arc::new(Outbox::new()));
        slot.subscription =
            Some(Subscription { threads: ThreadSelection::All, deltas: true, sessions: false });
        clients.insert(id, slot);
        id
    }

    /// A G7 Link connection that said `handoff` and/or `photo`; its id.
    pub(crate) fn test_link(&self, handoff: bool, photo: bool) -> u64 {
        let mut clients = self.lock();
        let id = clients.keys().max().map_or(1, |n| n + 1);
        let mut slot = ClientSlot::new(ClientKind::Link, Caps::default(), Arc::new(Outbox::new()));
        slot.handoff = handoff;
        slot.photo = photo;
        clients.insert(id, slot);
        id
    }

    /// G7 Link, with a phone an agent may use an app on.
    pub(crate) fn test_phone_link(&self) -> u64 {
        let id = self.test_link(false, false);
        if let Some(slot) = self.lock().get_mut(&id) {
            slot.phone_use = true;
        }
        id
    }

    /// A test connection goes.
    pub(crate) fn test_close(&self, client: u64) {
        self.lock().remove(&client);
    }

    /// The lines a test connection was sent, oldest first.
    pub(crate) fn test_lines(&self, client: u64) -> Vec<String> {
        let clients = self.lock();
        let Some(slot) = clients.get(&client) else { return Vec::new() };
        std::iter::from_fn(|| slot.outbox.pop()).map(|l| l.text).collect()
    }

    pub(crate) fn test_view(&self, client: u64, thread_id: Option<&str>) {
        self.set(client, |slot| slot.viewing = thread_id.map(str::to_owned));
    }
}

/// A host with no socket and no agents, for tests of the registry.
pub(crate) fn test_host(dir: &std::path::Path, approval_lifetime_ms: u64) -> Arc<Host> {
    test_host_with(dir, approval_lifetime_ms, None, Vec::new())
}

/// A test host whose environment is `env` (it finds `git` on its `PATH`).
pub(crate) fn test_host_env(dir: &std::path::Path, env: Vec<(OsString, OsString)>) -> Arc<Host> {
    test_host_with(dir, APPROVAL_LIFETIME_MS, None, env)
}

/// [`test_host`] whose notifications land in the receiver.
pub(crate) fn test_host_noting(
    dir: &std::path::Path,
    approval_lifetime_ms: u64,
) -> (Arc<Host>, mpsc::UnboundedReceiver<notify::Note>) {
    let (notifier, notes) = Notifier::recording();
    (test_host_with(dir, approval_lifetime_ms, Some(notifier), Vec::new()), notes)
}

fn test_host_with(
    dir: &std::path::Path,
    approval_lifetime_ms: u64,
    notifier: Option<Notifier>,
    env: Vec<(OsString, OsString)>,
) -> Arc<Host> {
    let config = Config {
        socket: dir.join("host.sock"),
        runtime_dir: dir.to_owned(),
        data_dir: dir.join("data"),
        claude_bin: None,
        codex_bin: None,
        bridge_exe: PathBuf::from("/bin/false"),
        notify: false,
        env,
        idle_exit: IDLE_EXIT,
        agent_idle: Duration::from_millis(AGENT_IDLE_MS),
        approval_lifetime_ms,
        claude_home: dir.join("claude"),
        codex_home: dir.join("codex"),
        proc_root: dir.join("proc"),
        sessions: true,
        keep_awake_bus: false,
    };
    let mut db = db::Db::open(&config.data_dir).unwrap();
    let store = Store::open(config.data_dir.clone()).unwrap();
    let registry = Registry::load(&store, Some(&mut db), approval_lifetime_ms);
    let (events, _) = mpsc::unbounded_channel();
    let images = open_images(&config);
    Arc::new(Host {
        hub: Hub::default(),
        store: StoreHandle::spawn(store, Some(db)).unwrap(),
        reg: Mutex::new(registry),
        probes: tokio::sync::Mutex::new(ProbeCache::default()),
        folders_lock: tokio::sync::Mutex::new(()),
        events,
        notifier,
        hostname: "test-pc".into(),
        sessions: sessions::Sessions::new(&config),
        keep_awake: std::sync::atomic::AtomicBool::new(true),
        limit_alarm: std::sync::atomic::AtomicBool::new(true),
        photos: Mutex::new(phone::Photos::default()),
        phone_use: Mutex::default(),
        ports: Mutex::new(ports::Watch::default()),
        awake: awake::Awake::spawn(awake::Source::Off, true, awake::release_delay()),
        usage: Mutex::new(usage::Usage::new(Duration::from_millis(LIMITS_EVENT_MS))),
        drafts: Mutex::new(drafts::Drafts::default()),
        drafts_generation: AtomicU64::new(0),
        history: Mutex::new(drafts::History::default()),
        files: files::FileIndex::default(),
        commands: Mutex::new(commands::Commands::default()),
        images,
        uploads: Mutex::new(HashMap::new()),
        rewinds: Mutex::new(undo::RewindTokens::default()),
        searches: Mutex::new(HashMap::new()),
        git: git::Git::new(&config.env),
        scm: None,
        source: source::Source::load(&config.data_dir),
        scripts: scripts::Scripts::default(),
        clients: AtomicUsize::new(0),
        next_client: AtomicU64::new(1),
        idle_since: Mutex::new(Instant::now()),
        shutdown: Notify::new(),
        config,
    })
}
