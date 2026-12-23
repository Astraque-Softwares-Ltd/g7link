// SPDX-License-Identifier: GPL-3.0-or-later
//! The page and its threads: refreshing the properties, the host, folders,
//! opening, sending and copying.

use std::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QString, QUrl};

use super::qobject;
use crate::agents;

impl qobject::Agents {
    pub(super) fn refresh_view(mut self: Pin<&mut Self>) {
        let view = agents::view();
        let last = self.rust().last.clone();
        if last.as_ref() == Some(&view) {
            return;
        }
        let differs = |f: fn(&agents::View) -> &String| last.as_ref().is_none_or(|l| f(l) != f(&view));
        if differs(|v| &v.status) {
            self.as_mut().set_status(QString::from(&view.status));
        }
        if differs(|v| &v.setup) {
            self.as_mut().set_setup(QString::from(&view.setup));
        }
        if differs(|v| &v.threads) {
            self.as_mut().set_threads(QString::from(&view.threads));
        }
        if differs(|v| &v.sessions) {
            self.as_mut().set_sessions(QString::from(&view.sessions));
        }
        if differs(|v| &v.open_kind) {
            self.as_mut().set_open_kind(QString::from(&view.open_kind));
        }
        if differs(|v| &v.open_id) {
            self.as_mut().set_open_id(QString::from(&view.open_id));
        }
        if differs(|v| &v.open_info) {
            self.as_mut().set_open_info(QString::from(&view.open_info));
        }
        if differs(|v| &v.ask) {
            self.as_mut().set_ask(QString::from(&view.ask));
        }
        if differs(|v| &v.steps) {
            self.as_mut().set_steps(QString::from(&view.steps));
        }
        if differs(|v| &v.changes) {
            self.as_mut().set_changes(QString::from(&view.changes));
        }
        if differs(|v| &v.question) {
            self.as_mut().set_question(QString::from(&view.question));
        }
        if differs(|v| &v.composer) {
            self.as_mut().set_composer(QString::from(&view.composer));
        }
        if differs(|v| &v.popup) {
            self.as_mut().set_popup(QString::from(&view.popup));
        }
        if differs(|v| &v.composer_set) {
            self.as_mut().set_composer_set(QString::from(&view.composer_set));
        }
        if differs(|v| &v.new_picker) {
            self.as_mut().set_new_picker(QString::from(&view.new_picker));
        }
        if differs(|v| &v.places) {
            self.as_mut().set_places(QString::from(&view.places));
        }
        if differs(|v| &v.folder_prompt) {
            self.as_mut().set_folder_prompt(QString::from(&view.folder_prompt));
        }
        if differs(|v| &v.shelf) {
            self.as_mut().set_shelf(QString::from(&view.shelf));
        }
        if differs(|v| &v.search) {
            self.as_mut().set_search(QString::from(&view.search));
        }
        if differs(|v| &v.import) {
            self.as_mut().set_bring_in(QString::from(&view.import));
        }
        if differs(|v| &v.diff) {
            self.as_mut().set_diff(QString::from(&view.diff));
        }
        if differs(|v| &v.rewind) {
            self.as_mut().set_rewind(QString::from(&view.rewind));
        }
        if differs(|v| &v.focus) {
            self.as_mut().set_focus(QString::from(&view.focus));
        }
        if differs(|v| &v.git) {
            self.as_mut().set_git(QString::from(&view.git));
        }
        if differs(|v| &v.prs) {
            self.as_mut().set_prs(QString::from(&view.prs));
        }
        if differs(|v| &v.git_setup) {
            self.as_mut().set_git_setup(QString::from(&view.git_setup));
        }
        if differs(|v| &v.runs) {
            self.as_mut().set_runs(QString::from(&view.runs));
        }
        if differs(|v| &v.pr_detail) {
            self.as_mut().set_pr_detail(QString::from(&view.pr_detail));
        }
        if differs(|v| &v.export_path) {
            let url = if view.export_path.is_empty() {
                QString::default()
            } else {
                QUrl::from_local_file(&QString::from(&view.export_path)).to_qstring()
            };
            self.as_mut().set_export_file(url);
        }
        self.as_mut().set_needs_you(view.needs_you);
        self.as_mut().set_asks_waiting(view.asks_waiting);
        self.as_mut().set_outdated(view.outdated);
        self.as_mut().set_sessions_unsupported(view.sessions_unsupported);
        self.as_mut().set_can_say_why(view.can_say_why);
        self.as_mut().set_list_hidden(view.list_hidden);
        self.as_mut().set_inspector_hidden(view.inspector_hidden);
        self.as_mut().set_nav_hidden(view.nav_hidden);
        self.as_mut().set_more(view.more);
        self.as_mut().set_loading(view.loading);
        self.as_mut().set_busy(view.busy);
        self.as_mut().rust_mut().last = Some(view);
    }

    pub fn page_visible(&self, visible: bool) {
        agents::page_visible(visible);
    }

    pub fn window_active(&self, active: bool) {
        agents::window_active(active);
    }

    pub fn start_host(&self) {
        agents::start_host();
    }

    pub fn restart_host(&self) {
        agents::restart_host();
    }

    pub fn refresh(&self) {
        agents::refresh();
    }

    pub fn add_folder(&self, path: &QString) {
        let path = String::from(path);
        if !path.is_empty() {
            agents::add_folder(path);
        }
    }

    pub fn remove_folder(&self, id: &QString) {
        agents::remove_folder(String::from(id));
    }

    pub fn add_folder_and_continue(&self, path: &QString, session_id: &QString) {
        let path = String::from(path);
        if !path.is_empty() {
            agents::add_folder_and_continue(path, String::from(session_id));
        }
    }

    pub fn add_folder_for_new_thread(&self, path: &QString) {
        let path = String::from(path);
        if !path.is_empty() {
            agents::new_thread::add_folder(path);
        }
    }

    pub fn read_places(&self, place: &QString, offset: i32) {
        agents::new_thread::places(String::from(place), usize::try_from(offset).unwrap_or(0));
    }

    pub fn add_place(&self, place: &QString) {
        agents::new_thread::add_place(String::from(place));
    }

    pub fn folder_prompt_answer(&self, allow: bool) {
        agents::folder_prompt_answer(allow);
    }

    pub fn set_following(&self, on: bool) {
        agents::set_following(on);
    }

    pub fn open_thread(&self, id: &QString) {
        agents::open_thread(String::from(id));
    }

    pub fn open_session(&self, id: &QString) {
        agents::open_session(String::from(id));
    }

    pub fn close(&self) {
        agents::close();
    }

    pub fn start(&self, agent: &QString, folder_id: &QString, prompt: &QString, mode: &QString) {
        let prompt = String::from(prompt);
        if prompt.trim().is_empty() {
            return;
        }
        agents::start_thread(String::from(agent), String::from(folder_id), prompt, String::from(mode), None);
    }

    pub fn send(&self, text: &QString, other: bool) {
        agents::send(String::from(text), other);
    }

    pub fn stop(&self) {
        agents::stop_thread();
    }

    pub fn answer(&self, token: &QString, decision: &QString) {
        agents::answer(String::from(token), &String::from(decision));
    }

    pub fn delete_thread(&self, id: &QString) {
        agents::delete_thread(String::from(id), false);
    }

    pub fn delete_thread_with(&self, id: &QString, remove_worktree: bool) {
        agents::delete_thread(String::from(id), remove_worktree);
    }

    pub fn open_in_terminal(&self) {
        agents::open_in_terminal();
    }

    pub fn load_earlier(&self) {
        agents::load_earlier();
    }

    pub fn continue_session(&self, id: &QString) {
        agents::continue_session(String::from(id));
    }

    /// The button that asked says "Copied" itself.
    pub fn copy(&self, text: &QString) {
        agents::copy(String::from(text));
    }

    pub fn copy_markdown(&self) {
        agents::copy_markdown();
    }

    pub fn export_markdown(&self) {
        agents::export_markdown();
    }

    pub fn save_export(&self, url: &QString) {
        match QUrl::from(url).to_local_file().map(|p| String::from(&p)).filter(|p| !p.is_empty()) {
            Some(path) => agents::save_export(path.into()),
            None => agents::drop_export(),
        }
    }

    pub fn drop_export(&self) {
        agents::drop_export();
    }

    pub fn toggle(&self, key: &QString) {
        agents::toggle(String::from(key));
    }

    pub fn toggle_wrap(&self, key: &QString) {
        agents::toggle_wrap(String::from(key));
    }

    pub fn copy_text(&self, key: &QString) -> bool {
        match agents::copy_text(&String::from(key)) {
            Some(text) => {
                agents::copy(text);
                true
            }
            None => false,
        }
    }
}
