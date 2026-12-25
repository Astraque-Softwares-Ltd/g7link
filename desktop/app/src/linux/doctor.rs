// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::process::Command;

mod firewall;
mod networks;
mod own_cards;
#[cfg(test)]
mod tests;
mod tools;

pub use firewall::{
    Firewall, TailnetFirewall, firewall, firewall_state, fix_firewall, fix_firewall_tailnet, tailnet_firewall,
};
pub use networks::{adapters, networks};
pub use own_cards::{CardClash, card_clash, fix_card_clash};
pub use tools::{linux_checks, missing_tools};

pub const DEFAULT_PORT: u16 = g7link_core::reach::DEFAULT_PORT;
pub const MDNS_PORT: u16 = 5353;

/// The UDP port the node listens on: the node's own word, else the port file
/// it saved, else the default.
pub fn active_node_port() -> u16 {
    if let Some(port) = crate::core_host::node().and_then(|n| n.listen_port()).filter(|&p| p > 0) {
        return port;
    }
    let port_file = crate::core_host::host().data_dir.join("port");
    fs::read_to_string(port_file).ok().and_then(|s| parse_port_file(&s)).unwrap_or(DEFAULT_PORT)
}

/// The IPv4 port from the node's port file, "`<v4>`" or "`<v4> <v6>`".
pub fn parse_port_file(content: &str) -> Option<u16> {
    content.split_whitespace().next()?.parse::<u16>().ok().filter(|&p| p > 0)
}

pub fn open_firewall_settings() -> bool {
    Command::new("gufw")
        .spawn()
        .or_else(|_| Command::new("firewall-config").spawn())
        .or_else(|_| Command::new("plasma-firewall").spawn())
        .or_else(|_| Command::new("gnome-control-center").arg("network").spawn())
        .is_ok()
}

pub fn open_network_settings() -> bool {
    Command::new("nm-connection-editor")
        .spawn()
        .or_else(|_| Command::new("gnome-control-center").arg("network").spawn())
        .or_else(|_| Command::new("gnome-control-center").arg("wifi").spawn())
        .or_else(|_| Command::new("plasma-nm").spawn())
        .or_else(|_| Command::new("systemsettings").arg("kcm_networkmanagement").spawn())
        .is_ok()
}
