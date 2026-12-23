// SPDX-License-Identifier: GPL-3.0-or-later
//! The side panels, shelves, search, bringing in sessions, the diff and
//! rewind.

use cxx_qt_lib::QString;

use super::qobject;
use crate::agents;

impl qobject::Agents {
    pub fn hide_list(&self, hidden: bool) {
        agents::set_panels(Some(hidden), None, None);
    }

    pub fn hide_inspector(&self, hidden: bool) {
        agents::set_panels(None, Some(hidden), None);
    }

    pub fn hide_nav(&self, hidden: bool) {
        agents::set_panels(None, None, Some(hidden));
    }

    pub fn show_shelf(&self, shelf: &QString) {
        agents::show_shelf(&String::from(shelf));
    }

    pub fn mark(&self, ids: &QString, what: &QString, until_ms: f64) {
        let ids: Vec<String> = serde_json::from_str(&String::from(ids)).unwrap_or_default();
        // A time from the page: whole milliseconds, never negative.
        let until = if until_ms.is_finite() && until_ms > 0.0 { until_ms as u64 } else { 0 };
        agents::mark(ids, &String::from(what), until);
    }

    pub fn rename(&self, id: &QString, title: &QString) {
        agents::rename(String::from(id), String::from(title));
    }

    pub fn search_threads(&self, query: &QString, archived: bool) {
        agents::search(String::from(query), archived);
    }

    pub fn open_hit(&self, thread: &QString, seq: &QString) {
        let seq = String::from(seq).parse().unwrap_or(0);
        agents::open_hit(String::from(thread), seq);
    }

    pub fn import_open(&self) {
        agents::import_open();
    }

    pub fn import_close(&self) {
        agents::import_close();
    }

    pub fn import_query(&self, query: &QString) {
        agents::import_query(String::from(query));
    }

    pub fn import_agent(&self, agent: &QString) {
        agents::import_agent(&String::from(agent));
    }

    pub fn import_more(&self) {
        agents::import_more();
    }

    pub fn import_pick(&self, id: &QString) {
        agents::import_pick(String::from(id));
    }

    pub fn import_pick_group(&self, key: &QString) {
        agents::import_pick_group(String::from(key));
    }

    pub fn import_clear(&self) {
        agents::import_clear();
    }

    pub fn import_start(&self, only: &QString) {
        agents::import_start(String::from(only));
    }

    pub fn import_cancel(&self) {
        agents::import_cancel();
    }

    pub fn preview_open(&self, id: &QString) {
        agents::preview_open(String::from(id));
    }

    pub fn preview_close(&self) {
        agents::preview_close();
    }

    pub fn diff_open(&self, turn: i32, path: &QString) {
        if let Ok(turn) = u32::try_from(turn) {
            agents::diff_open(turn, String::from(path));
        }
    }

    pub fn diff_scope(&self, scope: &QString) {
        agents::diff_scope(&String::from(scope));
    }

    pub fn diff_select(&self, index: i32) {
        if let Ok(index) = usize::try_from(index) {
            agents::diff_select(index);
        }
    }

    pub fn diff_step(&self, by: i32) {
        agents::diff_step(by);
    }

    pub fn diff_close(&self) {
        agents::diff_close();
    }

    pub fn rewind_open(&self, turn: i32) {
        if let Ok(turn) = u32::try_from(turn) {
            agents::rewind_open(turn);
        }
    }

    pub fn rewind_choose(&self, choice: &QString) {
        agents::rewind_choose(&String::from(choice));
    }

    pub fn rewind_later(&self, on: bool) {
        agents::rewind_later(on);
    }

    pub fn rewind_focus(&self, focused: bool) {
        agents::rewind_focus(focused);
    }

    pub fn rewind_apply(&self, how: &QString) {
        agents::rewind_apply(&String::from(how));
    }

    pub fn rewind_close(&self) {
        agents::rewind_close();
    }

    pub fn edit_from_here(&self, turn: i32) {
        if let Ok(turn) = u32::try_from(turn) {
            agents::edit_from_here(turn);
        }
    }

    pub fn undo_rewind(&self) {
        agents::undo_rewind();
    }

    pub fn fork_turn(&self, turn: i32) {
        if let Ok(turn) = u32::try_from(turn) {
            agents::fork_turn(turn);
        }
    }

    pub fn set_folder_checkpoints(&self, id: &QString, on: bool) {
        agents::set_folder_checkpoints(String::from(id), on);
    }

    pub fn store_info(&self) {
        agents::store_info();
    }
}
