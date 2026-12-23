// SPDX-License-Identifier: GPL-3.0-or-later
//! Folder sync and automation rules, as the page adds, removes and switches
//! them.

use std::{path::PathBuf, pin::Pin};

use cxx_qt_lib::{QString, QUrl};

use super::qobject;

impl qobject::Preferences {
    pub fn add_folder_sync_rule(
        mut self: Pin<&mut Self>,
        device_id: &QString,
        phone_folder: &QString,
        pc_folder: &QString,
        mode: &QString,
        remove_deleted: bool,
    ) {
        let raw_pc = QUrl::from(pc_folder)
            .to_local_file()
            .map(|p| String::from(&p))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from(pc_folder));
        let pc_trimmed = raw_pc.trim();
        let Some(phone_trimmed) = crate::folder_sync::phone_folder_path(&String::from(phone_folder)) else {
            return;
        };
        let phone_id = String::from(device_id).trim().to_owned();
        if pc_trimmed.is_empty() || phone_trimmed.is_empty() || phone_id.is_empty() {
            return;
        }
        let mut rules = crate::settings::folder_sync_rules();
        // The same pair twice would sync it twice.
        if rules
            .iter()
            .any(|r| r.phone_id == phone_id && r.phone_folder == phone_trimmed && r.pc_folder == pc_trimmed)
        {
            return;
        }
        let next_id = new_rule_id("sync", rules.iter().map(|r| r.id.as_str()));
        // Anything unknown gets the mode that can't change the phone.
        let mode = match String::from(mode) {
            m if m == crate::folder_sync::MODE_PC_TO_PHONE || m == crate::folder_sync::MODE_TWO_WAY => m,
            _ => crate::folder_sync::MODE_PHONE_TO_PC.to_owned(),
        };
        rules.push(crate::folder_sync::FolderSyncRule {
            id: next_id,
            phone_id,
            phone_folder: phone_trimmed,
            pc_folder: pc_trimmed.to_owned(),
            remove_deleted: remove_deleted && mode != crate::folder_sync::MODE_PC_TO_PHONE,
            mode,
            enabled: true,
        });
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_folder_sync_rules(rules);
        self.as_mut().set_folder_sync_rules_json(QString::from(&json));
        self.save();
    }

    pub fn suggested_sync_folder(&self, phone_folder: &QString) -> QString {
        let path = crate::folder_sync::suggested_pc_folder(&String::from(phone_folder));
        QString::from(&path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn local_folder(&self, url: &QString) -> QString {
        QString::from(&folder_from_url(url).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn remove_folder_sync_rule(mut self: Pin<&mut Self>, rule_id: &QString) {
        let id = String::from(rule_id);
        let mut rules = crate::settings::folder_sync_rules();
        rules.retain(|r| r.id != id);
        crate::folder_sync::forget_rule(&id);
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_folder_sync_rules(rules);
        self.as_mut().set_folder_sync_rules_json(QString::from(&json));
        self.save();
    }

    pub fn set_folder_sync_rule_enabled(mut self: Pin<&mut Self>, rule_id: &QString, enabled: bool) {
        let id = String::from(rule_id);
        let mut rules = crate::settings::folder_sync_rules();
        if let Some(rule) = rules.iter_mut().find(|r| r.id == id) {
            rule.enabled = enabled;
        }
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_folder_sync_rules(rules);
        self.as_mut().set_folder_sync_rules_json(QString::from(&json));
        self.save();
    }

    pub fn sync_folders_now(self: Pin<&mut Self>) {
        let _ = self;
        crate::folder_sync::trigger_sync_now();
    }

    pub fn add_automation_rule(
        mut self: Pin<&mut Self>,
        trigger: &QString,
        action: &QString,
        param: &QString,
    ) {
        let trig = String::from(trigger).trim().to_owned();
        let act = String::from(action).trim().to_owned();
        if trig.is_empty() || act.is_empty() {
            return;
        }
        let mut rules = crate::settings::automation_rules();
        let next_id = new_rule_id("auto", rules.iter().map(|r| r.id.as_str()));
        rules.push(crate::automations::AutomationRule {
            id: next_id,
            name: format!("{trig} → {act}"),
            enabled: true,
            trigger: trig,
            action_kind: act,
            action_arg: String::from(param).trim().to_owned(),
        });
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_automation_rules(rules);
        self.as_mut().set_automation_rules_json(QString::from(&json));
        self.save();
    }

    pub fn remove_automation_rule(mut self: Pin<&mut Self>, rule_id: &QString) {
        let id = String::from(rule_id);
        let mut rules = crate::settings::automation_rules();
        rules.retain(|r| r.id != id);
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_automation_rules(rules);
        self.as_mut().set_automation_rules_json(QString::from(&json));
        self.save();
    }

    pub fn set_automation_rule_enabled(mut self: Pin<&mut Self>, rule_id: &QString, enabled: bool) {
        let id = String::from(rule_id);
        let mut rules = crate::settings::automation_rules();
        if let Some(rule) = rules.iter_mut().find(|r| r.id == id) {
            rule.enabled = enabled;
        }
        let json = serde_json::to_string(&rules).unwrap_or_else(|_| "[]".into());
        crate::settings::set_automation_rules(rules);
        self.as_mut().set_automation_rules_json(QString::from(&json));
        self.save();
    }
}

/// An ID for a new folder sync or automation rule that no existing rule
/// has. Counting rules gave a new rule a deleted one's number while another
/// rule still had it, so removing either removed both.
pub(super) fn new_rule_id<'a>(prefix: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: std::collections::HashSet<&str> = taken.collect();
    let mut n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    loop {
        let id = format!("{prefix}-{n}");
        if !taken.contains(id.as_str()) {
            return id;
        }
        n = n.wrapping_add(1);
    }
}

/// The folder a picker's `file:` URL (or a plain path) names, with this
/// system's separators: Qt gives `C:/x`, and a network share keeps its `//`.
pub(super) fn folder_from_url(url: &QString) -> Option<PathBuf> {
    let raw = QUrl::from(url)
        .to_local_file()
        .map(|p| String::from(&p))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from(url));
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed))
}
