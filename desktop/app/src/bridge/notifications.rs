// SPDX-License-Identifier: GPL-3.0-or-later
//! `NotificationList`: phone notifications (newest first) as a Qt list
//! model, plus the commands QML runs on them.

use std::{
    collections::{HashMap, HashSet},
    pin::Pin,
};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use g7link_core::DeviceId;

use super::{Edit, diff};
use crate::{
    core_host,
    i18n::tr,
    icons,
    state::{AppRule, AppState, Changes, NotificationView},
};

mod category;
mod rows;
#[cfg(test)]
mod tests;

use category::Category;
use rows::{Filter, ROLES, Row, Snapshot, USER_ROLE, build_rows, category_counts, key_of, role_value};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    unsafe extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, count)]
        /// Keep a day of history.
        #[qproperty(bool, history_enabled, cxx_name = "historyEnabled", READ, NOTIFY)]
        /// Apps that sent notifications, as JSON sorted by name:
        /// [{ "app", "name", "icon", "rule": "show" | "quiet" | "hidden" }].
        #[qproperty(QString, apps, READ, NOTIFY)]
        /// Non-empty when a recent dismissal can be undone in the feed.
        #[qproperty(QString, undo_label, cxx_name = "undoLabel", READ, NOTIFY)]
        /// The phone whose notifications the rows hold ("": every phone's).
        #[qproperty(QString, device)]
        /// The filter: "" (all), "messages", "calls" or "apps".
        #[qproperty(QString, category)]
        /// How many notifications that phone has under each filter, as JSON:
        /// { "all", "messages", "calls", "apps" }.
        #[qproperty(QString, category_counts, cxx_name = "categoryCounts")]
        /// How many app groups (and Live Updates) the rows hold.
        #[qproperty(i32, group_total, cxx_name = "groupTotal")]
        type NotificationList = super::NotificationListRust;
    }

    // Inherited from QAbstractListModel.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        unsafe fn begin_insert_rows(
            self: Pin<&mut NotificationList>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endInsertRows"]
        unsafe fn end_insert_rows(self: Pin<&mut NotificationList>);
        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        unsafe fn begin_remove_rows(
            self: Pin<&mut NotificationList>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        unsafe fn end_remove_rows(self: Pin<&mut NotificationList>);
        #[inherit]
        fn index(self: &NotificationList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut NotificationList>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );
    }

    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &NotificationList, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &NotificationList) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &NotificationList, parent: &QModelIndex) -> i32;

        /// How many notifications a device has here.
        #[qinvokable]
        #[cxx_name = "countFor"]
        fn count_for(self: &NotificationList, device: &QString) -> i32;
        /// Dismisses it here and on the phone.
        #[qinvokable]
        fn dismiss(self: &NotificationList, device: &QString, key: &QString);
        /// Dismisses all notifications from one app on a device (here and on the phone).
        #[qinvokable]
        #[cxx_name = "dismissGroup"]
        fn dismiss_group(self: &NotificationList, device: &QString, app: &QString);
        /// Dismisses all of a device's notifications.
        #[qinvokable]
        #[cxx_name = "dismissAll"]
        fn dismiss_all(self: &NotificationList, device: &QString);
        /// Toggles whether an app's notification group is expanded in the feed.
        #[qinvokable]
        #[cxx_name = "toggleGroup"]
        fn toggle_group(self: &NotificationList, app: &QString);
        /// Shows all of an expanded app group's notifications, or only the
        /// latest few.
        #[qinvokable]
        #[cxx_name = "showAll"]
        fn show_all(self: Pin<&mut NotificationList>, app: &QString, on: bool);
        /// Restores the most recently dismissed notification or group to the PC feed.
        #[qinvokable]
        #[cxx_name = "undoDismiss"]
        fn undo_dismiss(self: &NotificationList);
        /// Hides the undo banner.
        #[qinvokable]
        #[cxx_name = "clearUndo"]
        fn clear_undo(self: &NotificationList);
        /// Runs one of its actions on the phone.
        #[qinvokable]
        #[cxx_name = "runAction"]
        fn run_action(self: &NotificationList, device: &QString, key: &QString, action: &QString);
        /// Sends a reply through its reply action.
        #[qinvokable]
        fn reply(self: &NotificationList, device: &QString, key: &QString, action: &QString, text: &QString);
        /// "show", "quiet" (no pop-ups) or "hidden".
        #[qinvokable]
        #[cxx_name = "appRule"]
        fn app_rule(self: &NotificationList, app: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "setAppRule"]
        fn set_app_rule(self: &NotificationList, app: &QString, rule: &QString);
        #[qinvokable]
        #[cxx_name = "setHistoryEnabled"]
        fn set_history_enabled_by_user(self: &NotificationList, on: bool);
        #[qinvokable]
        #[cxx_name = "clearHistory"]
        fn clear_history(self: &NotificationList);
        /// Copies a detected one-time code to the PC clipboard without syncing it back.
        #[qinvokable]
        #[cxx_name = "copyCode"]
        fn copy_code(self: &NotificationList, code: &QString);
    }

    impl cxx_qt::Threading for NotificationList {}
    impl cxx_qt::Initialize for NotificationList {}
}

#[derive(Default)]
pub struct NotificationListRust {
    count: i32,
    history_enabled: bool,
    apps: QString,
    undo_label: QString,
    device: QString,
    category: QString,
    category_counts: QString,
    group_total: i32,
    rows: Vec<Row>,
    /// Each phone's notifications here.
    per_device: HashMap<DeviceId, i32>,
    /// Opened groups showing all their notifications, by app.
    show_all: HashSet<String>,
}

fn rule_name(rule: AppRule) -> &'static str {
    match rule {
        AppRule::Show => "show",
        AppRule::Quiet => "quiet",
        AppRule::Hidden => "hidden",
    }
}

/// The apps list for Settings (see the `apps` property).
fn apps_json(s: &AppState) -> String {
    let mut apps: Vec<(&String, &String)> = s.app_names.iter().collect();
    apps.sort_by_key(|(app, name)| (name.to_lowercase(), (*app).clone()));
    serde_json::Value::from(
        apps.into_iter()
            .map(|(app, name)| {
                serde_json::json!({
                    "app": app,
                    "name": name,
                    "icon": s.app_icons.get(app).map(|p| icons::file_url(p)).unwrap_or_default(),
                    "rule": rule_name(s.app_rule(app)),
                })
            })
            .collect::<Vec<_>>(),
    )
    .to_string()
}

impl cxx_qt::Initialize for qobject::NotificationList {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().on_device_changed(|list| list.refresh()).release();
        self.as_mut().on_category_changed(|list| list.refresh()).release();
        super::subscribe(
            self.qt_thread(),
            Changes::NOTIFICATIONS | Changes::DEVICES | Changes::APPS | Changes::HISTORY,
            Self::refresh,
        );
    }
}

impl qobject::NotificationList {
    fn refresh(mut self: Pin<&mut Self>) {
        let (snapshot, apps, history, undo_label) = core_host::host()
            .hub
            .read(|s| (Snapshot::of(s), apps_json(s), s.history_enabled, s.last_dismissed_label.clone()));
        let filter = Filter {
            device: String::from(&self.device).parse().ok(),
            category: Category::named(&String::from(&self.category)),
            show_all: self.show_all.clone(),
            sms_app: crate::messages::sms_app(),
        };
        let new = build_rows(&snapshot, &filter);
        let sms_app = filter.sms_app.as_deref();
        let [all, chats, calls, others] = category_counts(&snapshot, filter.device, sms_app);
        let counts = serde_json::json!({ "all": all, "messages": chats, "calls": calls, "apps": others });
        let counts = counts.to_string();
        if String::from(&self.category_counts) != counts {
            self.as_mut().set_category_counts(QString::from(&counts));
        }
        let groups = new.last().map_or(0, |r| r.group_ordinal + 1);
        if self.group_total != groups {
            self.as_mut().set_group_total(groups);
        }
        let mut per_device = HashMap::new();
        for view in &snapshot.views {
            *per_device.entry(view.device).or_insert(0) += 1;
        }
        self.as_mut().rust_mut().per_device = per_device;
        if String::from(&self.apps) != apps {
            self.as_mut().set_apps(QString::from(&apps));
        }
        if String::from(&self.undo_label) != undo_label {
            self.as_mut().set_undo_label(QString::from(&undo_label));
        }
        self.as_mut().set_history_enabled(history);
        let root = QModelIndex::default();
        for edit in diff(&self.rows, &new, key_of) {
            match edit {
                Edit::Remove(row) => {
                    let r = row as i32;
                    // SAFETY: row exists; begin/end are balanced.
                    unsafe {
                        self.as_mut().begin_remove_rows(&root, r, r);
                        self.as_mut().rust_mut().rows.remove(row);
                        self.as_mut().end_remove_rows();
                    }
                }
                Edit::Insert(row) => {
                    let r = row as i32;
                    // SAFETY: row <= len; begin/end are balanced.
                    unsafe {
                        self.as_mut().begin_insert_rows(&root, r, r);
                        self.as_mut().rust_mut().rows.insert(row, new[row].clone());
                        self.as_mut().end_insert_rows();
                    }
                }
                Edit::Change(row) => {
                    self.as_mut().rust_mut().rows[row] = new[row].clone();
                    let index = self.index(row as i32, 0, &root);
                    self.as_mut().data_changed(&index, &index, &QList::default());
                }
            }
        }
        self.set_count(i32::try_from(snapshot.views.len()).unwrap_or(i32::MAX));
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let row = usize::try_from(index.row()).ok();
        let role = usize::try_from(role - USER_ROLE).ok().and_then(|r| ROLES.get(r));
        match (row.and_then(|r| self.rows.get(r)), role) {
            (Some(row), Some(role)) => role_value(row, role),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        for (i, name) in ROLES.iter().enumerate() {
            roles.insert(USER_ROLE + i as i32, QByteArray::from(*name));
        }
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    pub fn count_for(&self, device: &QString) -> i32 {
        let device = String::from(device).parse::<DeviceId>().ok();
        device.and_then(|d| self.per_device.get(&d).copied()).unwrap_or(0)
    }

    pub fn dismiss(&self, device: &QString, key: &QString) {
        let dev_str = String::from(device);
        let key_str = String::from(key);
        if let Ok(dev_id) = dev_str.parse::<DeviceId>() {
            let found = core_host::host().hub.read(|s| {
                s.notifications.iter().find(|n| n.device == dev_id && n.notification.key == key_str).cloned()
            });
            // The phone won't dismiss these, so it would only come back.
            if found.as_ref().is_some_and(|v| v.notification.ongoing) {
                return;
            }
            if let Some(view) = found {
                let label = if view.notification.app_name.is_empty() {
                    tr!("Notifications", "Notification dismissed")
                } else {
                    tr!("Notifications", "Dismissed from %1", view.notification.app_name)
                };
                super::app::show_dismissed(label.clone());
                core_host::host().hub.update(|s| s.record_dismissed(vec![view], label));
            }
        }
        crate::notifications::dismiss(&dev_str, key_str);
    }

    pub fn dismiss_group(&self, device: &QString, app: &QString) {
        let dev_str = String::from(device);
        let app_str = String::from(app);
        let Ok(dev_id) = dev_str.parse::<DeviceId>() else { return };
        let views: Vec<NotificationView> = core_host::host().hub.read(|s| {
            s.notifications
                .iter()
                .filter(|n| n.device == dev_id && n.notification.app == app_str && !n.notification.ongoing)
                .cloned()
                .collect()
        });
        if views.is_empty() {
            return;
        }
        let app_name = views[0].notification.app_name.clone();
        let count = views.len();
        let label = if count == 1 {
            tr!("Notifications", "Dismissed from %1", app_name)
        } else {
            tr!("Notifications", "Dismissed %1 from %2", count, app_name)
        };
        let keys: Vec<String> = views.iter().map(|v| v.notification.key.clone()).collect();
        super::app::show_dismissed(label.clone());
        core_host::host().hub.update(|s| s.record_dismissed(views, label));
        for key in keys {
            crate::notifications::dismiss(&dev_str, key);
        }
    }

    pub fn dismiss_all(&self, device: &QString) {
        let dev_str = String::from(device);
        let Ok(dev_id) = dev_str.parse::<DeviceId>() else { return };
        let views: Vec<NotificationView> = core_host::host().hub.read(|s| {
            s.notifications
                .iter()
                .filter(|n| {
                    n.device == dev_id
                        && !n.notification.ongoing
                        && s.app_rule(&n.notification.app) != AppRule::Hidden
                })
                .cloned()
                .collect()
        });
        if views.is_empty() {
            return;
        }
        let count = views.len();
        let label = if count == 1 {
            tr!("Notifications", "Notification dismissed")
        } else {
            tr!("Notifications", "Dismissed %1 notifications", count)
        };
        let keys: Vec<String> = views.iter().map(|v| v.notification.key.clone()).collect();
        super::app::show_dismissed(label.clone());
        core_host::host().hub.update(|s| s.record_dismissed(views, label));
        for key in keys {
            crate::notifications::dismiss(&dev_str, key);
        }
    }

    pub fn toggle_group(&self, app: &QString) {
        let app_str = String::from(app);
        core_host::host().hub.update(|s| s.toggle_app_expanded(&app_str));
    }

    pub fn show_all(mut self: Pin<&mut Self>, app: &QString, on: bool) {
        let app = String::from(app);
        let changed = if on {
            self.as_mut().rust_mut().show_all.insert(app)
        } else {
            self.as_mut().rust_mut().show_all.remove(&app)
        };
        if changed {
            self.refresh();
        }
    }

    pub fn undo_dismiss(&self) {
        core_host::host().hub.update(AppState::undo_dismiss);
    }

    pub fn clear_undo(&self) {
        core_host::host().hub.update(AppState::clear_undo);
    }

    pub fn run_action(&self, device: &QString, key: &QString, action: &QString) {
        crate::notifications::run_action(
            &String::from(device),
            String::from(key),
            String::from(action),
            None,
        );
    }

    pub fn app_rule(&self, app: &QString) -> QString {
        let rule = core_host::host().hub.read(|s| s.app_rule(&String::from(app)));
        QString::from(rule_name(rule))
    }

    pub fn set_app_rule(&self, app: &QString, rule: &QString) {
        let rule = match String::from(rule).as_str() {
            "quiet" => AppRule::Quiet,
            "hidden" => AppRule::Hidden,
            _ => AppRule::Show,
        };
        crate::notifications::set_app_rule(&String::from(app), rule);
    }

    pub fn set_history_enabled_by_user(&self, on: bool) {
        core_host::host().hub.update(|s| s.set_history_enabled(on));
    }

    pub fn clear_history(&self) {
        core_host::host().hub.update(AppState::clear_history);
    }

    pub fn copy_code(&self, code: &QString) {
        crate::notifications::copy_otp(&String::from(code));
    }

    fn set_history_enabled(mut self: Pin<&mut Self>, on: bool) {
        if self.history_enabled != on {
            self.as_mut().rust_mut().history_enabled = on;
            self.history_enabled_changed();
        }
    }

    fn set_apps(mut self: Pin<&mut Self>, apps: QString) {
        self.as_mut().rust_mut().apps = apps;
        self.apps_changed();
    }

    fn set_undo_label(mut self: Pin<&mut Self>, label: QString) {
        self.as_mut().rust_mut().undo_label = label;
        self.undo_label_changed();
    }

    pub fn reply(&self, device: &QString, key: &QString, action: &QString, text: &QString) {
        let text = String::from(text).trim().to_owned();
        if text.is_empty() {
            return;
        }
        crate::notifications::run_action(
            &String::from(device),
            String::from(key),
            String::from(action),
            Some(text),
        );
    }
}
