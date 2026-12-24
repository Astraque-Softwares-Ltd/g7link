// SPDX-License-Identifier: GPL-3.0-or-later
//! The feed's rows: a notification with what the page shows of it, one row per app
//! group, under the filter.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    path::PathBuf,
};

use cxx_qt_lib::{QString, QVariant};
use g7link_core::{DeviceId, Notification};

use super::category::{Category, category_of};
use crate::{
    icons,
    state::{AppRule, AppState, NotificationView, SentReply},
};

/// What a row in the feed is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    /// An app's notifications, as one row: its icon, name, count and newest.
    Group,
    /// A notification: in an opened group, or a Live Update on its own.
    #[default]
    Item,
    /// Under an opened group: show all of it, or clear it.
    More,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Group => "group",
            Kind::Item => "item",
            Kind::More => "more",
        }
    }
}

/// A row: the notification plus what the UI needs to show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) kind: Kind,
    category: Category,
    pub(super) view: NotificationView,
    device_name: String,
    /// A file URL, or "" (the UI then shows a glyph).
    icon_url: String,
    /// The notification's picture as a file URL, or "".
    image_url: String,
    /// Buttons other than the reply, as JSON: [{ "id", "title" }].
    pub(super) actions: String,
    /// Replies sent from this PC, as JSON: [{ "text", "pending" }].
    replies: String,
    /// A one-time code in the notification, or "".
    otp_code: String,
    /// A Live Update's progress as JSON, or "".
    pub(super) live: String,
    /// Notifications in this `(device, app)` group (`1` for a Live Update).
    pub(super) group_count: i32,
    /// Where an item is in its opened group, from `1`; on a More row, how
    /// many of the group show; `0` on a group row and a Live Update.
    pub(super) group_index: i32,
    /// Whether this `(device, app)` group is opened.
    pub(super) group_expanded: bool,
    /// The group's older notifications, in brief.
    pub(super) group_summary: String,
    /// Which app group (or Live Update) of the list this row belongs to, from `0`.
    pub(super) group_ordinal: i32,
    /// An opened group shows all its notifications, not only the latest few.
    pub(super) showing_all: bool,
}

/// Where a row is in the list and its `(device, app)` group.
#[derive(Debug, Default)]
pub(super) struct Group {
    pub(super) kind: Kind,
    pub(super) category: Category,
    pub(super) count: i32,
    pub(super) index: i32,
    pub(super) expanded: bool,
    pub(super) summary: String,
    pub(super) ordinal: i32,
    pub(super) showing_all: bool,
}

impl Row {
    /// Works out what QML reads from the row once, not on every read.
    pub(super) fn new(
        view: NotificationView,
        device_name: String,
        icon_url: String,
        image_url: String,
        replies: &[SentReply],
        group: Group,
    ) -> Self {
        let n = &view.notification;
        Self {
            actions: actions_json(n),
            replies: replies_json(replies),
            otp_code: crate::notifications::notification_otp(n).unwrap_or_default(),
            live: live_json(n),
            kind: group.kind,
            category: group.category,
            view,
            device_name,
            icon_url,
            image_url,
            group_count: group.count,
            group_index: group.index,
            group_expanded: group.expanded,
            group_summary: group.summary,
            group_ordinal: group.ordinal,
            showing_all: group.showing_all,
        }
    }
}

fn actions_json(n: &Notification) -> String {
    let mut actions = Vec::new();
    for a in n.actions.iter().filter(|a| !a.reply) {
        actions.push(serde_json::json!({ "id": a.id, "title": a.title }));
    }
    serde_json::Value::from(actions).to_string()
}

fn replies_json(replies: &[SentReply]) -> String {
    let mut out = Vec::with_capacity(replies.len());
    for r in replies {
        out.push(serde_json::json!({ "text": r.text, "pending": r.pending }));
    }
    serde_json::Value::from(out).to_string()
}

fn live_json(n: &Notification) -> String {
    let Some(live) = &n.live else { return String::new() };
    serde_json::json!({
        "progress": live.progress.unwrap_or(0),
        "max": live.max.unwrap_or(0),
        "indeterminate": live.indeterminate,
        "chip": live.chip.as_deref().unwrap_or_default(),
        "segments": live.segments.iter().map(|s| serde_json::json!({
            "length": s.length,
            "color": s.color.map(|c| format!("#{:06X}", c & 0x00FF_FFFF)).unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "points": live.points.iter().map(|p| serde_json::json!({
            "position": p.position,
            "color": p.color.map(|c| format!("#{:06X}", c & 0x00FF_FFFF)).unwrap_or_default(),
        })).collect::<Vec<_>>(),
        "chronometer": live.chronometer,
        "countdown": live.countdown,
        "when": n.when,
    })
    .to_string()
}

/// Model roles (Qt::UserRole + n).
pub(super) const ROLES: &[&str] = &[
    "kind",
    "category",
    "deviceId",
    "deviceName",
    "key",
    "app",
    "appName",
    "title",
    "text",
    "sub",
    "when",
    "iconUrl",
    "imageUrl",
    "actions",
    "replyAction",
    "replyLabel",
    "silent",
    "ongoing",
    "replies",
    "otpCode",
    "live",
    "groupCount",
    "groupIndex",
    "groupExpanded",
    "groupSummary",
    "groupOrdinal",
    "showingAll",
];
pub(super) const USER_ROLE: i32 = 0x0100;

pub(super) fn role_value(row: &Row, role: &str) -> QVariant {
    let text = |s: &str| QVariant::from(&QString::from(s));
    let n = &row.view.notification;
    let reply = n.actions.iter().find(|a| a.reply);
    match role {
        "kind" => text(row.kind.name()),
        "category" => text(row.category.name()),
        "deviceId" => text(&row.view.device.to_string()),
        "deviceName" => text(&row.device_name),
        "key" => text(&n.key),
        "app" => text(&n.app),
        "appName" => text(&n.app_name),
        "title" => text(n.title.as_deref().unwrap_or_default()),
        "text" => text(n.text.as_deref().unwrap_or_default()),
        "sub" => text(n.sub.as_deref().unwrap_or_default()),
        "when" => QVariant::from(&(n.when as f64)),
        "iconUrl" => text(&row.icon_url),
        "imageUrl" => text(&row.image_url),
        "actions" => text(&row.actions),
        "replyAction" => text(reply.map_or("", |a| a.id.as_str())),
        "replyLabel" => text(reply.map_or("", |a| a.title.as_str())),
        "silent" => QVariant::from(&n.silent),
        "ongoing" => QVariant::from(&n.ongoing),
        "replies" => text(&row.replies),
        "otpCode" => text(&row.otp_code),
        "live" => text(&row.live),
        "groupCount" => QVariant::from(&row.group_count),
        "groupIndex" => QVariant::from(&row.group_index),
        "groupExpanded" => QVariant::from(&row.group_expanded),
        "groupSummary" => text(&row.group_summary),
        "groupOrdinal" => QVariant::from(&row.group_ordinal),
        "showingAll" => QVariant::from(&row.showing_all),
        _ => QVariant::default(),
    }
}

/// What the rows are made from, copied out of the shared state so they're
/// made after its lock is let go.
#[derive(Debug, Default)]
pub(super) struct Snapshot {
    /// Notifications whose app isn't hidden, newest first.
    pub(super) views: Vec<NotificationView>,
    device_names: HashMap<DeviceId, String>,
    icons: HashMap<String, PathBuf>,
    images: HashMap<(DeviceId, String), PathBuf>,
    replies: HashMap<(DeviceId, String), Vec<SentReply>>,
    /// Apps whose groups are expanded.
    expanded: HashSet<String>,
}

impl Snapshot {
    pub(super) fn of(s: &AppState) -> Self {
        let mut snapshot = Self::default();
        let mut apps = HashSet::new();
        for view in &s.notifications {
            let n = &view.notification;
            if s.app_rule(&n.app) == AppRule::Hidden {
                continue;
            }
            if apps.insert(n.app.as_str()) {
                if let Some(icon) = s.app_icons.get(&n.app) {
                    snapshot.icons.insert(n.app.clone(), icon.clone());
                }
                if s.is_app_expanded(&n.app) {
                    snapshot.expanded.insert(n.app.clone());
                }
            }
            snapshot
                .device_names
                .entry(view.device)
                .or_insert_with(|| s.name_of(&view.device).unwrap_or_default());
            let key = (view.device, n.key.clone());
            if let Some(image) = s.notification_images.get(&key) {
                snapshot.images.insert(key.clone(), image.clone());
            }
            if let Some(replies) = s.replies.get(&key) {
                snapshot.replies.insert(key, replies.clone());
            }
            snapshot.views.push(view.clone());
        }
        snapshot
    }
}

fn make_row(snapshot: &Snapshot, view: &NotificationView, group: Group) -> Row {
    let n = &view.notification;
    let key = (view.device, n.key.clone());
    Row::new(
        view.clone(),
        snapshot.device_names.get(&view.device).cloned().unwrap_or_default(),
        snapshot.icons.get(&n.app).map(|p| icons::file_url(p)).unwrap_or_default(),
        snapshot.images.get(&key).map(|p| icons::file_url(p)).unwrap_or_default(),
        snapshot.replies.get(&key).map(Vec::as_slice).unwrap_or_default(),
        group,
    )
}

/// How many of an opened group's notifications show before "Show all".
const SHOWN: usize = 3;

/// Which rows the feed shows.
#[derive(Debug, Default)]
pub(super) struct Filter {
    /// One phone's, or every phone's.
    pub(super) device: Option<DeviceId>,
    pub(super) category: Category,
    /// Opened groups showing all their notifications, by app.
    pub(super) show_all: HashSet<String>,
    /// The phone's default SMS app (its texts are under Messages).
    pub(super) sms_app: Option<String>,
}

/// `device`'s notifications (every phone's for `None`) in the order the feed
/// shows them: a Live Update alone, or an app's notifications newest first,
/// each where its newest notification is.
fn slots(snapshot: &Snapshot, device: Option<DeviceId>) -> Vec<Vec<&NotificationView>> {
    let mut slots: Vec<Vec<&NotificationView>> = Vec::new();
    let mut groups: HashMap<(DeviceId, &str), usize> = HashMap::new();
    for view in snapshot.views.iter().filter(|v| device.is_none_or(|d| v.device == d)) {
        if view.notification.live.is_some() {
            slots.push(vec![view]);
            continue;
        }
        match groups.entry((view.device, view.notification.app.as_str())) {
            Entry::Occupied(slot) => slots[*slot.get()].push(view),
            Entry::Vacant(slot) => {
                slot.insert(slots.len());
                slots.push(vec![view]);
            }
        }
    }
    slots
}

/// Builds the feed's rows: one per app group, under the filter, newest app
/// first. An opened group's latest few notifications follow it, then a More
/// row; a Live Update is a row of its own.
pub(super) fn build_rows(snapshot: &Snapshot, filter: &Filter) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut ordinal = 0;
    for members in slots(snapshot, filter.device) {
        let Some((lead, older)) = members.split_first() else { continue };
        let app = lead.notification.app.as_str();
        let category = category_of(app, &members, filter.sms_app.as_deref());
        if filter.category != Category::All && filter.category != category {
            continue;
        }
        let count = i32::try_from(members.len()).unwrap_or(i32::MAX);
        if lead.notification.live.is_some() {
            let group = Group { kind: Kind::Item, category, count, ordinal, ..Group::default() };
            rows.push(make_row(snapshot, lead, group));
            ordinal += 1;
            continue;
        }
        let expanded = snapshot.expanded.contains(app);
        let showing_all = expanded && filter.show_all.contains(app);
        let group = |kind, index, summary| Group {
            kind,
            category,
            count,
            index,
            expanded,
            summary,
            ordinal,
            showing_all,
        };
        rows.push(make_row(snapshot, lead, group(Kind::Group, 0, group_summary(older))));
        if expanded {
            let shown = if showing_all { members.len() } else { SHOWN.min(members.len()) };
            for (index, member) in members.iter().take(shown).enumerate() {
                let index = i32::try_from(index).unwrap_or(i32::MAX - 1) + 1;
                rows.push(make_row(snapshot, member, group(Kind::Item, index, String::new())));
            }
            let shown = i32::try_from(shown).unwrap_or(i32::MAX);
            rows.push(make_row(snapshot, lead, group(Kind::More, shown, String::new())));
        }
        ordinal += 1;
    }
    rows
}

/// How many of `device`'s notifications are under each filter: all,
/// messages, calls and apps.
pub(super) fn category_counts(
    snapshot: &Snapshot,
    device: Option<DeviceId>,
    sms_app: Option<&str>,
) -> [usize; 4] {
    let mut counts = [0; 4];
    for members in slots(snapshot, device) {
        let Some(lead) = members.first() else { continue };
        let at = match category_of(&lead.notification.app, &members, sms_app) {
            Category::Messages => 1,
            Category::Calls => 2,
            Category::All | Category::Apps => 3,
        };
        counts[0] += members.len();
        counts[at] += members.len();
    }
    counts
}

/// A collapsed group's older notifications, in brief.
fn group_summary(older: &[&NotificationView]) -> String {
    older
        .iter()
        .filter_map(|v| {
            v.notification
                .title
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .or_else(|| v.notification.text.as_deref().filter(|t| !t.trim().is_empty()))
        })
        .map(str::trim)
        .take(2)
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn key_of(row: &Row) -> (Kind, DeviceId, String) {
    let n = &row.view.notification;
    let id = if row.kind == Kind::Item { &n.key } else { &n.app };
    (row.kind, row.view.device, id.clone())
}
