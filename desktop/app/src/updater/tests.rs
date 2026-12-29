// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    install::{
        PRIVILEGED_DEB_INSTALL_SCRIPT, PRIVILEGED_RPM_INSTALL_SCRIPT, RELAUNCH_SCRIPT, listed_hash,
        spawn_relauncher, staging_dir,
    },
    releases::{
        Asset, LinuxInstallKind, Release, newer_release, newer_release_for, newer_release_linux_kind,
    },
    *,
};

fn release(tag: &str) -> Release {
    Release {
        tag_name: tag.into(),
        html_url: "https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v9".into(),
        draft: false,
        prerelease: false,
        body: None,
        assets: vec![
            Asset {
                name: "G7Link-9.0.0-x86_64.AppImage".into(),
                browser_download_url:
                    "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/appimage-x64"
                        .into(),
                size: 0,
            },
            Asset {
                name: "G7Link-9.0.0-aarch64.AppImage".into(),
                browser_download_url:
                    "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/appimage-arm64"
                        .into(),
                size: 0,
            },
            Asset {
                name: "g7link_9.0.0_amd64.deb".into(),
                browser_download_url:
                    "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/deb-amd64".into(),
                size: 0,
            },
            Asset {
                name: "g7link-9.0.0-1.x86_64.rpm".into(),
                browser_download_url:
                    "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/rpm-x86_64".into(),
                size: 0,
            },
            Asset {
                name: "SHA256SUMS.txt".into(),
                browser_download_url:
                    "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/sums".into(),
                size: 0,
            },
        ],
    }
}

#[test]
fn notices_a_newer_version_once() {
    let dir = tempfile::tempdir().unwrap();
    let current = env!("CARGO_PKG_VERSION");
    // A first run, then the same version again: no update.
    assert_eq!(note_running_version(dir.path()), None);
    assert_eq!(note_running_version(dir.path()), None);
    // An older version ran before this one: updated, said once.
    std::fs::write(dir.path().join(LAST_VERSION_FILE), "0.0.1\n").unwrap();
    assert_eq!(note_running_version(dir.path()).as_deref(), Some("0.0.1"));
    assert_eq!(note_running_version(dir.path()), None);
    assert_eq!(std::fs::read_to_string(dir.path().join(LAST_VERSION_FILE)).unwrap(), current);
    // Going back to an older build isn't an update.
    std::fs::write(dir.path().join(LAST_VERSION_FILE), "999.0.0").unwrap();
    assert_eq!(note_running_version(dir.path()), None);
}

#[test]
fn an_update_is_announced_once_however_often_the_app_starts() {
    let dir = tempfile::tempdir().unwrap();
    assert!(first_time(dir.path(), "9.0.0"));
    assert!(!first_time(dir.path(), "9.0.0"));
    assert!(first_time(dir.path(), "9.0.1"), "a later one is new again");
    assert!(!first_time(dir.path(), "9.0.1"));
}

#[test]
fn a_release_found_without_a_feed_says_whats_new_and_how_large_it_is() {
    let mut found = release("v9.0.0");
    found.body = Some("### Fixed\r\n\r\n- **Shortcuts work.** They didn't.\r\n".into());
    found.assets[0].size = 80_000_000;
    let update = newer_release_for(found, "0.0.1", "-x86_64.AppImage").unwrap();
    assert_eq!(update.news, [news::Line { kind: news::Kind::Fixed, text: "Shortcuts work".into() }]);
    assert_eq!(update.size, 80_000_000);
}

#[test]
fn the_relauncher_refuses_paths_and_versions_that_could_break_its_quotes() {
    let odd = Path::new("/opt/it's/g7link-desktop");
    assert!(spawn_relauncher(odd, "0.2.0").is_err());
    let fine = Path::new("/opt/g7link/g7link-desktop");
    assert!(spawn_relauncher(fine, "0.2.0'; rm -rf x; '").is_err());
}

#[test]
fn the_new_version_starts_only_once_the_old_one_has_ended() {
    let dir = tempfile::tempdir().unwrap();
    let opened = dir.path().join("opened by it's new version");
    let mut old = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let mut relauncher = std::process::Command::new("sh")
        .args(["-c", RELAUNCH_SCRIPT, "sh", &old.id().to_string(), "touch"])
        .arg(&opened)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    assert!(!opened.exists(), "the old version still runs");
    old.kill().unwrap();
    old.wait().unwrap();
    assert!(relauncher.wait().unwrap().success());
    assert!(opened.exists());
}

#[test]
fn asked_early_it_checks_once_the_gap_is_over() {
    let start = Instant::now();
    let next = start + STABLE_EVERY;
    assert_eq!(sooner(next, Some(start)), start + MIN_BETWEEN);
    assert_eq!(sooner(start + Duration::from_secs(10), Some(start)), start + Duration::from_secs(10));
    assert_eq!(sooner(start + FIRST_CHECK, None), start + FIRST_CHECK, "the start isn't held up");
}

#[test]
fn an_installed_update_keeps_what_the_feed_said_of_it() {
    let mut r = release("v9.0.0");
    r.body = Some("### Fixed\n\n- **Shortcuts work.** They didn't.\n".into());
    let found = newer_release_for(r, "0.0.1", "-x86_64.AppImage").unwrap();
    assert_eq!(installed("9.0.0".into(), Some(found.clone())), found);
    let other = installed("9.0.1".into(), Some(found));
    assert_eq!((other.version.as_str(), other.news.len()), ("9.0.1", 0), "that's another version's news");
    assert!(other.notes_url.ends_with("/tag/v9.0.1"));
}

#[test]
fn installer_names_that_are_not_plain_file_names_are_refused() {
    for name in ["../../evil-x86_64.AppImage", "G7Link-9/../x-x86_64.AppImage", "evil-x86_64.AppImage"] {
        let mut r = release("v9.0.0");
        r.assets[0].name = name.into();
        assert!(newer_release_for(r, "0.0.1", "-x86_64.AppImage").is_none(), "{name}");
    }
}

#[test]
fn releases_become_updates_when_newer_and_complete() {
    let x64 = newer_release_for(release("v9.0.0"), "0.0.1", "-x86_64.AppImage").unwrap();
    assert_eq!(
        (x64.version.as_str(), x64.installer_url.as_str()),
        ("9.0.0", "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/appimage-x64")
    );
    let arm64 = newer_release_for(release("v9.0.0"), "0.0.1", "-aarch64.AppImage").unwrap();
    assert_eq!(
        (arm64.installer_name.as_str(), arm64.installer_url.as_str()),
        (
            "G7Link-9.0.0-aarch64.AppImage",
            "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/appimage-arm64"
        )
    );
    assert!(newer_release(release("v0.0.1"), "0.0.1").is_none());
    let mut draft = release("v9.0.0");
    draft.prerelease = true;
    assert!(newer_release(draft, "0.0.1").is_none());
    let mut no_sums = release("v9.0.0");
    no_sums.assets.pop();
    assert!(newer_release(no_sums, "0.0.1").is_none());
    // Files anywhere but our own releases are never downloaded.
    for elsewhere in
        ["https://example.com/setup", "https://github.com/someone/g7link/releases/download/v9/setup"]
    {
        let mut moved = release("v9.0.0");
        moved.assets[0].browser_download_url = elsewhere.into();
        assert!(newer_release_for(moved, "0.0.1", "-x86_64.AppImage").is_none(), "{elsewhere}");
        let mut moved_sums = release("v9.0.0");
        moved_sums.assets.last_mut().unwrap().browser_download_url = elsewhere.into();
        assert!(newer_release_for(moved_sums, "0.0.1", "-x86_64.AppImage").is_none(), "{elsewhere}");
    }
}

#[test]
fn matches_linux_appimage_and_deb_assets() {
    let appimage = newer_release_for(release("v9.0.0"), "0.0.1", "-x86_64.AppImage").unwrap();
    assert_eq!(
        (appimage.installer_name.as_str(), appimage.installer_url.as_str()),
        (
            "G7Link-9.0.0-x86_64.AppImage",
            "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/appimage-x64"
        )
    );
    let deb = newer_release_for(release("v9.0.0"), "0.0.1", "_amd64.deb").unwrap();
    assert_eq!(
        (deb.installer_name.as_str(), deb.installer_url.as_str()),
        (
            "g7link_9.0.0_amd64.deb",
            "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v9/deb-amd64"
        )
    );
    {
        let picked_appimage =
            newer_release_linux_kind(release("v9.0.0"), "0.0.1", LinuxInstallKind::AppImage).unwrap();
        assert!(picked_appimage.installer_name.ends_with(".AppImage"));
        let picked_deb = newer_release_linux_kind(release("v9.0.0"), "0.0.1", LinuxInstallKind::Deb).unwrap();
        assert!(picked_deb.installer_name.ends_with(".deb"));
        assert!(PRIVILEGED_DEB_INSTALL_SCRIPT.contains("install -d -m 0700 -o 0 -g 0"));
        assert!(PRIVILEGED_DEB_INSTALL_SCRIPT.contains("sha256sum -c --status -"));
        assert!(PRIVILEGED_DEB_INSTALL_SCRIPT.contains("dpkg -i -- \"$dst\""));
        let rpm = newer_release_linux_kind(release("v9.0.0"), "0.0.1", LinuxInstallKind::Rpm).unwrap();
        assert_eq!(rpm.installer_name, "g7link-9.0.0-1.x86_64.rpm");
        assert!(PRIVILEGED_RPM_INSTALL_SCRIPT.contains("sha256sum -c --status -"));
        assert!(PRIVILEGED_RPM_INSTALL_SCRIPT.contains("dnf install -y --nogpgcheck -- \"$1\""));
        // An RPM install never falls back to a tarball, a second copy in /opt.
        let mut no_rpm = release("v9.0.0");
        no_rpm.assets.retain(|a| !a.name.ends_with(".rpm"));
        assert!(newer_release_linux_kind(no_rpm, "0.0.1", LinuxInstallKind::Rpm).is_none());
        // Nor does an AppImage take a .deb: it would stay as old as it was.
        let mut no_appimage = release("v9.0.0");
        no_appimage.assets.retain(|a| !a.name.ends_with(".AppImage"));
        assert!(newer_release_linux_kind(no_appimage, "0.0.1", LinuxInstallKind::AppImage).is_none());
    }
}

#[test]
fn linux_staging_dir_is_absolute_and_under_g7link_updates() {
    let dir = staging_dir();
    assert!(dir.is_absolute(), "staging_dir must be absolute: {}", dir.display());
    assert!(dir.ends_with("updates"));
}

#[test]
fn finds_the_installer_hash() {
    let hash = "a".repeat(64);
    let sums = format!("{hash}  G7Link-9.0.0-x86_64.AppImage\n{}  other.txt\n", "b".repeat(64));
    assert_eq!(listed_hash(&sums, "G7Link-9.0.0-x86_64.AppImage"), Some(hash));
    assert_eq!(listed_hash(&sums, "missing.AppImage"), None);
    assert_eq!(listed_hash(&format!("{}  *x.deb", "C".repeat(64)), "x.deb"), Some("c".repeat(64)));
}
