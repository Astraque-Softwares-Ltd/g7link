// SPDX-License-Identifier: GPL-3.0-or-later
//! What a phone asks this PC's user to allow, and the answers.

use std::pin::Pin;

use cxx_qt_lib::QString;

use super::qobject;
use crate::{core_host, state::Changes};

impl qobject::AppController {
    pub fn allow_remote_input(mut self: Pin<&mut Self>, device: &QString) {
        self.as_mut().set_device_toggle(device, &QString::from("remote_input"), true);
        core_host::host()
            .hub
            .update(|s| if s.remote_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn dismiss_remote_prompt(self: Pin<&mut Self>) {
        core_host::host()
            .hub
            .update(|s| if s.remote_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn allow_agents_prompt(mut self: Pin<&mut Self>) {
        let Some(id) = core_host::host().hub.read(|s| s.agents_prompt) else { return };
        self.as_mut().set_device_toggle(
            &QString::from(&id.to_string()),
            &QString::from(g7link_core::AGENTS_TOGGLE),
            true,
        );
        core_host::host()
            .hub
            .update(|s| if s.agents_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn dismiss_agents_prompt(self: Pin<&mut Self>) {
        core_host::host()
            .hub
            .update(|s| if s.agents_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn allow_agent_sessions_prompt(mut self: Pin<&mut Self>) {
        let Some(id) = core_host::host().hub.read(|s| s.agent_sessions_prompt) else { return };
        self.as_mut().set_device_toggle(
            &QString::from(&id.to_string()),
            &QString::from(g7link_core::AGENT_SESSIONS_TOGGLE),
            true,
        );
        core_host::host().hub.update(|s| {
            if s.agent_sessions_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE }
        });
    }

    pub fn dismiss_agent_sessions_prompt(self: Pin<&mut Self>) {
        core_host::host().hub.update(|s| {
            if s.agent_sessions_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE }
        });
    }

    pub fn allow_agent_reply_prompt(mut self: Pin<&mut Self>) {
        let Some(id) = core_host::host().hub.read(|s| s.agent_reply_prompt) else { return };
        self.as_mut().set_device_toggle(
            &QString::from(&id.to_string()),
            &QString::from(g7link_core::session_reply::TOGGLE),
            true,
        );
        core_host::host()
            .hub
            .update(|s| if s.agent_reply_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn dismiss_agent_reply_prompt(self: Pin<&mut Self>) {
        core_host::host()
            .hub
            .update(|s| if s.agent_reply_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn allow_ble_link(mut self: Pin<&mut Self>, device: &QString) {
        self.as_mut().set_device_toggle(device, &QString::from(g7link_core::BLE_LINK_TOGGLE), true);
    }

    pub fn dismiss_ble_prompt(self: Pin<&mut Self>) {
        let mut asked = None;
        core_host::host().hub.update(|s| {
            asked = s.ble_prompt.take();
            if asked.is_some() { Changes::REMOTE } else { Changes::NONE }
        });
        if let (Some(device), Some(node)) = (asked, core_host::node()) {
            node.ble_prompt_closed(device);
        }
    }

    pub fn allow_pc_mirror_once(self: Pin<&mut Self>, device: &QString) {
        let Some(id) = super::super::parse_device(device) else { return };
        if let Some(node) = core_host::node() {
            node.set_pc_mirror_session_allowed(id, true);
        }
        let mut options = None;
        core_host::host().hub.update(|s| {
            if let Some((prompt_id, opts)) = s.pc_mirror_prompt.take()
                && prompt_id == id
            {
                options = Some(opts);
            }
            Changes::REMOTE
        });
        if let Some(opts) = options {
            crate::pc_mirror::start(id, opts);
        } else {
            core_host::refresh_capabilities();
        }
    }

    pub fn allow_pc_mirror_device(mut self: Pin<&mut Self>, device: &QString) {
        let Some(id) = super::super::parse_device(device) else { return };
        self.as_mut().set_device_toggle(device, &QString::from("pc_mirror"), true);
        if let Some(node) = core_host::node() {
            node.set_pc_mirror_session_allowed(id, true);
        }
        let mut options = None;
        core_host::host().hub.update(|s| {
            if let Some((prompt_id, opts)) = s.pc_mirror_prompt.take()
                && prompt_id == id
            {
                options = Some(opts);
            }
            Changes::REMOTE
        });
        if let Some(opts) = options {
            crate::pc_mirror::start(id, opts);
        }
    }

    pub fn dismiss_pc_mirror_prompt(self: Pin<&mut Self>) {
        core_host::host()
            .hub
            .update(|s| if s.pc_mirror_prompt.take().is_some() { Changes::REMOTE } else { Changes::NONE });
    }

    pub fn stop_pc_mirror(self: Pin<&mut Self>) {
        crate::pc_mirror::stop_all();
    }
}
