// SPDX-License-Identifier: GPL-3.0-or-later
//! Which build comes next for this install: the channel's feed or the release list, and
//! the file its kind of install takes.

use std::path::Path;

use serde::Deserialize;

use super::{LATEST, Update, channel, news};
use crate::{
    feed::{self, RELEASE_DOWNLOADS},
    sys::http,
    version::{Channel, is_newer},
};

#[derive(Deserialize)]
pub(super) struct Release {
    pub(super) tag_name: String,
    pub(super) html_url: String,
    #[serde(default)]
    pub(super) draft: bool,
    #[serde(default)]
    pub(super) prerelease: bool,
    /// Its notes, in Markdown.
    #[serde(default)]
    pub(super) body: Option<String>,
    pub(super) assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(super) struct Asset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
    #[serde(default)]
    pub(super) size: u64,
}

/// The newest build for this install's channel, if it's newer than this one.
pub(super) fn latest() -> Result<Option<Update>, String> {
    latest_for(channel(), env!("CARGO_PKG_VERSION"))
}

/// From the channel feeds: Stable reads the stable feed, Nightly both (a
/// release newer than the last nightly is for nightly installs too). Until
/// a feed is published, from GitHub's latest release, as before feeds.
fn latest_for(channel: Channel, current: &str) -> Result<Option<Update>, String> {
    let feeds: &[Channel] = match channel {
        Channel::Stable => &[Channel::Stable],
        Channel::Nightly => &[Channel::Stable, Channel::Nightly],
    };
    let mut published = false;
    let mut newest: Option<Update> = None;
    let mut failed = None;
    for &feed_channel in feeds {
        match feed::fetch(feed_channel) {
            Ok(Some(found)) => {
                published = true;
                crate::update_relay::seen(feed_channel, &found.version);
                if let Some(update) = feed_update(&found, current)
                    && newest.as_ref().is_none_or(|n| is_newer(&update.version, &n.version))
                {
                    newest = Some(update);
                }
            }
            Ok(None) => {}
            Err(e) => {
                tracing::info!(channel = feed_channel.as_str(), error = %e, "couldn't read the feed");
                failed = Some(e);
            }
        }
    }
    if published {
        return Ok(newest);
    }
    if let Some(e) = failed {
        return Err(e);
    }
    let body = match http::get(LATEST, 1024 * 1024) {
        Ok(body) => body,
        // GitHub answers 404 until the first release is published: nothing newer.
        Err(e) if e == "HTTP 404" => return Ok(None),
        Err(e) => return Err(e),
    };
    let release: Release = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(newer_release(release, current))
}

/// The feed's build as an update for this install, if it's newer and has
/// a file for this kind of install.
fn feed_update(found: &feed::Feed, current: &str) -> Option<Update> {
    if !is_newer(&found.version, current) {
        return None;
    }
    let file = install_suffixes()
        .iter()
        .find_map(|suffix| found.files.iter().find(|f| is_installer_name(&f.name, suffix)))?;
    Some(Update {
        version: found.version.clone(),
        name: found.name.clone(),
        notes_url: found.notes.clone(),
        news: found.news.clone(),
        size: file.size,
        installer_url: file.url.clone(),
        installer_name: file.name.clone(),
        sums_url: None,
        sha256: Some(file.sha256.clone()),
    })
}

/// Whether `name` is one of our files ending in `suffix`. The name becomes
/// a file name in the staging folder: a plain name only, never a path.
fn is_installer_name(name: &str, suffix: &str) -> bool {
    name.ends_with(suffix)
        && (name.starts_with("G7Link-") || name.starts_with("g7link_") || name.starts_with("g7link-"))
        && feed::is_plain_name(name)
}

fn install_suffixes() -> &'static [&'static str] {
    linux_suffixes(detect_linux_install_kind())
}

// Each kind of install only takes its own kind of file: a .deb installed
// under a running AppImage, say, leaves the AppImage as old as it was (and
// the update is offered again), and a tarball beside a package is a second
// copy in /opt.
const APPIMAGE_SUFFIXES: &[&str] =
    if cfg!(target_arch = "aarch64") { &["-aarch64.AppImage"] } else { &["-x86_64.AppImage"] };

const DEB_SUFFIXES: &[&str] = if cfg!(target_arch = "aarch64") { &["_arm64.deb"] } else { &["_amd64.deb"] };

const TARBALL_SUFFIXES: &[&str] =
    if cfg!(target_arch = "aarch64") { &["-linux-aarch64.tar.gz"] } else { &["-linux-x86_64.tar.gz"] };

const RPM_SUFFIXES: &[&str] =
    if cfg!(target_arch = "aarch64") { &[".aarch64.rpm"] } else { &[".x86_64.rpm"] };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinuxInstallKind {
    AppImage,
    Deb,
    Rpm,
    Tarball,
}

/// Whether installing this file asks for the administrator's password.
pub(super) fn asks_password(installer: &str) -> bool {
    installer.ends_with(".deb")
        || installer.ends_with(".rpm")
        || (installer.ends_with(".tar.gz") && in_system_folder())
}

/// Whether this copy is where only root can write.
pub(super) fn in_system_folder() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
        resolved.starts_with("/opt/") || resolved.starts_with("/usr/")
    })
}

fn detect_linux_install_kind() -> LinuxInstallKind {
    if std::env::var_os("APPIMAGE").is_some() {
        return LinuxInstallKind::AppImage;
    }
    if let Ok(exe) = std::env::current_exe() {
        let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
        if resolved.starts_with("/opt/g7link")
            || resolved.parent().and_then(|p| p.file_name()).is_some_and(|n| n == "g7link-app")
        {
            return LinuxInstallKind::Tarball;
        }
    }
    if Path::new("/var/lib/dpkg/info/g7link.list").is_file() {
        return LinuxInstallKind::Deb;
    }
    if rpm_installed() {
        return LinuxInstallKind::Rpm;
    }
    // No package owns this copy: it came from the tarball, wherever it was unpacked.
    LinuxInstallKind::Tarball
}

/// Whether the `g7link` RPM package is installed.
fn rpm_installed() -> bool {
    std::process::Command::new("rpm")
        .args(["-q", "--quiet", "g7link"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub(super) fn newer_release(release: Release, current: &str) -> Option<Update> {
    newer_release_linux_kind(release, current, detect_linux_install_kind())
}

fn linux_suffixes(kind: LinuxInstallKind) -> &'static [&'static str] {
    match kind {
        LinuxInstallKind::AppImage => APPIMAGE_SUFFIXES,
        LinuxInstallKind::Deb => DEB_SUFFIXES,
        LinuxInstallKind::Rpm => RPM_SUFFIXES,
        LinuxInstallKind::Tarball => TARBALL_SUFFIXES,
    }
}

pub(super) fn newer_release_linux_kind(
    release: Release,
    current: &str,
    kind: LinuxInstallKind,
) -> Option<Update> {
    linux_suffixes(kind).iter().find_map(|suffix| newer_release_for(release.clone(), current, suffix))
}

pub(super) fn newer_release_for(release: Release, current: &str, suffix: &str) -> Option<Update> {
    if release.draft || release.prerelease {
        return None;
    }
    let version = release.tag_name.trim_start_matches('v').to_owned();
    if !is_newer(&version, current) {
        return None;
    }
    let installer = release.assets.iter().find(|a| {
        is_installer_name(&a.name, suffix) && a.browser_download_url.starts_with(RELEASE_DOWNLOADS)
    })?;
    let sums = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.txt" && a.browser_download_url.starts_with(RELEASE_DOWNLOADS))?;
    Some(Update {
        version,
        name: None,
        notes_url: release.html_url,
        news: news::from_notes(release.body.as_deref().unwrap_or_default()),
        size: installer.size,
        installer_url: installer.browser_download_url.clone(),
        installer_name: installer.name.clone(),
        sums_url: Some(sums.browser_download_url.clone()),
        sha256: None,
    })
}

impl Clone for Asset {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            browser_download_url: self.browser_download_url.clone(),
            size: self.size,
        }
    }
}
impl Clone for Release {
    fn clone(&self) -> Self {
        Self {
            tag_name: self.tag_name.clone(),
            html_url: self.html_url.clone(),
            draft: self.draft,
            prerelease: self.prerelease,
            body: self.body.clone(),
            assets: self.assets.clone(),
        }
    }
}
