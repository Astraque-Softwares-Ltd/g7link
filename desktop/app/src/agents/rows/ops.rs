// SPDX-License-Identifier: GPL-3.0-or-later
//! The changes between two lists of rows, by key.

use std::{collections::HashSet, sync::Arc};

use super::{ModelRow, Role};

// ---- Changes by key ----

/// One change to the model, applied in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RowOp {
    Remove { at: usize, count: usize },
    Insert { at: usize, rows: Vec<Arc<ModelRow>> },
    Change { at: usize, row: Arc<ModelRow>, roles: Vec<Role> },
}

/// The changes that turn `old` into `new`, matching rows by key: rows whose
/// key is gone are removed, new keys inserted where they go, and a row with
/// the same key changed in the roles that differ. A text that grows changes
/// only its last block and may add rows after it.
pub(crate) fn row_ops(old: &[Arc<ModelRow>], new: &[Arc<ModelRow>]) -> Vec<RowOp> {
    let new_keys: HashSet<&str> = new.iter().map(|r| r.key()).collect();
    let mut model: Vec<Arc<ModelRow>> = old.to_vec();
    let mut ops = Vec::new();
    // Rows that went, the last run first so earlier indexes hold.
    let mut i = model.len();
    while i > 0 {
        if new_keys.contains(model[i - 1].key()) {
            i -= 1;
            continue;
        }
        let end = i;
        while i > 0 && !new_keys.contains(model[i - 1].key()) {
            i -= 1;
        }
        model.drain(i..end);
        ops.push(RowOp::Remove { at: i, count: end - i });
    }
    let mut present: HashSet<String> = model.iter().map(|r| r.key().to_owned()).collect();
    let mut i = 0;
    while i < new.len() {
        let key = new[i].key();
        if model.get(i).is_some_and(|r| r.key() == key) {
            if !Arc::ptr_eq(&model[i], &new[i]) {
                let roles = new[i].changed_roles(&model[i]);
                if !roles.is_empty() {
                    ops.push(RowOp::Change { at: i, row: new[i].clone(), roles });
                }
                model[i] = new[i].clone();
            }
            i += 1;
            continue;
        }
        if present.contains(key)
            && let Some(pos) = model[i..].iter().position(|r| r.key() == key)
        {
            // What's before it here comes later in the new rows: it goes now
            // and is inserted again where it belongs.
            for r in &model[i..i + pos] {
                present.remove(r.key());
            }
            model.drain(i..i + pos);
            ops.push(RowOp::Remove { at: i, count: pos });
            continue;
        }
        let start = i;
        i += 1;
        while i < new.len() && !present.contains(new[i].key()) {
            i += 1;
        }
        let rows = new[start..i].to_vec();
        for r in &rows {
            present.insert(r.key().to_owned());
        }
        model.splice(start..start, rows.iter().cloned());
        ops.push(RowOp::Insert { at: start, rows });
    }
    if model.len() > new.len() {
        ops.push(RowOp::Remove { at: new.len(), count: model.len() - new.len() });
    }
    ops
}

/// `ops` applied to `rows`, as the model applies them.
#[cfg(test)]
pub(crate) fn apply_ops(rows: &mut Vec<Arc<ModelRow>>, ops: Vec<RowOp>) {
    for op in ops {
        match op {
            RowOp::Remove { at, count } => {
                let end = (at + count).min(rows.len());
                rows.drain(at.min(end)..end);
            }
            RowOp::Insert { at, rows: new } => {
                let at = at.min(rows.len());
                rows.splice(at..at, new);
            }
            RowOp::Change { at, row, .. } => {
                if let Some(r) = rows.get_mut(at) {
                    *r = row;
                }
            }
        }
    }
}
