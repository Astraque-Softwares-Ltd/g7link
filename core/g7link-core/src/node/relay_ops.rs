// SPDX-License-Identifier: MPL-2.0
//! `Node`: away mode and relays.

use iroh::Watcher;

use super::endpoint::{apply_internet_services, apply_relays};
use super::{Node, lock};
use crate::{
    Result,
    relays::{self, HomeRelay, RelayEdit, RelayEditError, RelayProbe, RelayRoute, RelaySnapshot},
    session::CLOSE_NORMAL,
};

impl Node {
    /// Whether remote / mobile data connections outside the local Wi-Fi/LAN are allowed.
    pub fn away_mode(&self) -> bool {
        self.shared.away_mode()
    }

    /// Configured relays, the endpoint's home relays and routes in use by paired devices.
    pub fn relay_snapshot(&self) -> RelaySnapshot {
        let servers = lock(&self.shared.relay_settings).servers();
        let home = self
            .shared
            .endpoint
            .home_relay_status()
            .get()
            .into_iter()
            .map(|relay| HomeRelay {
                url: relay.url().to_string(),
                connected: relay.is_connected(),
                failed: relay.last_error().is_some(),
            })
            .collect();
        let mut routes: Vec<_> = self
            .shared
            .live_sessions()
            .into_iter()
            .filter_map(|session| {
                let url = session.relay_url()?.to_string();
                let device = self
                    .shared
                    .store
                    .get_peer(&session.peer)
                    .ok()
                    .flatten()
                    .map_or_else(|| session.peer.short(), |peer| peer.info.name);
                Some(RelayRoute { device, url })
            })
            .collect();
        routes.sort_by(|a, b| a.device.cmp(&b.device).then_with(|| a.url.cmp(&b.url)));
        RelaySnapshot { servers, home, routes }
    }

    /// Saves a relay change and updates the running endpoint without restarting the node.
    pub fn edit_relay(&self, url: &str, action: RelayEdit) -> std::result::Result<(), RelayEditError> {
        let mut settings = lock(&self.shared.relay_settings);
        let mut next = settings.clone();
        next.edit(url, action)?;
        self.shared.store.save_relay_settings(&next)?;
        *settings = next;
        drop(settings);

        let shared = self.shared.clone();
        self.shared.runtime.spawn(async move {
            let _one_at_a_time = shared.away_switch.lock().await;
            if apply_relays(&shared, shared.away_mode()).await {
                shared.endpoint.network_change().await;
                shared.nudge_reconnect();
            }
        });
        Ok(())
    }

    /// Checks all listed relays on demand, even while Away mode is off.
    pub async fn check_relays(&self) -> Vec<RelayProbe> {
        let servers = lock(&self.shared.relay_settings).servers();
        #[cfg(not(target_os = "linux"))]
        let proxy = None;
        #[cfg(target_os = "linux")]
        let proxy = self.shared.relay_connector.as_ref().map(|route| route.url());
        relays::probe_servers(&self.shared.endpoint, servers, proxy).await
    }

    /// Changes the relay route and retires TCP connections on the old route.
    /// Returns false if the relay connector needs to be enabled on restart.
    #[cfg(target_os = "linux")]
    pub fn set_relay_interface(&self, name: &str) -> Result<bool> {
        crate::direct_network::validate_interface(name)?;
        let Some(connector) = &self.shared.relay_connector else { return Ok(false) };
        connector.select(name);
        let shared = self.shared.clone();
        self.shared.runtime.spawn(async move { shared.endpoint.network_change().await });
        Ok(true)
    }

    /// Enables or disables connecting over mobile data / non-LAN paths at runtime.
    pub fn set_away_mode(&self, enabled: bool) {
        let was = self.shared.away_mode.swap(enabled, std::sync::atomic::Ordering::Relaxed);
        if was != enabled {
            let shared = self.shared.clone();
            self.shared.runtime.spawn(async move { apply_internet_services(&shared).await });
        }
        if !enabled {
            for session in self.shared.live_sessions() {
                if !self.shared.is_connection_allowed(&session.conn) {
                    tracing::info!(peer = %session.peer.short(), "closing non-LAN session after disabling away_mode");
                    session.close(CLOSE_NORMAL, b"away mode disabled");
                }
            }
            // Only what's dialled changes (remember_addrs keeps LAN addresses
            // now); the stored list keeps the others for turning it back on.
            if let Ok(peers) = self.shared.store.list_peers() {
                for peer in peers {
                    self.shared.remember_addrs(&peer.id, &self.shared.known_addrs(&peer));
                }
            }
        } else {
            if let Ok(peers) = self.shared.store.list_peers() {
                for peer in peers {
                    self.shared.remember_addrs(&peer.id, &self.shared.known_addrs(&peer));
                }
            }
            self.shared.nudge_reconnect();
        }
        if was != enabled {
            let shared = self.shared.clone();
            self.shared.runtime.spawn(async move { shared.refresh_reach().await });
        }
        self.shared.refresh_all_capabilities();
    }
}
