// SPDX-License-Identifier: MPL-2.0
//! Track G (phase 4 §SC3, §SC11.1 G): source control's git side, every case on a throwaway
//! repository this file makes in a temporary folder, with `HOME`, `XDG_CONFIG_HOME` and
//! `GIT_CONFIG_GLOBAL` pointed into it and `GIT_CONFIG_NOSYSTEM=1`, a bare repository beside it as
//! the remote, and hooks the test writes. The user's own configuration and repositories are never
//! read.
#![cfg(feature = "host")]

#[path = "scm/branches.rs"]
mod branches;
#[path = "scm/commit.rs"]
mod commit;
#[path = "scm/remotes.rs"]
mod remotes;
#[path = "scm/status.rs"]
mod status;

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::Duration;

use g7_agents::host::git::{self, Capture, Git, Place};
use g7_agents::host::scm::{
    Change, Doing, GitStatus, Lines, MAX_JOB_BYTES, MAX_JOB_LINES, NoRepo, Picks, Reason, RepoState, Scm,
    ScmError, Spot, Staged, Stop, SwitchTo,
};

// ---- The lab ----

/// The path of `git`, or `None` (and a printed reason) when there is none. CI's runners have git:
/// there a missing one fails.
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
    scm: Scm,
    real: PathBuf,
}

const GLOBAL: &str =
    "[init]\n\tdefaultBranch = main\n[user]\n\tuseConfigOnly = true\n[advice]\n\tdetachedHead = false\n";

impl Lab {
    fn new() -> Option<Lab> {
        Lab::with_env(&[])
    }

    fn with_env(extra: &[(&str, &str)]) -> Option<Lab> {
        let real = real_git()?;
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        for d in ["home", "xdg", "data"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        fs::write(root.join("gitconfig"), GLOBAL).unwrap();
        let mut env: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("HOME".into(), root.join("home").into()),
            ("XDG_CONFIG_HOME".into(), root.join("xdg").into()),
            ("GIT_CONFIG_GLOBAL".into(), root.join("gitconfig").into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CEILING_DIRECTORIES".into(), root.clone().into()),
        ];
        env.extend(extra.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
        let git = Git::with_bin(real.clone(), &env);
        let scm = Scm::new(git.clone(), &env);
        Some(Lab { _dir: dir, root, env, git, scm, real })
    }

    /// The same lab's git and configuration with another binary in front (a shim).
    fn scm_with(&self, bin: PathBuf) -> Scm {
        Scm::new(Git::with_bin(bin, &self.env), &self.env)
    }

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

    /// A repository with an identity and one commit: `tracked.txt` and `sub/s.txt`.
    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.bare_repo(name);
        self.git(&repo, &["config", "user.name", "Lab"]);
        self.git(&repo, &["config", "user.email", "lab@localhost"]);
        write(&repo, "tracked.txt", "a\n");
        write(&repo, "sub/s.txt", "s\n");
        self.commit(&repo, "one");
        repo
    }

    /// A repository with no identity and no commit.
    fn bare_repo(&self, name: &str) -> PathBuf {
        let repo = self.root.join(name);
        fs::create_dir_all(&repo).unwrap();
        self.git(&repo, &["init", "-q"]);
        repo
    }

    /// A bare repository to push to.
    fn remote(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        self.git(&self.root, &["init", "-q", "--bare", path.to_str().unwrap()]);
        path
    }

    fn commit(&self, repo: &Path, message: &str) {
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "-q", "--no-verify", "--allow-empty", "-m", message]);
    }

    fn head(&self, repo: &Path) -> String {
        String::from_utf8_lossy(&self.try_git(repo, &["rev-parse", "-q", "--verify", "HEAD"]).stdout)
            .trim()
            .to_owned()
    }

    fn staged(&self, repo: &Path) -> String {
        self.git(repo, &["diff", "--cached", "--name-only"])
    }

    async fn spot(&self, folder: &Path) -> Spot {
        self.scm.spot(folder).await.unwrap()
    }

    async fn status(&self, folder: &Path) -> (Spot, GitStatus) {
        let spot = self.spot(folder).await;
        let status = self.scm.status(&spot).await.unwrap();
        (spot, status)
    }
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn hook(repo: &Path, name: &str, body: &str) {
    script(&repo.join(".git/hooks").join(name), body);
}

fn paths(list: &[&str]) -> Picks {
    Picks::Paths(list.iter().map(|s| (*s).to_owned()).collect())
}

fn reason<T: std::fmt::Debug>(result: Result<T, ScmError>) -> Reason {
    result.expect_err("expected a refusal").reason
}

fn files(status: &GitStatus) -> Vec<(String, Change)> {
    status.files.iter().map(|f| (f.path.clone(), f.status)).collect()
}

/// A git that records each call's arguments (one line each) before running the real one.
fn recording_git(lab: &Lab) -> (PathBuf, PathBuf) {
    let log = lab.root.join("calls.log");
    let bin = lab.root.join("bin/git");
    script(
        &bin,
        &format!(
            "printf '%s ' \"$@\" >> '{}'\necho >> '{}'\nexec '{}' \"$@\"",
            log.display(),
            log.display(),
            lab.real.display()
        ),
    );
    (bin, log)
}

fn calls(log: &Path) -> Vec<String> {
    fs::read_to_string(log).unwrap_or_default().lines().map(str::to_owned).collect()
}

// ---- The quote chip's text form (§SC9.1): the fixtures Q and P implement against ----

/// The one text form of a quote chip: a line `path:first–last`, then the lines in a fence one
/// backtick longer than the longest run inside them (at least three), the text ending in a newline
/// before the closing fence.
fn quote_text(path: &str, first: u64, last: u64, text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    let body = if text.ends_with('\n') { text.to_owned() } else { format!("{text}\n") };
    format!("{path}:{first}\u{2013}{last}\n{fence}\n{body}{fence}")
}

#[test]
fn the_six_quote_fixtures_follow_one_text_form() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scm/quote");
    let mut seen = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let fixture: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let quote = &fixture["quote"];
        let text = quote["text"].as_str().unwrap();
        assert!(text.chars().count() <= 2000 && quote["path"].as_str().unwrap().len() <= 512);
        let want = fixture["text"].as_str().unwrap();
        let got = quote_text(
            quote["path"].as_str().unwrap(),
            quote["first"].as_u64().unwrap(),
            quote["last"].as_u64().unwrap(),
            text,
        );
        assert_eq!(got, want, "{}", path.display());
        seen += 1;
    }
    assert_eq!(seen, 6);
}
