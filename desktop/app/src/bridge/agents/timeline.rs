// SPDX-License-Identifier: GPL-3.0-or-later
//! `AgentTimeline`: the transcript's rows as a list model.

use std::{pin::Pin, sync::Arc};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};

use super::qobject;
use crate::agents::{self, ModelRow, Role, RoleValue, RowOp, UiUpdate};

// ---- The timeline ----

#[derive(Default)]
pub struct AgentTimelineRust {
    pub(super) count: i32,
    rows: Vec<Arc<ModelRow>>,
}

pub(super) const USER_ROLE: i32 = 0x0100;

/// The item of row `row`, or of the first row after it that has one (a
/// fold line or a group belongs to none).
pub(super) fn first_item(rows: &[Arc<ModelRow>], row: usize) -> Option<&str> {
    rows.iter().skip(row).map(|r| r.text(Role::ItemId)).find(|id| !id.is_empty())
}

pub(super) fn role_id(role: Role) -> i32 {
    USER_ROLE + role.index() as i32
}

pub(super) fn role_value(row: &ModelRow, role: Role) -> QVariant {
    match row.get(role) {
        RoleValue::Text(t) => QVariant::from(&QString::from(t.as_str())),
        RoleValue::Int(n) => QVariant::from(n),
        RoleValue::Real(n) => QVariant::from(n),
        RoleValue::Flag(b) => QVariant::from(b),
    }
}

impl cxx_qt::Initialize for qobject::AgentTimeline {
    fn initialize(self: Pin<&mut Self>) {
        let qt = self.qt_thread();
        agents::attach_ui(move || qt.queue(|object| object.apply_updates()).is_ok());
    }
}

impl qobject::AgentTimeline {
    fn apply_updates(mut self: Pin<&mut Self>) {
        let updates = agents::take_ui();
        let kept = !updates.iter().any(|update| matches!(update, UiUpdate::Reset(_)));
        if kept {
            self.as_mut().rows_changing();
        }
        for update in updates {
            match update {
                UiUpdate::Ops(ops) => {
                    for op in ops {
                        self.as_mut().apply_op(op);
                    }
                }
                UiUpdate::Reset(rows) => self.as_mut().reset(rows),
            }
        }
        let count = i32::try_from(self.rows.len()).unwrap_or(i32::MAX);
        self.as_mut().set_count(count);
        if kept {
            self.rows_settled();
        }
    }

    fn reset(mut self: Pin<&mut Self>, rows: Vec<Arc<ModelRow>>) {
        // SAFETY: begin/end are balanced and the rows change between them.
        unsafe {
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().rows = rows;
            self.as_mut().end_reset_model();
        }
    }

    /// One change, with paired begin/end notifications and the exact roles.
    /// The changes were made against these rows; one out of range (which
    /// can't happen) is skipped rather than break the model.
    fn apply_op(mut self: Pin<&mut Self>, op: RowOp) {
        let root = QModelIndex::default();
        let len = self.rows.len();
        match op {
            RowOp::Remove { at, count } => {
                if count == 0 || at + count > len {
                    return;
                }
                // SAFETY: rows at..at+count exist; begin/end are balanced.
                unsafe {
                    self.as_mut().begin_remove_rows(&root, at as i32, (at + count - 1) as i32);
                    self.as_mut().rust_mut().rows.drain(at..at + count);
                    self.as_mut().end_remove_rows();
                }
            }
            RowOp::Insert { at, rows } => {
                if rows.is_empty() || at > len {
                    return;
                }
                let last = (at + rows.len() - 1) as i32;
                // SAFETY: at <= len; begin/end are balanced.
                unsafe {
                    self.as_mut().begin_insert_rows(&root, at as i32, last);
                    self.as_mut().rust_mut().rows.splice(at..at, rows);
                    self.as_mut().end_insert_rows();
                }
            }
            RowOp::Change { at, row, roles } => {
                if at >= len {
                    return;
                }
                self.as_mut().rust_mut().rows[at] = row;
                let index = self.index(at as i32, 0, &root);
                let mut ids = QList::<i32>::default();
                for role in roles {
                    ids.append(role_id(role));
                }
                self.as_mut().data_changed(&index, &index, &ids);
            }
        }
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let row = usize::try_from(index.row()).ok().and_then(|r| self.rows.get(r));
        let role = usize::try_from(role - USER_ROLE).ok().and_then(|r| Role::ALL.get(r));
        match (row, role) {
            (Some(row), Some(role)) => role_value(row, *role),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        for role in Role::ALL {
            roles.insert(role_id(role), QByteArray::from(role.name()));
        }
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rows.len()).unwrap_or(i32::MAX)
    }

    pub fn row_of_key(&self, key: &QString) -> i32 {
        let key = String::from(key);
        self.rows.iter().position(|r| r.key() == key).map_or(-1, |i| i as i32)
    }

    pub fn row_of_item(&self, item_id: &QString) -> i32 {
        let item_id = String::from(item_id);
        self.rows.iter().position(|r| r.text(Role::ItemId) == item_id).map_or(-1, |i| i as i32)
    }

    pub fn item_id_at(&self, row: i32) -> QString {
        let Ok(row) = usize::try_from(row) else { return QString::default() };
        first_item(&self.rows, row).map(QString::from).unwrap_or_default()
    }

    pub fn key_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|row| self.rows.get(row))
            .map(|r| QString::from(r.key()))
            .unwrap_or_default()
    }
}
