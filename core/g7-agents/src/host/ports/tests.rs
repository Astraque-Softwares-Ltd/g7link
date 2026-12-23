// SPDX-License-Identifier: MPL-2.0

use super::*;

const ME: u32 = 1000;
const START: u64 = 5000;

/// A fake `/proc`: processes, their descriptors, and `net/tcp(6)`, all
/// this user's.
pub(crate) struct FakeProc {
    root: PathBuf,
    euid: u32,
    _dir: Option<tempfile::TempDir>,
}

impl FakeProc {
    pub(crate) fn new() -> FakeProc {
        let dir = tempfile::tempdir().unwrap();
        FakeProc::at(dir.path(), ME).keeping(dir)
    }

    /// One at `root`, whose sockets are `euid`'s.
    pub(crate) fn at(root: &Path, euid: u32) -> FakeProc {
        std::fs::create_dir_all(root.join("net")).unwrap();
        let header = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        for file in ["tcp", "tcp6"] {
            std::fs::write(root.join("net").join(file), header).unwrap();
        }
        FakeProc { root: root.to_owned(), euid, _dir: None }
    }

    fn keeping(self, dir: tempfile::TempDir) -> FakeProc {
        FakeProc { _dir: Some(dir), ..self }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn process(&self, pid: u32, ppid: u32, start: u64) {
        let dir = self.root().join(pid.to_string());
        std::fs::create_dir_all(dir.join("fd")).unwrap();
        let stat = format!(
            "{pid} (node) S {ppid} {pid} {pid} 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 {start} 1000 100 0"
        );
        std::fs::write(dir.join("stat"), stat).unwrap();
        let _ = std::os::unix::fs::symlink("/dev/null", dir.join("fd").join("0"));
    }

    pub(crate) fn socket(&self, pid: u32, fd: u32, inode: u64) {
        let link = self.root().join(pid.to_string()).join("fd").join(fd.to_string());
        std::os::unix::fs::symlink(format!("socket:[{inode}]"), link).unwrap();
    }

    /// A row of `net/tcp` (IPv4) or `net/tcp6`, as the kernel writes it.
    pub(crate) fn row(&self, ip: IpAddr, port: u16, state: &str, uid: u32, inode: u64) {
        let hex = |bytes: &[u8]| -> String {
            bytes.as_chunks::<4>().0.iter().map(|c| format!("{:08X}", u32::from_ne_bytes(*c))).collect()
        };
        let (file, addr, zero) = match ip {
            IpAddr::V4(v4) => ("tcp", hex(&v4.octets()), "00000000"),
            IpAddr::V6(v6) => ("tcp6", hex(&v6.octets()), "00000000000000000000000000000000"),
        };
        let line = format!(
            "   0: {addr}:{port:04X} {zero}:0000 {state} 00000000:00000000 00:00000000 00000000  {uid:>4}        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
        );
        let path = self.root().join("net").join(file);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str(&line);
        std::fs::write(path, text).unwrap();
    }

    pub(crate) fn listen(&self, ip: &str, port: u16, inode: u64) {
        self.row(ip.parse().unwrap(), port, LISTEN, self.euid, inode);
    }

    pub(crate) fn look(&self) -> Look {
        Look { proc_root: self.root().to_owned(), euid: self.euid, owner: |_| Some(ME) }
    }
}

fn found(entries: &[(u16, Reach)]) -> Option<Found> {
    Some(entries.iter().copied().collect())
}

fn agent() -> Root {
    Root { pid: 100, start_ticks: START }
}

#[test]
fn a_kernel_line_reads_as_it_was_written() {
    let fake = FakeProc::new();
    fake.listen("127.0.0.1", 5173, 42);
    fake.listen("::", 8080, 43);
    let v4 = std::fs::read_to_string(fake.root().join("net/tcp")).unwrap();
    let row = v4.lines().find_map(parse_row).unwrap();
    assert_eq!(row, Listening { port: 5173, loopback: true, uid: ME, inode: 42 });
    let v6 = std::fs::read_to_string(fake.root().join("net/tcp6")).unwrap();
    assert_eq!(v6.lines().find_map(parse_row).unwrap().port, 8080);
    assert_eq!(parse_row(v4.lines().next().unwrap()), None, "the header");
    assert_eq!(parse_addr("0100007F\u{e9}"), None);
    assert_eq!(parse_addr("01000"), None);
    assert_eq!(socket_inode(Path::new("socket:[12345]")), Some(12345));
    assert_eq!(socket_inode(Path::new("pipe:[12345]")), None);
    assert_eq!(socket_inode(Path::new("/home/me/socket:[1]")), None);
}

#[cfg(target_endian = "little")]
#[test]
fn rows_copied_from_a_real_kernel() {
    let v4 = "   1: 0100007F:94DD 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 9561390 1 0000000000000000 100 0 0 10 0";
    assert_eq!(parse_row(v4), Some(Listening { port: 0x94DD, loopback: true, uid: 1000, inode: 9561390 }));
    let v6 = "   0: 00000000000000000000000001000000:1B9E 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 16923353 1 0000000000000000 100 0 0 10 0";
    assert_eq!(parse_row(v6), Some(Listening { port: 7070, loopback: true, uid: 0, inode: 16923353 }));
    let mapped = "   0: 0000000000000000FFFF00000100007F:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 7 1 0000000000000000 100 0 0 10 0";
    assert!(parse_row(mapped).unwrap().loopback, "::ffff:127.0.0.1");
    let wild = "   0: 00000000:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 8 1 0000000000000000 100 0 0 10 0";
    assert!(!parse_row(wild).unwrap().loopback);
    let established = wild.replace(" 0A ", " 01 ");
    assert_eq!(parse_row(&established), None, "only listening sockets");
}

#[test]
fn loopback_is_the_pc_and_every_address_is_the_lan() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.process(101, 100, START + 10);
    fake.process(102, 101, START + 20);
    fake.socket(100, 3, 10);
    fake.socket(101, 4, 11);
    fake.socket(102, 5, 12);
    fake.socket(102, 6, 13);
    fake.listen("127.0.0.1", 5173, 10);
    fake.listen("0.0.0.0", 3000, 11);
    fake.listen("::", 8080, 12);
    fake.listen("::1", 8080, 13);
    // The same port on loopback and on every address: the phone can open it.
    assert_eq!(
        scan(&fake.look(), &[agent()]),
        [found(&[(3000, Reach::Lan), (5173, Reach::Pc), (8080, Reach::Lan)])]
    );
    let only_v6_loopback = FakeProc::new();
    only_v6_loopback.process(100, 1, START);
    only_v6_loopback.socket(100, 3, 20);
    only_v6_loopback.listen("::1", 4321, 20);
    assert_eq!(scan(&only_v6_loopback.look(), &[agent()]), [found(&[(4321, Reach::Pc)])]);
}

#[test]
fn only_this_trees_listening_sockets_count() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.process(101, 100, START + 10);
    // Another tree, and a pid that names the agent as its parent but
    // started before it: its parent was an earlier process.
    fake.process(200, 1, START);
    fake.process(300, 100, START - 1);
    fake.socket(101, 3, 10);
    fake.socket(101, 4, 11);
    fake.socket(200, 3, 20);
    fake.socket(300, 3, 30);
    fake.listen("127.0.0.1", 4000, 20);
    fake.listen("127.0.0.1", 4001, 30);
    fake.listen("127.0.0.1", 80, 10);
    // A connection the tree holds, not a listener.
    fake.row("0.0.0.0".parse().unwrap(), 4002, "01", ME, 11);
    // A listener nobody holds.
    fake.listen("0.0.0.0", 4003, 99);
    assert_eq!(scan(&fake.look(), &[agent()]), [found(&[])], "and 80 is under 1024");
}

#[test]
fn another_users_process_and_socket_are_ignored() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.process(101, 100, START + 10);
    fake.process(102, 101, START + 20);
    fake.socket(101, 3, 10);
    fake.socket(102, 3, 11);
    fake.socket(100, 3, 12);
    fake.listen("0.0.0.0", 5000, 10);
    fake.listen("0.0.0.0", 5001, 11);
    fake.row("0.0.0.0".parse().unwrap(), 5002, LISTEN, 0, 12);
    let look = Look { owner: |dir| Some(if dir.ends_with("101") { 0 } else { ME }), ..fake.look() };
    assert_eq!(
        scan(&look, &[agent()]),
        [found(&[])],
        "101 is root's, so its socket and its child's go uncounted; 5002's socket is root's"
    );
    let all_mine = fake.look();
    assert_eq!(
        scan(&all_mine, &[agent()]),
        [found(&[(5000, Reach::Lan), (5001, Reach::Lan)])],
        "5002 still another user's socket"
    );
    let not_ours = Look { owner: |_| Some(0), ..fake.look() };
    assert_eq!(scan(&not_ours, &[agent()]), [None], "the agent itself isn't this user's");
}

#[test]
fn a_reused_pid_counts_for_nothing() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.socket(100, 3, 10);
    fake.listen("0.0.0.0", 5173, 10);
    assert_eq!(scan(&fake.look(), &[agent()]), [found(&[(5173, Reach::Lan)])]);
    // The agent ended and a later process got its pid.
    fake.process(100, 1, START + 900);
    assert_eq!(scan(&fake.look(), &[agent()]), [None]);
    std::fs::remove_dir_all(fake.root().join("100")).unwrap();
    assert_eq!(scan(&fake.look(), &[agent()]), [None], "gone");
    assert_eq!(Root::read(fake.root(), 100), None);
    fake.process(100, 1, START);
    assert_eq!(Root::read(fake.root(), 100), Some(agent()));
}

#[test]
fn several_agents_in_one_pass() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.process(200, 1, START);
    fake.socket(100, 3, 10);
    fake.socket(200, 3, 20);
    fake.listen("127.0.0.1", 5000, 10);
    fake.listen("0.0.0.0", 6000, 20);
    let other = Root { pid: 200, start_ticks: START };
    let gone = Root { pid: 300, start_ticks: START };
    assert_eq!(
        scan(&fake.look(), &[agent(), gone, other]),
        [found(&[(5000, Reach::Pc)]), None, found(&[(6000, Reach::Lan)])]
    );
}

#[test]
fn a_tree_is_cut_at_64_processes() {
    let fake = FakeProc::new();
    // A chain: 100 → 101 → … → 169, each listening on its own port.
    for n in 0..70u32 {
        let pid = 100 + n;
        fake.process(pid, if n == 0 { 1 } else { pid - 1 }, START + u64::from(n));
        fake.socket(pid, 3, u64::from(pid));
        fake.listen("127.0.0.1", 10_000 + u16::try_from(n).unwrap(), u64::from(pid));
    }
    let found = scan(&fake.look(), &[agent()]).pop().unwrap().unwrap();
    assert_eq!(found.len(), MAX_TREE);
    assert_eq!(found.keys().last(), Some(&(10_000 + 63)));
}

#[test]
fn a_net_file_is_read_to_1_mib() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.socket(100, 3, 10);
    let path = fake.root().join("net/tcp");
    let mut text = std::fs::read_to_string(&path).unwrap();
    let filler = "   0: 0100007F:0001 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 1 1 0000000000000000 100 0 0 10 0\n";
    while text.len() < usize::try_from(MAX_NET_FILE).unwrap() {
        text.push_str(filler);
    }
    std::fs::write(&path, text).unwrap();
    fake.listen("0.0.0.0", 5173, 10);
    assert_eq!(scan(&fake.look(), &[agent()]), [found(&[])], "past the first MiB");
    fake.listen("::", 5174, 10);
    assert_eq!(scan(&fake.look(), &[agent()]), [found(&[(5174, Reach::Lan)])], "tcp6 has its own MiB");
}

#[test]
fn a_net_file_that_isnt_regular_is_not_read() {
    let fake = FakeProc::new();
    fake.process(100, 1, START);
    fake.socket(100, 3, 10);
    fake.listen("0.0.0.0", 5173, 10);
    let real = fake.root().join("net/tcp");
    let moved = fake.root().join("tcp-elsewhere");
    std::fs::rename(&real, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &real).unwrap();
    assert_eq!(scan(&fake.look(), &[agent()]), [found(&[])], "a link is not followed");
}

#[test]
fn five_ports_keep_the_four_oldest() {
    let mut found = Found::new();
    for port in [3000, 3001, 3002, 3003, 3004] {
        found.insert(port, Reach::Lan);
    }
    let first = merge(&[], &found, 10);
    assert_eq!(first.iter().map(|p| p.port).collect::<Vec<_>>(), [3000, 3001, 3002, 3003]);
    assert!(first.iter().all(|p| p.since_ms == 10));
    // 3000 goes; a new one arrives; the rest keep when they were first seen.
    found.remove(&3000);
    found.insert(2000, Reach::Pc);
    let later = merge(&first, &found, 20);
    let ports: Vec<(u16, u64)> = later.iter().map(|p| (p.port, p.since_ms)).collect();
    assert_eq!(ports, [(3001, 10), (3002, 10), (3003, 10), (2000, 20)]);
    // A port that moves from loopback to every address keeps its time.
    found.insert(3001, Reach::Pc);
    let moved = merge(&later, &found, 30);
    assert_eq!(moved[0], Port { port: 3001, reach: Reach::Pc, since_ms: 10 });
    assert!(merge(&moved, &Found::new(), 40).is_empty());
}

#[test]
fn looks_are_fast_for_a_minute_after_a_command_then_slow() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut watch = Watch::default();
    let thread = "a".repeat(32);
    watch.command(&thread, t0);
    assert!(watch.due(s(100)).is_empty(), "nothing started");
    watch.started(&thread, 7, agent(), t0);
    assert!(watch.due(s(29)).is_empty());
    assert_eq!(watch.due(s(30)), [(thread.clone(), vec![(Owner::Agent(7), agent())])]);
    assert!(watch.due(s(31)).is_empty());
    watch.command(&thread, s(31));
    assert_eq!(watch.due(s(31)).len(), 1, "at once");
    assert!(watch.due(s(35)).is_empty());
    assert_eq!(watch.due(s(36)).len(), 1);
    assert_eq!(watch.due(s(41)).len(), 1);
    assert_eq!(watch.due(s(90)).len(), 1, "still in the minute");
    assert_eq!(watch.due(s(95)).len(), 1, "the minute is up at 91: the next is 30 s on");
    assert!(watch.due(s(100)).is_empty());
    assert!(watch.due(s(124)).is_empty());
    assert_eq!(watch.due(s(125)).len(), 1);
    assert!(!watch.ended(&thread, 6), "another process");
    assert!(watch.ended(&thread, 7));
    assert!(watch.due(s(1000)).is_empty());
    assert!(!watch.ended(&thread, 7));
}

#[test]
fn a_runs_shell_is_a_second_root_looked_at_fast() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut watch = Watch::default();
    let thread = "a".repeat(32);
    let shell = Root { pid: 200, start_ticks: START };
    watch.started(&thread, 7, agent(), t0);
    watch.run_started(&thread, "r1", shell, s(1));
    let due = watch.due(s(1));
    assert_eq!(due, [(thread.clone(), vec![(Owner::Agent(7), agent()), (Owner::Run("r1".into()), shell)])]);
    assert_eq!(watch.due(s(6)).len(), 1, "fast for a minute");
    // Each root keeps what it found; the thread's ports are both's, the LAN winning.
    let union = watch.found(
        &thread,
        vec![
            (Owner::Agent(7), Some(Found::from([(3000, Reach::Pc), (8080, Reach::Pc)]))),
            (Owner::Run("r1".into()), Some(Found::from([(3000, Reach::Lan), (5173, Reach::Pc)]))),
        ],
    );
    assert_eq!(union, Some(Found::from([(3000, Reach::Lan), (5173, Reach::Pc), (8080, Reach::Pc)])));
    // The agent's process ends: the run's ports stay, and so do the looks.
    assert!(watch.ended(&thread, 7));
    assert_eq!(watch.ports(&thread), Some(Found::from([(3000, Reach::Lan), (5173, Reach::Pc)])));
    assert!(watch.watches(&thread));
    // A look that finds the shell gone drops it; then nothing is left.
    assert_eq!(watch.found(&thread, vec![(Owner::Run("r1".into()), None)]), None);
    assert!(!watch.watches(&thread));
    // A newer agent takes over what the older one found until its own look.
    watch.started(&thread, 8, agent(), s(2));
    watch.found(&thread, vec![(Owner::Agent(8), Some(Found::from([(4000, Reach::Pc)])))]);
    watch.started(&thread, 9, agent(), s(3));
    assert_eq!(watch.ports(&thread), Some(Found::from([(4000, Reach::Pc)])));
    assert!(!watch.ended(&thread, 8) && watch.newer(&thread, 8));
}

#[test]
fn ports_are_never_taken_up_again_from_the_store() {
    let port = Port { port: 5173, reach: Reach::Lan, since_ms: 1 };
    let info = ThreadInfo { ports: vec![port], ..crate::host::threads::test_info(AgentId::Claude) };
    let stored = serde_json::to_value(&info).unwrap();
    assert_eq!(stored["ports"], serde_json::json!([{"port": 5173, "reach": "lan", "since_ms": 1}]));
    let loaded = crate::host::db::LoadedThread {
        info: serde_json::from_value(stored).unwrap(),
        cols: crate::host::db::ThreadCols { next_seq: 1, next_turn: 1, ..Default::default() },
        prior_native_id: None,
        max_turn: 0,
        users: 0,
        plan: None,
    };
    let entry = crate::host::threads::Registry::entry_from(loaded, &[]);
    assert!(entry.info.ports.is_empty(), "its process is gone");
    // A reach a later host writes is left out, not an error.
    let mut later = serde_json::to_value(&info).unwrap();
    later["ports"] = serde_json::json!([{"port": 1, "reach": "tunnel", "since_ms": 1}, port]);
    let read: ThreadInfo = serde_json::from_value(later).unwrap();
    assert_eq!(read.ports, [port]);
}

fn port_states(lines: Vec<String>, thread_id: &str) -> Vec<Vec<Port>> {
    lines
        .iter()
        .filter_map(|line| {
            let ServerLine::Event(line) = ServerLine::parse(line).ok()? else { return None };
            match Event::from_line(&line)? {
                Event::ThreadState(r) if r.thread.id == thread_id => Some(r.thread.ports),
                _ => None,
            }
        })
        .collect()
}

#[tokio::test]
async fn a_threads_ports_ride_its_state_and_go_with_its_process() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let client = host.hub.test_subscriber(crate::host::Caps::default());
    let (thread_id, generation, _cmds) = host.test_thread(AgentId::Claude);
    // The test host's `/proc`, whose folders are this user's.
    let fake = FakeProc::at(&host.config.proc_root, crate::client::euid());
    fake.process(100, 1, START);
    fake.socket(100, 3, 10);
    fake.listen("0.0.0.0", 5173, 10);

    host.ports_started(&thread_id, generation, Some(100));
    assert!(host.lock_ports().watches(&thread_id));
    host.ports_tick().await;
    assert!(port_states(host.hub.test_lines(client), &thread_id).is_empty(), "not due for 30 s");
    host.lock_ports().command(&thread_id, Instant::now());
    host.ports_tick().await;
    let states = port_states(host.hub.test_lines(client), &thread_id);
    let [ports] = states.as_slice() else { panic!("{states:?}") };
    assert_eq!(ports.iter().map(|p| (p.port, p.reach)).collect::<Vec<_>>(), [(5173, Reach::Lan)]);
    assert_eq!(&host.test_state(&thread_id).ports, ports);

    // Nothing changed: no state. The socket closed: the port goes.
    host.ports_found(&thread_id, vec![(Owner::Agent(generation), Some(Found::from([(5173, Reach::Lan)])))]);
    assert!(port_states(host.hub.test_lines(client), &thread_id).is_empty());
    host.ports_found(&thread_id, vec![(Owner::Agent(generation), Some(Found::new()))]);
    assert_eq!(port_states(host.hub.test_lines(client), &thread_id), [Vec::<Port>::new()]);

    // A look from an earlier process changes nothing and stops.
    host.ports_found(
        &thread_id,
        vec![(Owner::Agent(generation - 1), Some(Found::from([(4000, Reach::Pc)])))],
    );
    assert!(host.test_state(&thread_id).ports.is_empty());

    // The process ends: the ports go with it, and so do the looks.
    host.ports_found(&thread_id, vec![(Owner::Agent(generation), Some(Found::from([(8080, Reach::Pc)])))]);
    assert_eq!(port_states(host.hub.test_lines(client), &thread_id).len(), 1);
    host.on_agent_event(&thread_id, generation, crate::host::agents::AgentEvent::Exited { code: Some(0) });
    let states = port_states(host.hub.test_lines(client), &thread_id);
    assert_eq!(states.last(), Some(&Vec::new()), "{states:?}");
    assert!(!host.lock_ports().watches(&thread_id));

    // An idle process the host lets go: its ports go when it ends, or
    // at its next look, whichever is first.
    let (idle, idle_generation, _cmds) = host.test_thread(AgentId::Claude);
    host.ports_started(&idle, idle_generation, Some(100));
    host.ports_found(&idle, vec![(Owner::Agent(idle_generation), Some(Found::from([(3000, Reach::Lan)])))]);
    assert_eq!(port_states(host.hub.test_lines(client), &idle).len(), 1);
    host.test_entry(&idle, |entry| entry.close_session(&mut std::collections::HashMap::new()));
    host.on_agent_event(&idle, idle_generation, crate::host::agents::AgentEvent::Exited { code: Some(0) });
    assert_eq!(port_states(host.hub.test_lines(client), &idle), [Vec::<Port>::new()]);
    assert!(!host.lock_ports().watches(&idle));
    let (idle, idle_generation, _cmds) = host.test_thread(AgentId::Codex);
    host.ports_started(&idle, idle_generation, Some(100));
    host.ports_found(&idle, vec![(Owner::Agent(idle_generation), Some(Found::from([(3000, Reach::Lan)])))]);
    host.test_entry(&idle, |entry| entry.close_session(&mut std::collections::HashMap::new()));
    host.ports_found(&idle, vec![(Owner::Agent(idle_generation), Some(Found::from([(3000, Reach::Lan)])))]);
    assert_eq!(port_states(host.hub.test_lines(client), &idle).last(), Some(&Vec::new()));
    assert!(!host.lock_ports().watches(&idle));
}

#[tokio::test]
async fn a_runs_port_joins_the_threads_outlives_the_agent_and_goes_with_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let host = crate::host::test_host(dir.path(), APPROVAL_LIFETIME_MS);
    let client = host.hub.test_subscriber(crate::host::Caps::default());
    let (thread_id, generation, _cmds) = host.test_thread(AgentId::Claude);
    let fake = FakeProc::at(&host.config.proc_root, crate::client::euid());
    fake.process(100, 1, START);
    fake.socket(100, 3, 10);
    fake.listen("127.0.0.1", 8080, 10);
    // The run's shell, and the dev server it started.
    fake.process(200, 1, START);
    fake.process(201, 200, START + 1);
    fake.socket(201, 4, 20);
    fake.listen("0.0.0.0", 5173, 20);

    host.ports_started(&thread_id, generation, Some(100));
    host.ports_run_started(&thread_id, "0123456789abcdef", 200);
    host.ports_tick().await;
    let states = port_states(host.hub.test_lines(client), &thread_id);
    let ports: Vec<(u16, Reach)> = states.last().unwrap().iter().map(|p| (p.port, p.reach)).collect();
    assert_eq!(ports, [(5173, Reach::Lan), (8080, Reach::Pc)]);

    // The agent's process ends: the run's port stays.
    host.on_agent_event(&thread_id, generation, crate::host::agents::AgentEvent::Exited { code: Some(0) });
    assert_eq!(host.test_state(&thread_id).ports.iter().map(|p| p.port).collect::<Vec<_>>(), [5173]);
    assert!(host.lock_ports().watches(&thread_id));
    // The run ends: the port goes, and so do the looks.
    host.ports_run_ended(&thread_id, "0123456789abcdef");
    assert!(host.test_state(&thread_id).ports.is_empty());
    assert_eq!(port_states(host.hub.test_lines(client), &thread_id).last(), Some(&Vec::new()));
    assert!(!host.lock_ports().watches(&thread_id));
}
