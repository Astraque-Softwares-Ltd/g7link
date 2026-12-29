// SPDX-License-Identifier: GPL-3.0-or-later
//! What the update's dialog in the main window shows: the update found, or
//! once it's installed, what came with it.

use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use super::{Update, news, releases};
use crate::{core_host, i18n::tr, state::Changes};

/// The version this one took over from, until the user has seen what's new.
static UPDATED_FROM: Mutex<Option<String>> = Mutex::new(None);

fn updated_from() -> MutexGuard<'static, Option<String>> {
    UPDATED_FROM.lock().unwrap_or_else(|e| e.into_inner())
}

/// G7 Link was just updated from `previous`: the window offers what's new.
pub(super) fn updated(previous: String) {
    *updated_from() = Some(previous);
    core_host::host().hub.update(|_| Changes::UPDATE);
}

/// The user has seen what came with this version.
pub fn seen() {
    if updated_from().take().is_some() {
        core_host::host().hub.update(|_| Changes::UPDATE);
    }
}

#[derive(Serialize)]
struct Offer<'a> {
    /// As the dialog names it: "0.1.5" or "Nightly 7 (Amber Clover)".
    title: String,
    /// As the sidebar's row does: "0.1.5" or "Nightly 7".
    short: String,
    /// How much there is to download ("" when that isn't known).
    size: String,
    /// Installing it asks for the administrator's password.
    password: bool,
    /// It's installed already: only the relaunch is left.
    installed: bool,
    news: &'a [news::Line],
    notes: &'a str,
}

/// The update to offer, as JSON for the dialog.
pub fn offer_json(update: &Update, installed: bool) -> String {
    json(&Offer {
        title: update.title(),
        short: crate::version::nightly_build(&update.version)
            .map_or_else(|| update.version.clone(), |n| tr!("Updater", "Nightly %1", n)),
        size: whole_megabytes(update.size),
        password: !installed && releases::asks_password(&update.installer_name),
        installed,
        news: &update.news,
        notes: &update.notes_url,
    })
}

#[derive(Serialize)]
struct Updated {
    version: &'static str,
    from: String,
    news: Vec<news::Line>,
    notes: String,
}

/// What this version brought, as JSON for the dialog; `None` when it wasn't
/// just installed, or the user has seen it.
pub fn updated_json() -> Option<String> {
    let from = updated_from().clone()?;
    let version = env!("CARGO_PKG_VERSION");
    let notes = format!("https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v{version}");
    Some(json(&Updated { version, from, news: news::own(), notes }))
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// `65 MB`, or nothing when the size isn't known.
fn whole_megabytes(bytes: u64) -> String {
    if bytes == 0 { String::new() } else { format!("{} MB", (bytes / 1_000_000).max(1)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_says_which_version_how_much_and_whats_new() {
        let mut update = Update {
            version: "9.0.0".into(),
            name: None,
            notes_url: "https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v9.0.0".into(),
            news: vec![news::Line { kind: news::Kind::Fixed, text: "Shortcuts work".into() }],
            size: 65_400_000,
            installer_url: String::new(),
            installer_name: "g7link_9.0.0_amd64.deb".into(),
            sums_url: None,
            sha256: None,
        };
        let offer: serde_json::Value = serde_json::from_str(&offer_json(&update, false)).unwrap();
        assert_eq!(offer["short"], "9.0.0");
        assert_eq!(offer["size"], "65 MB");
        assert_eq!(offer["password"], true);
        assert_eq!(offer["installed"], false);
        assert_eq!(offer["news"][0]["kind"], "fixed");
        assert_eq!(offer["news"][0]["text"], "Shortcuts work");

        let offer: serde_json::Value = serde_json::from_str(&offer_json(&update, true)).unwrap();
        assert_eq!(offer["installed"], true);
        assert_eq!(offer["password"], false, "a relaunch needs none");

        update.version = "9.0.0-nightly.7".into();
        update.name = Some("Amber Clover".into());
        update.size = 0;
        update.installer_name = "G7Link-9.0.0-nightly.7-x86_64.AppImage".into();
        let offer: serde_json::Value = serde_json::from_str(&offer_json(&update, false)).unwrap();
        assert_eq!(offer["title"], "Nightly 7 (Amber Clover)");
        assert_eq!(offer["short"], "Nightly 7", "the row has no room for its name");
        assert_eq!(offer["size"], "");
        assert_eq!(offer["password"], false, "an AppImage replaces itself");
    }
}
