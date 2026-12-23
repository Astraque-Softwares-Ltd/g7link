// SPDX-License-Identifier: MPL-2.0
//! Track G (§U5, §U11.1 G; reconcile §1-§4): restore points, diffs and
//! restores, every case on a throwaway repository this file makes in a
//! temporary folder, with `HOME`, `XDG_CONFIG_HOME` and `GIT_CONFIG_GLOBAL`
//! pointed into it so the user's own git configuration is never read.
#![cfg(feature = "host")]

#[path = "git/capture.rs"]
mod capture;
#[path = "git/restore.rs"]
mod restore;
#[path = "git/turn_changes.rs"]
mod turn_changes;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, Instant};

use g7_agents::api::{CheckpointWhy, FileStatus, MAX_PATCH_FILE, RewindAction, RewindBlock};
use g7_agents::host::git::{
    self, Blocked, Capture, Git, GitError, LeftWhy, PRE_BUDGET, Place, RestorePlan, apply_restore,
    delete_refs, patch, plan_restore, post_ref, pre_ref, thread_ids, turn_refs, turn_stats, undo_ref,
};

const THREAD: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";
const MIB: u64 = 1 << 20;

// ---- The lab: a temporary home, git configuration and repositories ----

/// The path of `git`, or `None` (and a printed reason) when there is none.
/// CI's runners have git: there a missing one fails.
fn real_git() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path).map(|d| d.join("git")).find(|p| p.is_file());
    if found.is_none() {
        assert!(std::env::var("CI").as_deref() != Ok("true"), "git is not on PATH in CI");
        eprintln!("skipped: git is not on PATH");
    }
    found
}

struct Lab {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Vec<(OsString, OsString)>,
    git: Arc<Git>,
    real: PathBuf,
}

impl Lab {
    fn new() -> Option<Lab> {
        let real = real_git()?;
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        for d in ["home", "xdg", "data"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        fs::write(root.join("gitconfig"), "[init]\n\tdefaultBranch = main\n").unwrap();
        let env: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("HOME".into(), root.join("home").into()),
            ("XDG_CONFIG_HOME".into(), root.join("xdg").into()),
            ("GIT_CONFIG_GLOBAL".into(), root.join("gitconfig").into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CEILING_DIRECTORIES".into(), root.clone().into()),
        ];
        let git = Git::with_bin(real.clone(), &env);
        Some(Lab { _dir: dir, root, env, git, real })
    }

    fn checkpoints(&self) -> PathBuf {
        git::checkpoints_dir(&self.root.join("data"))
    }

    fn place(&self, folder: &Path) -> Place {
        self.place_with(self.git.clone(), folder)
    }

    fn place_with(&self, git: Arc<Git>, folder: &Path) -> Place {
        let id = format!("f{}", &fnv(folder.as_os_str().as_bytes())[..12]);
        Place::new(git, &self.checkpoints(), &id, folder).unwrap()
    }

    /// Git as the user would run it, in `cwd`, with the lab's configuration.
    fn try_git(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(&self.real)
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .env("GIT_OPTIONAL_LOCKS", "0")
            .current_dir(cwd)
            .output()
            .unwrap()
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.try_git(cwd, args);
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
    }

    /// A repository with one commit: `tracked.txt`, `sub/s.txt`, and a
    /// `.gitignore` that ignores `build/`.
    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.root.join(name);
        fs::create_dir_all(&repo).unwrap();
        self.git(&repo, &["init", "-q"]);
        self.git(&repo, &["config", "user.name", "Lab"]);
        self.git(&repo, &["config", "user.email", "lab@localhost"]);
        write(&repo, "tracked.txt", "a\n");
        write(&repo, "sub/s.txt", "s\n");
        write(&repo, ".gitignore", "build/\n");
        self.commit(&repo, "one");
        repo
    }

    fn commit(&self, repo: &Path, message: &str) {
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "-q", "--no-verify", "--allow-empty", "-m", message]);
    }

    /// `git ls-tree -r` of a restore point in G7's repository: path → blob id.
    fn tree(&self, place: &Place, rev: &str) -> BTreeMap<String, String> {
        let dir = format!("--git-dir={}", place.repo().display());
        let out = self.try_git(&self.root, &[&dir, "ls-tree", "-r", "-z", "--full-tree", rev]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
            .split(|&b| b == 0)
            .filter(|l| !l.is_empty())
            .map(|line| {
                let line = String::from_utf8_lossy(line);
                let (head, path) = line.split_once('\t').unwrap();
                (path.to_owned(), head.split(' ').nth(2).unwrap().to_owned())
            })
            .collect()
    }

    /// A blob's bytes from G7's repository.
    fn blob(&self, place: &Place, oid: &str) -> Vec<u8> {
        let dir = format!("--git-dir={}", place.repo().display());
        self.try_git(&self.root, &[&dir, "cat-file", "blob", oid]).stdout
    }

    /// The blob id git gives `body`.
    fn hash(&self, body: &str) -> String {
        let out = Command::new(&self.real)
            .args(["hash-object", "--stdin"])
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&self.root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(body.as_bytes())?;
                child.wait_with_output()
            })
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// A file of `len` bytes that takes no space (a hole).
fn sparse(root: &Path, rel: &str, len: u64) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::File::create(path).unwrap().set_len(len).unwrap();
}

fn ready(capture: Capture) -> (String, String, String, Vec<String>) {
    match capture {
        Capture::Ready { oid, tree, head, skipped } => (oid, tree, head, skipped),
        other => panic!("expected a restore point, got {other:?}"),
    }
}

/// Every entry under `dir`: its size, its content's hash (files), its link
/// text (links) and its mtime, except mtimes of objects and packs, which
/// git freshens (see `host/git/run.rs`).
fn listing(dir: &Path) -> BTreeMap<PathBuf, (u64, String, Option<i64>)> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, (u64, String, Option<i64>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path.strip_prefix(root).unwrap().to_owned();
            let freshened = rel.starts_with("objects")
                && !rel.starts_with("objects/info")
                && meta.is_file()
                && (rel.components().count() == 3 || rel.starts_with("objects/pack"));
            let mtime = if freshened || meta.is_dir() {
                None
            } else {
                use std::os::unix::fs::MetadataExt;
                Some(meta.mtime() * 1_000_000_000 + meta.mtime_nsec())
            };
            let content = if meta.is_file() {
                fnv(&fs::read(&path).unwrap())
            } else if meta.is_symlink() {
                fs::read_link(&path).unwrap().display().to_string()
            } else {
                String::new()
            };
            out.insert(rel, (meta.len(), content, mtime));
            if meta.is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn fnv(bytes: &[u8]) -> String {
    let h = bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{h:016x}")
}

/// What the user's repository looks like from the outside.
fn user_state(lab: &Lab, repo: &Path) -> (Vec<u8>, String, String, String, String) {
    (
        fs::read(repo.join(".git/index")).unwrap_or_default(),
        lab.try_git(repo, &["rev-parse", "-q", "--verify", "HEAD"]).stdout.escape_ascii().to_string(),
        lab.try_git(repo, &["symbolic-ref", "-q", "HEAD"]).stdout.escape_ascii().to_string(),
        lab.git(repo, &["stash", "list"]),
        lab.git(repo, &["status", "--porcelain=v2", "--branch", "--untracked-files=all"]),
    )
}
