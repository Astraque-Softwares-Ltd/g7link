// SPDX-License-Identifier: GPL-3.0-or-later
//! Installing the update found: the download and its check, and the installer for each
//! kind of install.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{UPDATED_ARG, Update, available};
use crate::{i18n::tr, sys::http};

const MAX_INSTALLER: u64 = 400 * 1024 * 1024;

/// The SHA-256 a sums file lists for `name` (`<hex>  <name>` lines).
pub(super) fn listed_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/// Installs the update found: downloads it (reporting `progress(done,
/// total)`), then installs it, asking for administrator rights when the
/// install needs them. Blocking. Returns what went wrong, in words for the
/// user. On success the app is about to quit for the new version.
pub fn install(progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let update = available().ok_or("There's no update to install.")?;
    let staged = stage(&update, progress).map_err(|e| {
        tracing::warn!(error = %e, "update download failed");
        e.for_user()
    })?;
    install_with_prompt(&update, &staged)
}

/// Why a download didn't produce a checked installer.
#[derive(Debug)]
pub enum StageError {
    Network(String),
    Damaged,
    Disk(String),
}

impl StageError {
    fn for_user(&self) -> String {
        match self {
            StageError::Network(_) => {
                tr!(
                    "Updater",
                    "The update couldn't be downloaded. Check your internet connection and try again."
                )
            }
            StageError::Damaged => {
                tr!("Updater", "The download was damaged, so it wasn't installed. Try again.")
            }
            StageError::Disk(_) => {
                tr!("Updater", "The update couldn't be saved. Check that there's free space and try again.")
            }
        }
    }
}

impl std::fmt::Display for StageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StageError::Network(e) => write!(f, "network: {e}"),
            StageError::Damaged => f.write_str("checksum mismatch"),
            StageError::Disk(e) => write!(f, "disk: {e}"),
        }
    }
}

#[allow(unsafe_code)]
fn current_euid() -> u32 {
    // SAFETY: geteuid takes no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

pub(super) fn staging_dir() -> PathBuf {
    if let Some(base) = dirs::cache_dir().filter(|p| p.is_absolute()) {
        base.join("g7link").join("updates")
    } else {
        let uid = current_euid();
        std::env::temp_dir().join(format!("g7link-{uid}")).join("updates")
    }
}

/// The build's SHA-256 for its installer: from its feed, or its release's sums.
fn expected_hash(update: &Update) -> Result<String, StageError> {
    if let Some(hash) = &update.sha256 {
        return Ok(hash.clone());
    }
    let sums_url = update.sums_url.as_deref().ok_or(StageError::Damaged)?;
    let sums = http::get_retrying(sums_url, 64 * 1024).map_err(StageError::Network)?;
    listed_hash(&String::from_utf8_lossy(&sums), &update.installer_name).ok_or(StageError::Damaged)
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads the installer into the staging folder (continuing a download
/// cut short before), checks it, and returns its path. Reuses one already
/// downloaded and checked.
pub fn stage(update: &Update, progress: impl FnMut(u64, u64)) -> Result<PathBuf, StageError> {
    let expected = expected_hash(update)?;
    let dir = staging_dir();
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|e| StageError::Disk(e.to_string()))?;
        let meta = std::fs::symlink_metadata(&dir).map_err(|e| StageError::Disk(e.to_string()))?;
        let euid = current_euid();
        if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != euid {
            return Err(StageError::Disk("untrusted staging directory".into()));
        }
    }
    let path = dir.join(&update.installer_name);
    let part = dir.join(format!("{}.part", update.installer_name));
    // Older versions' files.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p != path && p != part {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    if sha256_file(&path).is_ok_and(|h| h == expected) {
        return Ok(path);
    }
    let _ = std::fs::remove_file(&path);
    http::download(&update.installer_url, &part, MAX_INSTALLER, progress).map_err(StageError::Network)?;
    match sha256_file(&part) {
        Ok(actual) if actual == expected => {}
        Ok(_) => {
            let _ = std::fs::remove_file(&part);
            return Err(StageError::Damaged);
        }
        Err(e) => return Err(StageError::Disk(e.to_string())),
    }
    std::fs::rename(&part, &path).map_err(|e| StageError::Disk(e.to_string()))?;
    Ok(path)
}

/// Opens `exe` again in a moment, once this copy has quit: shown, or in the
/// tray unless `shown`. Refuses paths and versions that look unusual.
pub(super) fn spawn_relauncher(exe: &Path, version: &str, shown: bool) -> Result<(), String> {
    let exe =
        exe.to_str().filter(|e| !e.contains('\'') && !e.contains('\n')).ok_or("unusual install path")?;
    if !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) {
        return Err("unusual version".into());
    }
    let mut cmd = std::process::Command::new("sh");
    cmd.arg("-c").arg("sleep 2 && exec \"$@\"").arg("sh").arg(exe);
    if !shown {
        cmd.arg("--minimized");
    }
    cmd.arg(UPDATED_ARG);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("relauncher: {e}"))
}

/// Root-executed shell script that copies a user-staged `.deb` into a
/// root-owned `0700` directory (`/var/cache/g7link-update`), verifies its
/// SHA-256 digest as root on the root-owned copy, and only then runs
/// `dpkg -i`. Prevents TOCTOU replacement in the user-writable cache directory.
pub(super) const PRIVILEGED_DEB_INSTALL_SCRIPT: &str = "\
dir=\"/var/cache/g7link-update\"\n\
rm -rf -- \"$dir\"\n\
install -d -m 0700 -o 0 -g 0 \"$dir\"\n\
trap 'rm -rf -- \"$dir\"' EXIT\n\
dst=\"$dir/g7link-update.deb\"\n\
install -m 0600 -o 0 -g 0 \"$1\" \"$dst\"\n\
printf '%s  %s\\n' \"$2\" \"$dst\" | sha256sum -c --status -\n\
apt-get install -y -- \"$dst\" || dpkg -i -- \"$dst\"\n";

/// The `.rpm` counterpart of [`PRIVILEGED_DEB_INSTALL_SCRIPT`]. Release RPMs
/// aren't GPG-signed; their SHA-256 is checked instead.
pub(super) const PRIVILEGED_RPM_INSTALL_SCRIPT: &str = "\
dir=\"/var/cache/g7link-update\"\n\
rm -rf -- \"$dir\"\n\
install -d -m 0700 -o 0 -g 0 \"$dir\"\n\
trap 'rm -rf -- \"$dir\"' EXIT\n\
dst=\"$dir/g7link-update.rpm\"\n\
install -m 0600 -o 0 -g 0 \"$1\" \"$dst\"\n\
printf '%s  %s\\n' \"$2\" \"$dst\" | sha256sum -c --status -\n\
set -- \"$dst\"\n\
if command -v dnf >/dev/null 2>&1; then dnf install -y --nogpgcheck -- \"$1\"; \
elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive --no-gpg-checks install -- \"$1\"; \
else rpm -U --replacepkgs -- \"$1\"; fi\n";

const PRIVILEGED_TAR_INSTALL_SCRIPT: &str = "\
dir=\"/var/cache/g7link-update\"\n\
rm -rf -- \"$dir\"\n\
install -d -m 0700 -o 0 -g 0 \"$dir\"\n\
trap 'rm -rf -- \"$dir\"' EXIT\n\
dst=\"$dir/g7link-update.tar.gz\"\n\
install -m 0600 -o 0 -g 0 \"$1\" \"$dst\"\n\
printf '%s  %s\\n' \"$2\" \"$dst\" | sha256sum -c --status -\n\
tar -C \"$dir\" -xzf \"$dst\"\n\
set -- \"$dir\"/G7Link-*/install.sh\n\
[ -x \"$1\" ] && \"$1\"\n";

/// Starts the new version once this one has quit. If that can't be arranged
/// the app stays open (it would otherwise just disappear) and says the update
/// is in place.
fn relaunch_after_install(exe: &Path, version: &str) -> Result<(), String> {
    spawn_relauncher(exe, version, true).map_err(|e| {
        tracing::warn!(error = e, "installed, but can't start the new version");
        tr!("Updater", "The update is installed. Restart G7 Link to use it.")
    })
}

fn install_with_prompt(update: &Update, staged: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let failed = |e: String| {
        tracing::warn!(error = e, "update failed");
        tr!("Updater", "The update couldn't be started. Try again.")
    };
    let expected = expected_hash(update).map_err(|e| e.for_user())?;
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StageError::Damaged.for_user());
    }
    if sha256_file(staged).map_err(|e| failed(e.to_string()))? != expected {
        let _ = std::fs::remove_file(staged);
        return Err(StageError::Damaged.for_user());
    }

    let staged_name = staged.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if let Some(appimage_os) = std::env::var_os("APPIMAGE")
        && staged_name.ends_with(".AppImage")
    {
        let appimage_path = PathBuf::from(appimage_os);
        let new_path = appimage_path.with_extension("AppImage.new");
        std::fs::copy(staged, &new_path).map_err(|e| failed(e.to_string()))?;
        std::fs::set_permissions(&new_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| failed(e.to_string()))?;
        std::fs::rename(&new_path, &appimage_path).map_err(|e| failed(e.to_string()))?;
        spawn_relauncher(&appimage_path, &update.version, true)?;
        crate::bridge::app::request_quit();
        return Ok(());
    }

    if staged_name.ends_with(".deb") {
        let staged_str = staged.to_string_lossy();
        let code = crate::sys::elevated::run_elevated(
            Path::new("sh"),
            &["-e", "-c", PRIVILEGED_DEB_INSTALL_SCRIPT, "sh", &staged_str, &expected],
        )
        .map_err(failed)?;
        if code != 0 {
            return Err(failed(format!("privileged .deb install exited with status {code}")));
        }
        if let Ok(exe) = std::env::current_exe() {
            relaunch_after_install(&exe, &update.version)?;
        }
        crate::bridge::app::request_quit();
        return Ok(());
    }

    if staged_name.ends_with(".rpm") {
        let staged_str = staged.to_string_lossy();
        let code = crate::sys::elevated::run_elevated(
            Path::new("sh"),
            &["-e", "-c", PRIVILEGED_RPM_INSTALL_SCRIPT, "sh", &staged_str, &expected],
        )
        .map_err(failed)?;
        if code != 0 {
            return Err(failed(format!("privileged .rpm install exited with status {code}")));
        }
        if let Ok(exe) = std::env::current_exe() {
            relaunch_after_install(&exe, &update.version)?;
        }
        crate::bridge::app::request_quit();
        return Ok(());
    }

    if staged_name.ends_with(".tar.gz") {
        let exe = std::env::current_exe().ok();
        let resolved_exe = exe.as_ref().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()));
        let needs_root =
            resolved_exe.as_ref().is_some_and(|p| p.starts_with("/opt/") || p.starts_with("/usr/"));

        if needs_root {
            let staged_str = staged.to_string_lossy();
            let code = crate::sys::elevated::run_elevated(
                Path::new("sh"),
                &["-e", "-c", PRIVILEGED_TAR_INSTALL_SCRIPT, "sh", &staged_str, &expected],
            )
            .map_err(failed)?;
            if code != 0 {
                return Err(failed(format!("privileged .tar.gz install exited with status {code}")));
            }
        } else {
            let extract_dir = staging_dir().join(format!("extract-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&extract_dir);
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&extract_dir)
                .map_err(|e| failed(e.to_string()))?;
            let status = std::process::Command::new("sh")
                .args([
                    "-e",
                    "-c",
                    "tar -C \"$2\" -xzf \"$1\" && set -- \"$2\"/G7Link-*/install.sh && [ -x \"$1\" ] && \"$1\"",
                    "sh",
                ])
                .arg(staged)
                .arg(&extract_dir)
                .stdin(std::process::Stdio::null())
                .status()
                .map_err(|e| failed(e.to_string()))?;
            let _ = std::fs::remove_dir_all(&extract_dir);
            if !status.success() {
                return Err(failed(format!("user .tar.gz install exited with status {status}")));
            }
        }
        if let Some(exe) = exe {
            relaunch_after_install(&exe, &update.version)?;
        }
        crate::bridge::app::request_quit();
        return Ok(());
    }

    if crate::sys::shell::open_url(&update.notes_url).is_err() {
        return Err(tr!("Updater", "The update couldn't be started. Try again."));
    }
    Ok(())
}
