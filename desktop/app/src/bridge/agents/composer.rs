// SPDX-License-Identifier: GPL-3.0-or-later
//! The composer: its lists, drafts, images, models, the queue and questions.

use cxx_qt_lib::{QString, QUrl};
use serde_json::json;

use super::{ascii_url, qobject};
use crate::agents;

impl qobject::Agents {
    pub fn composer_edited(&self, text: &QString, cursor: i32, typed: bool) {
        agents::composer_edited(String::from(text), cursor.max(0).unsigned_abs(), typed);
    }

    pub fn popup_move(&self, by: i32) {
        agents::popup_move(by.clamp(-1, 1));
    }

    pub fn popup_choose(&self, index: i32) -> QString {
        match agents::popup_choose(index) {
            Some(c) => {
                QString::from(&json!({ "text": c.text, "cursor": c.cursor, "action": c.action }).to_string())
            }
            None => QString::default(),
        }
    }

    pub fn popup_close(&self) {
        agents::popup_close();
    }

    pub fn history_step(&self, older: bool) -> QString {
        match agents::history_step(older) {
            Some(text) => QString::from(&json!({ "text": text }).to_string()),
            None => QString::default(),
        }
    }

    pub fn use_draft(&self) {
        agents::use_draft();
    }

    /// Only local files are passed on; the host reads them as images or refuses them.
    pub fn add_images(&self, urls: &QString) {
        let urls: Vec<String> = serde_json::from_str(&String::from(urls)).unwrap_or_default();
        let paths: Vec<String> = urls
            .iter()
            .take(g7_agents::api::MAX_IMAGES * 2)
            .filter_map(|u| QUrl::from(&QString::from(u.as_str())).to_local_file().map(|p| String::from(&p)))
            .filter(|p| !p.is_empty())
            .collect();
        if !paths.is_empty() {
            agents::add_images(paths);
        }
    }

    pub fn paste_image(&self) -> bool {
        agents::paste_image()
    }

    pub fn remove_image(&self, id: &QString) {
        agents::remove_image(String::from(id));
    }

    pub fn paste_from_menu(&self) {
        agents::paste_from_menu();
    }

    pub fn take_photo(&self, device: &QString) {
        agents::take_photo(String::from(device));
    }

    pub fn cancel_photo(&self) {
        agents::cancel_photo();
    }

    pub fn handoff(&self, device: &QString) {
        agents::handoff_to(String::from(device));
    }

    pub fn beside(&self, device: &QString, pane: &QString) {
        agents::switch_beside(String::from(device), String::from(pane));
    }

    pub fn open_server(&self, port: i32) {
        agents::open_server(port);
    }

    pub fn open_server_on(&self, port: i32, device: &QString) {
        agents::open_server_on(port, String::from(device));
    }

    pub fn reading_at(&self, item_id: &QString) {
        agents::reading_at(String::from(item_id));
    }

    pub fn new_form(&self, agent: &QString, folder: &QString) {
        agents::new_form(String::from(agent), String::from(folder));
    }

    pub fn pick(&self, new_form: bool, what: &QString, value: &QString) {
        agents::pick(new_form, &String::from(what), String::from(value));
    }

    pub fn set_follow_up(&self, word: &QString) {
        agents::set_follow_up(&String::from(word));
    }

    pub fn queue(&self, op: &QString, id: &QString, text: &QString) {
        agents::queue(&String::from(op), String::from(id), String::from(text));
    }

    pub fn implement(&self, item_id: &QString, mode: &QString) {
        agents::implement(String::from(item_id), &String::from(mode));
    }

    pub fn question_pick(&self, index: i32) {
        if let Ok(index) = usize::try_from(index) {
            agents::question_pick(index);
        }
    }

    pub fn question_secret(&self, text: &QString) {
        agents::question_secret(String::from(text));
    }

    pub fn question_step(&self, next: bool) {
        agents::question_step(next);
    }

    pub fn question_send(&self) {
        agents::question_send();
    }

    pub fn question_dismiss(&self) {
        agents::question_dismiss();
    }

    pub fn set_folder_mcp(&self, id: &QString, on: bool) {
        agents::set_folder_mcp(String::from(id), on);
    }

    pub fn set_keep_awake(&self, on: bool) {
        agents::set_keep_awake(on);
    }

    pub fn set_limit_alarm(&self, on: bool) {
        agents::set_limit_alarm(on);
    }

    pub fn composer_focus(&self, focused: bool) {
        agents::composer_focus(focused);
    }

    pub fn deny_with_message(&self, token: &QString, text: &QString) {
        agents::deny_with_message(String::from(token), String::from(text));
    }

    pub fn link_target(&self, key: &QString, index: i32) -> QString {
        let Some(link) = usize::try_from(index).ok().and_then(|i| agents::link(&String::from(key), i)) else {
            return QString::default();
        };
        let json = json!({ "href": ascii_url(&link.href), "text": link.text, "shown": link.shown });
        QString::from(&json.to_string())
    }

    pub fn open_link(&self, key: &QString, index: i32) {
        if let Some(link) = usize::try_from(index).ok().and_then(|i| agents::link(&String::from(key), i)) {
            agents::open_link(ascii_url(&link.href));
        }
    }

    pub fn set_code_colors(&self, json: &QString) {
        agents::set_code_colors(&String::from(json));
    }
}
