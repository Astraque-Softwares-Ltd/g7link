// SPDX-License-Identifier: MPL-2.0
//! Track G (phase 4 §SC4, §SC11.1 G): pull requests through `gh`, with a fake `gh` (a shell script
//! this file writes) first on a `PATH` that holds nothing else but a few shell tools, so the real
//! `gh` can never run and nothing reaches the network. The fake records each call's argv, its
//! environment, its stdin and where it ran, and prints a hand-written fixture with fictional values.
//! Phase 6 (§X6.1, §X12 G): a pull request's detail and diff, and `split_diff`'s fixtures.
#![cfg(feature = "host")]

#[path = "gh/acting.rs"]
mod acting;
#[path = "gh/branch.rs"]
mod branch;
#[path = "gh/detail.rs"]
mod detail;

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use g7_agents::api::{PrDetail, is_stripped_char};
use g7_agents::host::git::Git;
use g7_agents::host::scm::{
    CheckState, GhUse, GitStatus, Lines, Mergeable, Method, NewPr, PrState, Reason, ReviewState, Scm, Show,
    Spot, split_diff,
};

const FAKE_GH: &str = r#"#!/bin/sh
d="$FAKE_GH_DIR"
case "$1" in
  --version) key=version ;;
  auth) key=auth ;;
  pr) case "$2" in
        list) case " $* " in *" --head "*) key=pr-head ;; *) key=pr-open ;; esac ;;
        *) key="pr-$2" ;;
      esac ;;
  search) case " $* " in *review-requested*) key=search-review ;; *) key=search-mine ;; esac ;;
  repo) key=repo ;;
  *) key=other ;;
esac
n=$(cat "$d/n" 2>/dev/null || echo 0); n=$((n+1)); echo "$n" > "$d/n"
c=$(cat "$d/count-$key" 2>/dev/null || echo 0); c=$((c+1)); echo "$c" > "$d/count-$key"
printf '%s\0' "$@" > "$d/argv-$n"
env > "$d/env-$n"
pwd > "$d/cwd-$n"
cat > "$d/stdin-$n"
a="$d/answers/$key"
if [ -e "$a.$c.out" ] || [ -e "$a.$c.code" ]; then a="$a.$c"; fi
if [ -f "$a.sleep" ]; then sleep "$(cat "$a.sleep")"; fi
if [ -f "$a.err" ]; then cat "$a.err" >&2; fi
if [ -f "$a.out" ]; then cat "$a.out"; fi
code=0
if [ -f "$a.code" ]; then code=$(cat "$a.code"); fi
exit "$code"
"#;

const PR_FIELDS: &str = "number,title,state,isDraft,url,reviewDecision,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,updatedAt,statusCheckRollup";
const SEARCH_FIELDS: &str = "number,title,repository,state,isDraft,updatedAt,url";
const LIST_FIELDS: &str = "number,title,state,isDraft,updatedAt,url,headRefName,statusCheckRollup";
const REPO_FIELDS: &str =
    "nameWithOwner,mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed,defaultBranchRef";
const DETAIL_FIELDS: &str = "number,title,state,isDraft,url,reviewDecision,mergeable,mergeStateStatus,baseRefName,headRefName,headRefOid,updatedAt,statusCheckRollup,author,body,additions,deletions,changedFiles,files,comments,reviews";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_HEAD: &str = "ffffffffffffffffffffffffffffffffffffffff";
const TOKEN_VARIABLES: [&str; 4] =
    ["GH_TOKEN=", "GITHUB_TOKEN=", "GH_ENTERPRISE_TOKEN=", "GITHUB_ENTERPRISE_TOKEN="];

fn real_git() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path).map(|d| d.join("git")).find(|p| p.is_file());
    if found.is_none() {
        assert!(std::env::var("CI").as_deref() != Ok("true"), "git is not on PATH in CI");
        eprintln!("skipped: git is not on PATH");
    }
    found
}

fn fixture(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scm/gh").join(name))
        .unwrap()
}

fn diff_fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scm/prdiff").join(name)).unwrap()
}

struct Fake {
    _dir: tempfile::TempDir,
    root: PathBuf,
    calls: PathBuf,
    scm: Scm,
    spot: Spot,
    real: PathBuf,
    env: Vec<(OsString, OsString)>,
}

impl Fake {
    /// A repository whose `origin` is on github.com (fictional; never contacted), its branch
    /// pushed as far as git knows, and `gh` faked. `with_gh: false`: no `gh` on `PATH` at all.
    async fn new(with_gh: bool, extra: &[(&str, &str)]) -> Option<Fake> {
        let real = real_git()?;
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let (bin, tools, calls) = (root.join("bin"), root.join("tools"), root.join("calls"));
        for d in [&bin, &tools, &calls, &calls.join("answers"), &root.join("home"), &root.join("xdg")] {
            fs::create_dir_all(d).unwrap();
        }
        let system = std::env::var_os("PATH").unwrap_or_default();
        for tool in ["cat", "env", "sleep"] {
            let found = std::env::split_paths(&system).map(|d| d.join(tool)).find(|p| p.is_file()).unwrap();
            std::os::unix::fs::symlink(found, tools.join(tool)).unwrap();
        }
        if with_gh {
            fs::write(bin.join("gh"), FAKE_GH).unwrap();
            fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(root.join("gitconfig"), "[init]\n\tdefaultBranch = main\n").unwrap();
        let path = std::env::join_paths([&bin, &tools]).unwrap();
        let mut env: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), path),
            ("HOME".into(), root.join("home").into()),
            ("XDG_CONFIG_HOME".into(), root.join("xdg").into()),
            ("GIT_CONFIG_GLOBAL".into(), root.join("gitconfig").into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CEILING_DIRECTORIES".into(), root.clone().into()),
            ("FAKE_GH_DIR".into(), calls.clone().into()),
        ];
        env.extend(extra.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
        let fake_root = root.clone();
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new(&real)
                .args(args)
                .env_clear()
                .envs(env.iter().map(|(k, v)| (k, v)))
                .current_dir(&repo)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&[
            "-c",
            "user.name=Lab",
            "-c",
            "user.email=lab@localhost",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "one",
        ]);
        git(&["remote", "add", "origin", "https://github.com/fictional/repo.git"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);
        let scm = Scm::new(Git::with_bin(real.clone(), &env), &env);
        let spot = scm.spot(&repo).await.unwrap();
        Some(Fake { _dir: dir, root: fake_root, calls, scm, spot, real, env })
    }

    fn answer(&self, key: &str, out: &str, code: i32) {
        let a = self.calls.join("answers").join(key);
        fs::write(a.with_extension("out"), out).unwrap();
        fs::write(a.with_extension("code"), code.to_string()).unwrap();
    }

    /// The answer to the `n`th call of `key` only.
    fn answer_nth(&self, key: &str, n: u32, out: &str, code: i32) {
        let a = self.calls.join("answers").join(format!("{key}.{n}"));
        fs::write(format!("{}.out", a.display()), out).unwrap();
        fs::write(format!("{}.code", a.display()), code.to_string()).unwrap();
    }

    fn answer_err(&self, key: &str, err: &str) {
        fs::write(self.calls.join("answers").join(key).with_extension("err"), err).unwrap();
    }

    fn answer_sleep(&self, key: &str, secs: u32) {
        fs::write(self.calls.join("answers").join(key).with_extension("sleep"), secs.to_string()).unwrap();
    }

    fn signed_in(&self) {
        self.answer(
            "version",
            "gh version 2.102.0 (2026-09-30)\nhttps://github.com/cli/cli/releases/tag/v2.102.0\n",
            0,
        );
        self.answer("auth", &fixture("auth-signed-in.json"), 0);
    }

    fn count(&self) -> usize {
        fs::read_to_string(self.calls.join("n")).map_or(0, |n| n.trim().parse().unwrap())
    }

    fn argv(&self, n: usize) -> Vec<String> {
        let raw = fs::read(self.calls.join(format!("argv-{n}"))).unwrap();
        raw.split(|&b| b == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect()
    }

    fn all_argv(&self) -> Vec<Vec<String>> {
        (1..=self.count()).map(|n| self.argv(n)).collect()
    }

    fn env_of(&self, n: usize) -> Vec<String> {
        fs::read_to_string(self.calls.join(format!("env-{n}"))).unwrap().lines().map(str::to_owned).collect()
    }

    fn stdin_of(&self, n: usize) -> Vec<u8> {
        fs::read(self.calls.join(format!("stdin-{n}"))).unwrap()
    }

    fn cwd_of(&self, n: usize) -> PathBuf {
        PathBuf::from(fs::read_to_string(self.calls.join(format!("cwd-{n}"))).unwrap().trim_end())
    }

    /// The calls whose argv starts `first second`.
    fn calls_of(&self, first: &str, second: &str) -> Vec<usize> {
        (1..=self.count()).filter(|&n| is(&self.argv(n), first, second)).collect()
    }

    /// The answer to `key` from a file this test wrote (for answers too large to inline).
    fn answer_file(&self, key: &str, bytes: &[u8], code: i32) {
        let a = self.calls.join("answers").join(key);
        fs::write(a.with_extension("out"), bytes).unwrap();
        fs::write(a.with_extension("code"), code.to_string()).unwrap();
    }

    async fn detail(&self, refresh: bool) -> Result<PrDetail, Reason> {
        self.scm.pr_detail(self.spot.folder(), "fictional/repo", 212, refresh).await.map_err(|e| e.reason)
    }

    async fn status(&self) -> GitStatus {
        self.scm.status(&self.spot).await.unwrap()
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new(&self.real)
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .current_dir(self.spot.folder())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}

fn is(argv: &[String], first: &str, second: &str) -> bool {
    argv.len() >= 2 && argv[0] == first && argv[1] == second
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Debug log lines written while `f` runs.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
