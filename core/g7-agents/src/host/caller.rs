// SPDX-License-Identifier: MPL-2.0
//! Who is at the other end of a connection. Every program here runs as the
//! same user, the ones an agent starts too, and those must not say they are
//! G7 Link and answer the agent's own requests.
//!
//! This stops what an agent simply runs, and anything in an agent's sandbox.
//! A program outside a sandbox that cuts itself loose from the agent can do
//! whatever the user can, with or without this socket.

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use super::ports;

/// Parents looked at, at most: more is nobody's desktop.
const MAX_PARENTS: usize = 64;
const MAX_STATUS: u64 = 8 * 1024;

/// The agents that run now, by pid.
static AGENTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn agents() -> MutexGuard<'static, Vec<u32>> {
    AGENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An agent's process, known here until this is dropped.
#[derive(Debug)]
pub struct Agent(Option<u32>);

impl Agent {
    pub fn started(pid: Option<u32>) -> Self {
        agents().extend(pid);
        Self(pid)
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let mut agents = agents();
        if let Some(at) = agents.iter().position(|pid| Some(*pid) == self.0) {
            agents.swap_remove(at);
        }
    }
}

/// Whether an agent started the process, or it runs in a sandbox this host
/// isn't in.
pub fn is_an_agents(pid: Option<i32>) -> bool {
    // The kernel says 0 for a process this host can't see: none it started.
    let Some(pid) = pid.and_then(|pid| u32::try_from(pid).ok()).filter(|pid| *pid != 0) else {
        return false;
    };
    let proc_root = Path::new("/proc");
    let agents = agents().clone();
    descends(proc_root, pid, &agents) || sandboxed(proc_root, pid)
}

fn descends(proc_root: &Path, pid: u32, agents: &[u32]) -> bool {
    if agents.is_empty() {
        return false;
    }
    let mut at = pid;
    let mut again = true;
    for _ in 0..MAX_PARENTS {
        if agents.contains(&at) {
            return true;
        }
        match ports::read_stat(&proc_root.join(at.to_string())) {
            Some(stat) if stat.ppid > 1 => at = stat.ppid,
            Some(_) => return false,
            // It ended already, so nothing says whose it was.
            None if at == pid => return true,
            // A parent that just ended: the process has another by now.
            None if again => (at, again) = (pid, false),
            // Another user's, which `/proc` may hide: no agent.
            None => return false,
        }
    }
    true
}

/// Codex's and Claude's sandboxes set `NoNewPrivs`, which every child keeps and
/// none can clear. Nothing sets it for G7 Link or the launcher.
fn sandboxed(proc_root: &Path, pid: u32) -> bool {
    let no_new_privs = |pid: &str| {
        let status = ports::read_head(&proc_root.join(pid).join("status"), MAX_STATUS)?;
        let status = String::from_utf8_lossy(&status);
        status.lines().find_map(|line| line.strip_prefix("NoNewPrivs:")).map(|set| set.trim() == "1")
    };
    no_new_privs(&pid.to_string()) == Some(true) && no_new_privs("self") == Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(proc_root: &Path, pid: &str, ppid: u32, no_new_privs: u8) {
        let dir = proc_root.join(pid);
        std::fs::create_dir_all(&dir).unwrap();
        let rest = "0 ".repeat(17);
        std::fs::write(dir.join("stat"), format!("{pid} (a) b) S {ppid} 1 1 0 -1 {rest}")).unwrap();
        std::fs::write(dir.join("status"), format!("Name:\ta\nNoNewPrivs:\t{no_new_privs}\nSeccomp:\t0\n"))
            .unwrap();
    }

    #[test]
    fn what_an_agent_starts_is_the_agents_however_deep() {
        let proc_root = tempfile::tempdir().unwrap();
        let proc_root = proc_root.path();
        // The host is 10, its agent 20, whose shell runs a script; G7 Link,
        // opened by the host, is 30.
        for (pid, ppid) in [("10", 1), ("20", 10), ("21", 20), ("22", 21), ("30", 10), ("40", 1)] {
            process(proc_root, pid, ppid, 0);
        }
        for (pid, theirs) in [(20, true), (21, true), (22, true), (10, false), (30, false), (40, false)] {
            assert_eq!(descends(proc_root, pid, &[20]), theirs, "{pid}");
        }
        assert!(!descends(proc_root, 22, &[]), "no agent runs");
        assert!(descends(proc_root, 99, &[20]), "one that ended before it was looked at");
        // A parent of another user's, hidden.
        process(proc_root, "50", 49, 0);
        assert!(!descends(proc_root, 50, &[20]));
    }

    #[test]
    fn a_long_line_of_parents_doesnt_hide_the_agent() {
        let proc_root = tempfile::tempdir().unwrap();
        for pid in 100..200u32 {
            process(proc_root.path(), &pid.to_string(), pid - 1, 0);
        }
        assert!(descends(proc_root.path(), 199, &[100]));
    }

    #[test]
    fn a_sandbox_shows_unless_the_host_is_in_one_too() {
        let proc_root = tempfile::tempdir().unwrap();
        let proc_root = proc_root.path();
        process(proc_root, "20", 1, 1);
        process(proc_root, "30", 1, 0);
        process(proc_root, "self", 1, 0);
        assert!(sandboxed(proc_root, 20) && !sandboxed(proc_root, 30));
        process(proc_root, "self", 1, 1);
        assert!(!sandboxed(proc_root, 20));
    }

    #[test]
    fn an_agent_is_known_while_it_runs() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = i32::try_from(child.id()).ok();
        let agent = Agent::started(Some(child.id()));
        assert!(is_an_agents(pid));
        drop(agent);
        assert!(!agents().contains(&child.id()));
        assert!(!is_an_agents(Some(0)) && !is_an_agents(None));
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
