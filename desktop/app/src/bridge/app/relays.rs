// SPDX-License-Identifier: GPL-3.0-or-later
//! The relays of one's own in Settings: edited, picked by network and checked.

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use super::qobject;
use crate::core_host;

impl qobject::AppController {
    pub fn relay_snapshot(&self) -> QString {
        let json = core_host::node().and_then(|node| serde_json::to_string(&node.relay_snapshot()).ok());
        QString::from(json.as_deref().unwrap_or("null"))
    }

    pub fn edit_relay(&self, url: &QString, action: &QString) -> QString {
        use g7link_core::relays::{RelayEdit, RelayEditError};
        let Some(node) = core_host::node() else {
            return QString::from("unavailable");
        };
        let action = match action.to_string().as_str() {
            "add" => RelayEdit::Add,
            "enable" => RelayEdit::Enable,
            "disable" => RelayEdit::Disable,
            "remove" => RelayEdit::Remove,
            _ => return QString::from("failed"),
        };
        match node.edit_relay(&url.to_string(), action) {
            Ok(()) => QString::default(),
            Err(RelayEditError::InvalidAddress) => QString::from("invalid"),
            Err(RelayEditError::Duplicate) => QString::from("duplicate"),
            Err(RelayEditError::Limit) => QString::from("limit"),
            Err(err) => {
                tracing::warn!(%err, "can't save relay settings");
                QString::from("failed")
            }
        }
    }

    pub fn network_interfaces(&self) -> QString {
        let interfaces = g7link_core::direct_network::network_interfaces();
        let json = serde_json::to_string(&interfaces).ok();
        QString::from(json.as_deref().unwrap_or("[]"))
    }

    pub fn select_relay_interface(self: Pin<&mut Self>, name: &QString) -> QString {
        let Some(node) = core_host::node() else { return QString::from("failed") };
        match node.set_relay_interface(&name.to_string()) {
            Ok(true) => {
                self.start_relay_check(node);
                QString::from("applied")
            }
            Ok(false) => QString::from("restart"),
            Err(error) => {
                tracing::warn!(%error, "could not select relay network interface");
                QString::from("failed")
            }
        }
    }

    pub fn check_relays(self: Pin<&mut Self>) {
        if *self.relay_check_busy() {
            return;
        }
        let Some(node) = core_host::node() else { return };
        self.start_relay_check(node);
    }

    fn start_relay_check(mut self: Pin<&mut Self>, node: g7link_core::Node) {
        if let Some(task) = self.as_mut().rust_mut().relay_check_task.take() {
            task.abort();
        }
        let generation = self.rust().relay_check_generation.wrapping_add(1);
        self.as_mut().rust_mut().relay_check_generation = generation;
        self.as_mut().set_relay_probes(QString::default());
        self.as_mut().set_relay_check_busy(true);
        let qt = self.qt_thread();
        let task = core_host::host().runtime.spawn(async move {
            let results = serde_json::to_string(&node.check_relays().await).unwrap_or_default();
            let _ = qt.queue(move |mut object| {
                if object.rust().relay_check_generation != generation {
                    return;
                }
                object.as_mut().set_relay_probes(QString::from(&results));
                object.as_mut().set_relay_check_busy(false);
            });
        });
        self.as_mut().rust_mut().relay_check_task = Some(task.abort_handle());
    }
}
