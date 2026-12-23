// SPDX-License-Identifier: MPL-2.0
//! Dev servers on the phone (phase 5, §V9.2): the TCP ports a thread's agent,
//! and the processes it started, listen on; and from phase 6 (§X3.5) its
//! script runs' shells and theirs. While one of those runs the host looks
//! every 5 s for a minute after a command or run starts, else every 30 s;
//! what it finds rides `thread.state` as `ThreadInfo.ports`, oldest first,
//! at most [`MAX_PORTS`], until the thread has no root left.
//!
//! Only `/proc` is read: each of this user's processes' `stat` (its parent
//! and start time), the `fd` links of at most 64 processes in the agent's
//! tree (256 descriptors each, which sockets they hold), and `net/tcp` and
//! `net/tcp6` (at most 1 MiB each). A process's start time is read with its
//! pid and again after its descriptors, so a pid used again in between counts
//! for nothing. Never `environ`, `cmdline` or any other file of a process.
//! Nothing is probed or connected to, and nothing is stored.
//!
//! A server in another network namespace (a container) isn't seen.
//!
//! [`scan`] blocks; the host calls it from `spawn_blocking`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::fs::{Mode, OFlags};

use crate::api::*;
use crate::host::Host;
use crate::host::sessions::procs;
use crate::host::store::now_ms;
use crate::host::threads::Entry;

/// How often a thread is looked at for a minute after a command starts.
pub const FAST_EVERY: Duration = Duration::from_secs(5);
pub const FAST_FOR: Duration = Duration::from_secs(60);
/// How often otherwise, while its agent's process runs.
pub const SLOW_EVERY: Duration = Duration::from_secs(30);
/// Processes of one tree looked at, the agent's own included.
pub const MAX_TREE: usize = 64;
/// Descriptors of one process looked at.
pub const MAX_FDS: usize = 256;
/// What is read of `net/tcp` and of `net/tcp6`.
pub const MAX_NET_FILE: u64 = 1 << 20;
/// `/proc` entries listed to find a tree: as many processes as the session
/// scan looks at, and the few dozen other names before the pids.
const MAX_LISTED: usize = MAX_PROC_SCAN + 256;
const MAX_STAT: u64 = 4096;
/// `st` of a listening socket.
const LISTEN: &str = "0A";

/// A process, by its pid and its start time (clock ticks after boot, `stat`
/// field 22), read together: a later process with the same pid differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Root {
    pub pid: u32,
    pub start_ticks: u64,
}

impl Root {
    /// `pid` as it is now. Read a thread's agent while the host still holds
    /// its process (not yet reaped), so the pid can't be another's yet.
    pub fn read(proc_root: &Path, pid: u32) -> Option<Root> {
        let stat = read_stat(&proc_root.join(pid.to_string()))?;
        Some(Root { pid, start_ticks: stat.start_ticks })
    }
}

/// Where and as whom [`scan`] looks.
#[derive(Debug, Clone)]
pub struct Look {
    /// `/proc`, or a fake tree in tests.
    pub proc_root: PathBuf,
    /// This user: only its processes and sockets count.
    pub euid: u32,
    /// Whose a `/proc/<pid>` folder is.
    pub owner: fn(&Path) -> Option<u32>,
}

impl Look {
    pub fn new(proc_root: PathBuf) -> Look {
        Look { proc_root, euid: crate::client::euid(), owner: procs::owner }
    }

    fn ours(&self, dir: &Path) -> bool {
        (self.owner)(dir) == Some(self.euid)
    }
}

/// The ports one tree listens on (each at least [`MIN_PORT`]), and where.
pub type Found = BTreeMap<u16, Reach>;

/// Opens `path` read-only: not through a link, without blocking, and only
/// when it is a regular file.
fn open_regular(path: &Path) -> Option<File> {
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let file = File::from(fd);
    file.metadata().ok()?.is_file().then_some(file)
}

/// At most `limit` bytes of `path`, read from the opened file.
pub(super) fn read_head(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    open_regular(path)?.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

pub(super) fn read_stat(dir: &Path) -> Option<procs::Stat> {
    let bytes = read_head(&dir.join("stat"), MAX_STAT)?;
    procs::parse_stat(&String::from_utf8_lossy(&bytes))
}

/// The `/proc` entries that are processes, at most [`MAX_PROC_SCAN`].
fn pid_dirs(proc_root: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(proc_root) else { return Vec::new() };
    entries
        .flatten()
        .take(MAX_LISTED)
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some((name.parse().ok()?, e.path()))
        })
        .take(MAX_PROC_SCAN)
        .collect()
}

/// This user's processes by parent, each with its start time.
fn children(look: &Look) -> HashMap<u32, Vec<Root>> {
    let mut out: HashMap<u32, Vec<Root>> = HashMap::new();
    for (pid, dir) in pid_dirs(&look.proc_root) {
        if !look.ours(&dir) {
            continue;
        }
        let Some(stat) = read_stat(&dir) else { continue };
        out.entry(stat.ppid).or_default().push(Root { pid, start_ticks: stat.start_ticks });
    }
    for kids in out.values_mut() {
        kids.sort_by_key(|k| k.pid);
    }
    out
}

/// `root` and its descendants among `children`, `root` first, at most
/// [`MAX_TREE`]. A process that started before its parent is not its child:
/// its pid was another's.
fn tree(root: Root, children: &HashMap<u32, Vec<Root>>) -> Vec<Root> {
    let mut out = vec![root];
    let mut seen = HashSet::from([root.pid]);
    let mut at = 0;
    while at < out.len() && out.len() < MAX_TREE {
        let parent = out[at];
        for kid in children.get(&parent.pid).into_iter().flatten() {
            if out.len() == MAX_TREE {
                break;
            }
            if kid.start_ticks >= parent.start_ticks && seen.insert(kid.pid) {
                out.push(*kid);
            }
        }
        at += 1;
    }
    out
}

/// The inode of a descriptor's link target `socket:[<inode>]`.
fn socket_inode(target: &Path) -> Option<u64> {
    target.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
}

/// The sockets `proc` holds, from at most [`MAX_FDS`] descriptors; none when
/// its start time doesn't read the same afterwards (it was another process).
fn sockets(look: &Look, proc: Root) -> Vec<u64> {
    let dir = look.proc_root.join(proc.pid.to_string());
    let Ok(entries) = std::fs::read_dir(dir.join("fd")) else { return Vec::new() };
    let inodes: Vec<u64> = entries
        .flatten()
        .take(MAX_FDS)
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter_map(|target| socket_inode(&target))
        .collect();
    let same = read_stat(&dir).is_some_and(|s| s.start_ticks == proc.start_ticks);
    if same && look.ours(&dir) { inodes } else { Vec::new() }
}

/// A listening row of `net/tcp` or `net/tcp6`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Listening {
    port: u16,
    loopback: bool,
    uid: u32,
    inode: u64,
}

/// One 32-bit word of an address as the kernel prints it: hex, in this
/// machine's byte order.
fn word(hex: &str) -> Option<[u8; 4]> {
    (hex.len() == 8).then_some(())?;
    Some(u32::from_str_radix(hex, 16).ok()?.to_ne_bytes())
}

fn parse_addr(hex: &str) -> Option<IpAddr> {
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        8 => Some(IpAddr::V4(Ipv4Addr::from(word(hex)?))),
        32 => {
            let mut bytes = [0u8; 16];
            for (n, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *chunk = word(&hex[n * 8..n * 8 + 8])?;
            }
            Some(IpAddr::V6(Ipv6Addr::from(bytes)))
        }
        _ => None,
    }
}

/// A row in `LISTEN`; the header and anything else is `None`.
fn parse_row(line: &str) -> Option<Listening> {
    let fields: Vec<&str> = line.split_whitespace().take(10).collect();
    if fields.len() < 10 || fields[3] != LISTEN {
        return None;
    }
    let (addr, port) = fields[1].split_once(':')?;
    let ip = parse_addr(addr)?;
    Some(Listening {
        port: u16::from_str_radix(port, 16).ok()?,
        loopback: ip.to_canonical().is_loopback(),
        uid: fields[7].parse().ok()?,
        inode: fields[9].parse().ok()?,
    })
}

/// The ports each of `roots`' trees listens on, in their order: `None` for
/// a root that is gone, was used again, or isn't this user's. One pass over
/// `/proc` for all of them.
pub fn scan(look: &Look, roots: &[Root]) -> Vec<Option<Found>> {
    let live: Vec<bool> = roots
        .iter()
        .map(|root| {
            let dir = look.proc_root.join(root.pid.to_string());
            look.ours(&dir) && read_stat(&dir).is_some_and(|s| s.start_ticks == root.start_ticks)
        })
        .collect();
    if !live.contains(&true) {
        return vec![None; roots.len()];
    }
    let children = children(look);
    let mut held: Vec<Option<HashSet<u64>>> = Vec::with_capacity(roots.len());
    for (root, live) in roots.iter().zip(&live) {
        if !live {
            held.push(None);
            continue;
        }
        let inodes = tree(*root, &children).into_iter().flat_map(|p| sockets(look, p)).collect();
        held.push(Some(inodes));
    }
    let mut rows = Vec::new();
    if held.iter().flatten().any(|inodes| !inodes.is_empty()) {
        for file in ["tcp", "tcp6"] {
            let Some(bytes) = read_head(&look.proc_root.join("net").join(file), MAX_NET_FILE) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            rows.extend(
                text.lines().filter_map(parse_row).filter(|r| r.uid == look.euid && r.port >= MIN_PORT),
            );
        }
    }
    held.into_iter()
        .map(|inodes| {
            let inodes = inodes?;
            let mut found = Found::new();
            for row in rows.iter().filter(|r| inodes.contains(&r.inode)) {
                let reach = if row.loopback { Reach::Pc } else { Reach::Lan };
                let kept = found.entry(row.port).or_insert(reach);
                if reach == Reach::Lan {
                    *kept = Reach::Lan;
                }
            }
            Some(found)
        })
        .collect()
}

/// `old` brought up to date with `found` at `now_ms`: a port still there
/// keeps when it was first seen, a new one is seen now; oldest first, then by
/// number, at most [`MAX_PORTS`].
pub fn merge(old: &[Port], found: &Found, now_ms: u64) -> Vec<Port> {
    let mut ports: Vec<Port> = found
        .iter()
        .map(|(&port, &reach)| Port {
            port,
            reach,
            since_ms: old.iter().find(|p| p.port == port).map_or(now_ms, |p| p.since_ms),
        })
        .collect();
    ports.sort_by_key(|p| (p.since_ms, p.port));
    ports.truncate(MAX_PORTS);
    ports
}

/// Whose process a root is: the thread's agent (its generation), or one of
/// its script runs' shells (phase 6, §X3.5).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Agent(u64),
    Run(String),
}

/// One thread whose agent's process, or a run's shell, runs.
#[derive(Debug, Clone)]
struct Track {
    roots: BTreeMap<Owner, Root>,
    /// What each root's last look found.
    found: BTreeMap<Owner, Found>,
    /// Looks are [`FAST_EVERY`] until then.
    fast_until: Option<Instant>,
    next: Instant,
}

impl Track {
    fn new(now: Instant) -> Track {
        Track { roots: BTreeMap::new(), found: BTreeMap::new(), fast_until: None, next: now + SLOW_EVERY }
    }

    /// The ports every root's last look found: a port two roots listen on
    /// is the LAN's when either's is.
    fn union(&self) -> Found {
        let mut all = Found::new();
        for (&port, &reach) in self.found.values().flatten() {
            let kept = all.entry(port).or_insert(reach);
            if reach == Reach::Lan {
                *kept = Reach::Lan;
            }
        }
        all
    }

    fn fast(&mut self, now: Instant) {
        self.fast_until = Some(now + FAST_FOR);
        self.next = self.next.min(now);
    }
}

/// The threads looked at, and when each is next.
#[derive(Debug, Default)]
pub struct Watch {
    tracks: HashMap<String, Track>,
}

impl Watch {
    /// `thread`'s agent process `generation` started as `root`: looked at
    /// every [`SLOW_EVERY`] from now, unless the thread is looked at already.
    /// An older process of the agent is replaced; what it found stands until
    /// this one's first look.
    pub fn started(&mut self, thread: &str, generation: u64, root: Root, now: Instant) {
        let track = self.tracks.entry(thread.to_owned()).or_insert_with(|| Track::new(now));
        let older: Vec<Owner> =
            track.roots.keys().filter(|o| matches!(o, Owner::Agent(_))).cloned().collect();
        let mut kept = None;
        for owner in older {
            track.roots.remove(&owner);
            kept = track.found.remove(&owner).or(kept);
        }
        track.roots.insert(Owner::Agent(generation), root);
        if let Some(found) = kept {
            track.found.insert(Owner::Agent(generation), found);
        }
    }

    /// A run's shell started as `root` in `thread`: as a command starting,
    /// looked at on the next tick, then every [`FAST_EVERY`] for [`FAST_FOR`].
    pub fn run_started(&mut self, thread: &str, run: &str, root: Root, now: Instant) {
        let track = self.tracks.entry(thread.to_owned()).or_insert_with(|| Track::new(now));
        track.roots.insert(Owner::Run(run.to_owned()), root);
        track.fast(now);
    }

    /// A command started in `thread`: looked at on the next tick, then every
    /// [`FAST_EVERY`] for [`FAST_FOR`].
    pub fn command(&mut self, thread: &str, now: Instant) {
        if let Some(track) = self.tracks.get_mut(thread) {
            track.fast(now);
        }
    }

    /// `owner`'s root in `thread` is gone: no more looks at it, and what it
    /// found goes. Whether it was looked at.
    pub fn gone(&mut self, thread: &str, owner: &Owner) -> bool {
        let Some(track) = self.tracks.get_mut(thread) else { return false };
        let ours = track.roots.remove(owner).is_some();
        track.found.remove(owner);
        if track.roots.is_empty() {
            self.tracks.remove(thread);
        }
        ours
    }

    /// `thread`'s agent process `generation` is gone. Whether it was looked at.
    pub fn ended(&mut self, thread: &str, generation: u64) -> bool {
        self.gone(thread, &Owner::Agent(generation))
    }

    /// A process of `thread`'s agent newer than `generation` is looked at.
    pub fn newer(&self, thread: &str, generation: u64) -> bool {
        self.tracks
            .get(thread)
            .is_some_and(|t| t.roots.keys().any(|o| matches!(o, Owner::Agent(g) if *g > generation)))
    }

    /// The threads due a look at `now`, each with its roots; the next look
    /// of each is set.
    pub fn due(&mut self, now: Instant) -> Vec<(String, Vec<(Owner, Root)>)> {
        let mut out = Vec::new();
        for (thread, track) in &mut self.tracks {
            if now < track.next {
                continue;
            }
            let fast = track.fast_until.is_some_and(|until| now < until);
            track.next = now + if fast { FAST_EVERY } else { SLOW_EVERY };
            out.push((thread.clone(), track.roots.iter().map(|(o, r)| (o.clone(), *r)).collect()));
        }
        out
    }

    /// What a look at `thread`'s roots found: kept per root, a root found
    /// gone (`None`) dropped. The ports of every root left; `None` when the
    /// thread has none left.
    pub fn found(&mut self, thread: &str, looks: Vec<(Owner, Option<Found>)>) -> Option<Found> {
        for (owner, found) in looks {
            match found {
                Some(found) => {
                    if let Some(track) = self.tracks.get_mut(thread).filter(|t| t.roots.contains_key(&owner))
                    {
                        track.found.insert(owner, found);
                    }
                }
                None => {
                    self.gone(thread, &owner);
                }
            }
        }
        self.ports(thread)
    }

    /// The ports of `thread`'s roots as last looked at; `None` when it has none.
    pub fn ports(&self, thread: &str) -> Option<Found> {
        self.tracks.get(thread).map(Track::union)
    }

    /// Whether `thread` is looked at (tests).
    #[cfg(test)]
    pub(crate) fn watches(&self, thread: &str) -> bool {
        self.tracks.contains_key(thread)
    }
}

impl Host {
    pub(crate) fn lock_ports(&self) -> std::sync::MutexGuard<'_, Watch> {
        self.ports.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Thread `thread_id`'s agent process `generation` started as `pid`: its
    /// ports are looked at while it runs. Call before the process is reaped.
    pub(crate) fn ports_started(&self, thread_id: &str, generation: u64, pid: Option<u32>) {
        let Some(root) = pid.and_then(|pid| Root::read(&self.config.proc_root, pid)) else { return };
        self.lock_ports().started(thread_id, generation, root, Instant::now());
    }

    /// A run's shell started as `pid` in `thread_id`: its ports join the
    /// thread's while it runs. Call before the shell can be reaped.
    pub(crate) fn ports_run_started(&self, thread_id: &str, run: &str, pid: u32) {
        let Some(root) = Root::read(&self.config.proc_root, pid) else { return };
        self.lock_ports().run_started(thread_id, run, root, Instant::now());
    }

    /// A run ended: its shell's ports leave the thread's.
    pub(crate) fn ports_run_ended(&self, thread_id: &str, run: &str) {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            self.lock_ports().gone(thread_id, &Owner::Run(run.to_owned()));
            return;
        };
        if self.ports_drop(entry, &Owner::Run(run.to_owned())) {
            self.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
        }
    }

    /// The ports' tick: looks at the threads due, in one blocking pass.
    pub(crate) async fn ports_tick(self: &Arc<Self>) {
        let due = self.lock_ports().due(Instant::now());
        if due.is_empty() {
            return;
        }
        let look = Look::new(self.config.proc_root.clone());
        let roots: Vec<Root> =
            due.iter().flat_map(|(_, roots)| roots.iter().map(|(_, root)| *root)).collect();
        let Ok(found) = tokio::task::spawn_blocking(move || scan(&look, &roots)).await else { return };
        let mut found = found.into_iter();
        for (thread_id, roots) in due {
            let looks = roots.into_iter().map(|(owner, _)| (owner, found.next().flatten())).collect();
            self.ports_found(&thread_id, looks);
        }
    }

    /// What a look at `thread_id`'s roots found: its ports change, and
    /// `thread.state` says so. `None` for a root: its process is gone. A
    /// look at an agent's process that isn't the thread's current one counts
    /// as gone.
    pub(crate) fn ports_found(&self, thread_id: &str, looks: Vec<(Owner, Option<Found>)>) {
        let mut reg = self.lock_reg();
        let Some(entry) = reg.threads.get_mut(thread_id) else {
            let mut watch = self.lock_ports();
            for (owner, _) in looks {
                watch.gone(thread_id, &owner);
            }
            return;
        };
        let current = entry.session.as_ref().map(|s| s.generation);
        let looks = looks
            .into_iter()
            .map(|(owner, found)| match owner {
                Owner::Agent(g) if current != Some(g) => (owner, None),
                _ => (owner, found),
            })
            .collect();
        let union = self.lock_ports().found(thread_id, looks);
        let ports = match union {
            Some(union) => merge(&entry.info.ports, &union, now_ms()),
            None => Vec::new(),
        };
        if entry.info.ports != ports {
            entry.info.ports = ports;
            self.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
        }
    }

    /// `entry`'s agent process `generation` is gone or was let go: no more
    /// looks at it, and its ports go, unless a newer process of the thread
    /// is looked at (its own looks keep them). A run's ports stay.
    pub(crate) fn ports_ended(&self, entry: &mut Entry, generation: u64) {
        if self.ports_drop(entry, &Owner::Agent(generation)) {
            self.hub.broadcast(&Event::ThreadState(ThreadResult { thread: entry.info.clone() }));
        }
    }

    /// `owner`'s root of `entry` is gone: its ports leave the thread's,
    /// which empty when no root is left. Whether they changed. Nothing
    /// changes while a newer process of the agent is looked at.
    pub(crate) fn ports_drop(&self, entry: &mut Entry, owner: &Owner) -> bool {
        let ports = {
            let mut watch = self.lock_ports();
            watch.gone(&entry.info.id, owner);
            if let Owner::Agent(generation) = owner
                && watch.newer(&entry.info.id, *generation)
            {
                return false;
            }
            watch.ports(&entry.info.id)
        };
        let ports = match ports {
            Some(left) => merge(&entry.info.ports, &left, now_ms()),
            None => Vec::new(),
        };
        if entry.info.ports == ports {
            return false;
        }
        entry.info.ports = ports;
        true
    }
}

#[cfg(test)]
pub(crate) mod tests;
