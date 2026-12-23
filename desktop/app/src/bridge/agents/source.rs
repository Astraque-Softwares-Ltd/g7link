// SPDX-License-Identifier: GPL-3.0-or-later
//! Source control, pull requests, worktrees, project scripts and reviews.

use cxx_qt_lib::QString;

use super::qobject;
use crate::agents::{self, review, scripts, source};

impl qobject::Agents {
    pub fn start_worktree(
        &self,
        agent: &QString,
        folder_id: &QString,
        prompt: &QString,
        mode: &QString,
        branch: &QString,
        base: &QString,
    ) {
        let prompt = String::from(prompt);
        if prompt.trim().is_empty() {
            return;
        }
        let worktree = Some((String::from(branch).trim().to_owned(), String::from(base)));
        agents::start_thread(
            String::from(agent),
            String::from(folder_id),
            prompt,
            String::from(mode),
            worktree,
        );
    }

    pub fn worktree_branch(&self, words: &QString) -> QString {
        QString::from(&source::worktree_branch(&String::from(words)))
    }

    pub fn branch_name_ok(&self, name: &QString) -> bool {
        source::branch_name_ok(&String::from(name))
    }

    pub fn git_panel(&self, open: bool) {
        source::panel(open);
    }

    pub fn git_refresh(&self) {
        source::refresh();
    }

    pub fn git_tick(&self, path: &QString, on: bool) {
        source::tick(String::from(path), on);
    }

    pub fn git_tick_all(&self, on: bool) {
        source::tick_all(on);
    }

    pub fn git_field(&self, which: &QString, text: &QString) {
        source::field_edited(&String::from(which), String::from(text));
    }

    pub fn git_use_title(&self) {
        source::use_title();
    }

    pub fn git_use_offer(&self, which: &QString) {
        source::use_offer(&String::from(which));
    }

    pub fn git_ask(&self, purpose: &QString) {
        source::ask(&String::from(purpose));
    }

    pub fn git_commit(&self, all: bool) {
        source::commit(all);
    }

    pub fn git_reload(&self) {
        source::reload();
    }

    pub fn git_stop(&self) {
        source::stop();
    }

    pub fn git_push(&self, remote: &QString) {
        source::push(String::from(remote));
    }

    pub fn git_branch_menu(&self, open: bool) {
        source::branch_menu(open);
    }

    pub fn git_branch_query(&self, query: &QString) {
        source::branch_query(String::from(query));
    }

    pub fn git_switch(&self, branch: &QString, create: bool, carry: bool) {
        source::switch(String::from(branch).trim().to_owned(), create, carry);
    }

    pub fn git_new_branch_then_push(&self) {
        source::new_branch_then_push();
    }

    pub fn pr_form(&self, open: bool) {
        source::pr_form(open);
    }

    pub fn pr_create(&self, title: &QString, body: &QString, base: &QString, draft: bool) {
        source::pr_create(String::from(title), String::from(body), String::from(base), draft);
    }

    pub fn pr_merge_open(&self) {
        source::merge_open();
    }

    pub fn pr_merge_method(&self, method: &QString) {
        source::merge_method(&String::from(method));
    }

    pub fn pr_merge_looked(&self, on: bool) {
        source::merge_looked(on);
    }

    pub fn pr_merge_focus(&self, focused: bool) {
        source::merge_focus(focused);
    }

    pub fn pr_merge(&self, how: &QString) {
        source::merge(&String::from(how));
    }

    pub fn pr_merge_close(&self) {
        source::merge_close();
    }

    pub fn pr_ready(&self) {
        source::ready();
    }

    pub fn open_pr_url(&self, url: &QString) {
        source::open_url(String::from(url));
    }

    pub fn prs_open(&self, show: &QString, folder_id: &QString) {
        source::prs_open(&String::from(show), String::from(folder_id));
    }

    pub fn prs_close(&self) {
        source::prs_close();
    }

    pub fn prs_refresh(&self) {
        source::prs_refresh();
    }

    pub fn git_setup_read(&self, refresh: bool) {
        source::setup_read(refresh);
    }

    pub fn set_follow_remote(&self, id: &QString, on: bool) {
        source::set_follow_remote(String::from(id), on);
    }

    pub fn worktree_remove(&self, id: &QString, forget: bool) {
        source::worktree_remove(String::from(id), forget);
    }

    pub fn worktree_remove_open(&self) {
        source::worktree_remove_open();
    }

    pub fn read_bases(&self, folder_id: &QString) {
        source::read_bases(String::from(folder_id));
    }

    pub fn creating_clear(&self) {
        source::creating_clear();
    }

    pub fn quote_add(&self, first: i32, last: i32) {
        if let (Ok(first), Ok(last)) = (usize::try_from(first), usize::try_from(last)) {
            source::quote_add(first, last);
        }
    }

    pub fn quote_remove(&self, index: i32) {
        if let Ok(index) = usize::try_from(index) {
            source::quote_remove(index);
        }
    }

    pub fn diff_uncommitted(&self, path: &QString) {
        agents::diff_uncommitted(String::from(path));
    }

    pub fn run_panel(&self, open: bool) {
        scripts::panel(open);
    }

    pub fn script_run(&self, script_id: &QString) {
        scripts::run(String::from(script_id));
    }

    pub fn script_stop(&self, run: &QString) {
        scripts::stop(String::from(run));
    }

    pub fn run_select(&self, run: &QString) {
        scripts::select(String::from(run));
    }

    pub fn run_copy(&self, run: &QString) {
        scripts::copy(String::from(run));
    }

    pub fn run_quote(&self, run: &QString) {
        scripts::quote(String::from(run));
    }

    pub fn scripts_save(&self, folder_id: &QString, json: &QString) {
        scripts::save(String::from(folder_id), String::from(json));
    }

    pub fn set_phone_scripts(&self, folder_id: &QString, on: bool) {
        scripts::set_phones(String::from(folder_id), on);
    }

    pub fn pr_detail_open(&self, repo: &QString, number: i32) {
        review::open(String::from(repo), u32::try_from(number).unwrap_or(0));
    }

    pub fn pr_detail_close(&self) {
        review::close();
    }

    pub fn pr_detail_refresh(&self) {
        review::refresh();
    }

    pub fn pr_detail_file(&self, path: &QString) {
        review::file(String::from(path));
    }

    pub fn pr_ask_review(&self) {
        review::ask();
    }

    pub fn pr_review_new_thread(
        &self,
        agent: &QString,
        folder_id: &QString,
        mode: &QString,
        repo: &QString,
        number: i32,
    ) {
        let Ok(number) = u32::try_from(number) else { return };
        review::new_thread(
            String::from(agent),
            String::from(folder_id),
            String::from(mode),
            String::from(repo),
            number,
        );
    }
}
