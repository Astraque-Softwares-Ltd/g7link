// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux Wi-Fi scan and connection helper for Instant Hotspot via NetworkManager (`nmcli`).

use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InRange {
    pub profile: String,
    pub connectable: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    NotInRange,
    InRange,
    Connected,
}

pub fn unescape_nmcli(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(':') => out.push(':'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn tidy(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| !n.trim().is_empty());
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    names.dedup();
    names
}

fn parse_saved_profiles(stdout: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in stdout.lines() {
        // Format from `nmcli -t -f TYPE,NAME connection show`:
        // 802-11-wireless:MyHotspot
        if let Some((kind, name)) = line.split_once(':')
            && (kind == "802-11-wireless" || kind == "wifi")
        {
            let unescaped = unescape_nmcli(name);
            let trimmed = unescaped.trim();
            if !trimmed.is_empty() {
                names.push(trimmed.to_string());
            }
        }
    }
    tidy(names)
}

pub fn saved_networks() -> Vec<String> {
    let Ok(out) = Command::new("nmcli").args(["-t", "-f", "TYPE,NAME", "connection", "show"]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_saved_profiles(&String::from_utf8_lossy(&out.stdout))
}

pub fn scan() {
    let _ = Command::new("nmcli").args(["device", "wifi", "rescan"]).output();
}

fn parse_in_range(stdout: &str) -> Vec<InRange> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        // Format from `nmcli -t -f ACTIVE,SSID device wifi list`:
        // yes:MyHotspot
        if let Some((active, raw_ssid)) = line.split_once(':') {
            let unescaped = unescape_nmcli(raw_ssid);
            let ssid = unescaped.trim();
            if !ssid.is_empty() {
                out.push(InRange {
                    profile: ssid.to_string(),
                    connectable: true,
                    connected: active.trim() == "yes",
                });
            }
        }
    }
    out
}

fn reach_in(networks: &[InRange], profile: &str) -> Reach {
    let mine = networks.iter().filter(|n| n.profile == profile);
    if mine.clone().any(|n| n.connected) {
        Reach::Connected
    } else if mine.clone().any(|n| n.connectable) {
        Reach::InRange
    } else {
        Reach::NotInRange
    }
}

pub fn reach(profile: &str) -> Reach {
    let Ok(out) = Command::new("nmcli").args(["-t", "-f", "ACTIVE,SSID", "device", "wifi", "list"]).output()
    else {
        return Reach::NotInRange;
    };
    if !out.status.success() {
        return Reach::NotInRange;
    }
    let networks = parse_in_range(&String::from_utf8_lossy(&out.stdout));
    reach_in(&networks, profile)
}

pub fn connect(profile: &str) -> Result<(), String> {
    let trimmed = profile.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.chars().any(char::is_control) {
        return Err("invalid Wi-Fi profile name".into());
    }
    let out = Command::new("nmcli")
        .args(["connection", "up", "id", trimmed])
        .output()
        .map_err(|e| format!("failed to run nmcli: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("nmcli exited with {}", out.status)
        })
    }
}

/// How much of the internet the PC reaches, as NetworkManager last checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connectivity {
    Full,
    /// Online, but behind a sign-in page.
    Portal,
    /// A network without the internet.
    Limited,
    None,
    /// NetworkManager isn't there, or doesn't check.
    Unknown,
}

fn parse_connectivity(stdout: &str) -> Connectivity {
    match stdout.trim() {
        "full" => Connectivity::Full,
        "portal" => Connectivity::Portal,
        "limited" => Connectivity::Limited,
        "none" => Connectivity::None,
        _ => Connectivity::Unknown,
    }
}

/// The PC's connectivity, without asking NetworkManager to check again.
pub fn connectivity() -> Connectivity {
    match Command::new("nmcli").args(["-t", "-f", "CONNECTIVITY", "general"]).output() {
        Ok(out) if out.status.success() => parse_connectivity(&String::from_utf8_lossy(&out.stdout)),
        _ => Connectivity::Unknown,
    }
}

/// The most of an answer from the check address that's read.
const MAX_ANSWER: usize = 4096;

/// The address NetworkManager itself asks to see whether there's internet.
fn check_address() -> Option<String> {
    const NM: &str = "org.freedesktop.NetworkManager";
    let address: String = super::with_system_bus(|conn| {
        zbus::blocking::Proxy::new(conn, NM, "/org/freedesktop/NetworkManager", NM)?
            .get_property("ConnectivityCheckUri")
    })?;
    is_check_address(&address).then_some(address)
}

fn is_check_address(address: &str) -> bool {
    let web = address.strip_prefix("http://").or_else(|| address.strip_prefix("https://"));
    web.is_some_and(|rest| !rest.is_empty())
        && address.len() <= 2048
        && address.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether `answer`, headers and body, comes from the check address and not from a sign-in page in
/// its place, which redirects or answers with a web page.
fn is_from_the_internet(answer: &str) -> bool {
    let (headers, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let mut lines = headers.lines();
    let status = lines.next().and_then(|line| line.split_whitespace().nth(1));
    let online = lines.filter_map(|line| line.split_once(':')).any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("x-networkmanager-status")
            && value.trim().eq_ignore_ascii_case("online")
    });
    let body = body.trim();
    match status {
        Some("204") => true,
        Some("200") => online || (!body.is_empty() && body.len() <= 64 && !body.contains('<')),
        _ => false,
    }
}

/// Asks the internet itself, at the address NetworkManager checks. `None`: there's no such address,
/// or no `curl` to ask with. Takes up to 8 seconds.
pub fn internet_answers() -> Option<bool> {
    let address = check_address()?;
    let max = MAX_ANSWER.to_string();
    let out = Command::new("curl")
        .args(["-s", "-i", "--proto", "=http,https", "--connect-timeout", "5", "--max-time", "8"])
        .args(["--max-filesize", &max, "--", &address])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let answer = &out.stdout[..out.stdout.len().min(MAX_ANSWER)];
    Some(out.status.success() && is_from_the_internet(&String::from_utf8_lossy(answer)))
}

/// The Wi-Fi networks in range, from NetworkManager's last scan unless `rescan`.
pub fn in_range(rescan: bool) -> Vec<InRange> {
    let mode = if rescan { "yes" } else { "no" };
    let args = ["-t", "-f", "ACTIVE,SSID", "device", "wifi", "list", "--rescan", mode];
    let Ok(out) = Command::new("nmcli").args(args).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_in_range(&String::from_utf8_lossy(&out.stdout))
}

/// The Wi-Fi network the PC is on, if any.
pub fn active_network() -> Option<String> {
    in_range(false).into_iter().find(|n| n.connected).map(|n| n.profile)
}

fn parse_wifi_device(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        // Format from `nmcli -t -f DEVICE,TYPE,STATE device`: wlp2s0:wifi:connected
        let mut fields = line.splitn(3, ':');
        let (device, kind, state) = (fields.next()?, fields.next()?, fields.next()?);
        let safe = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let plain = !device.is_empty() && device.chars().all(safe) && device != "." && device != "..";
        (kind == "wifi" && state == "connected" && plain).then(|| device.to_owned())
    })
}

fn parse_has_wifi(stdout: &str) -> bool {
    stdout.lines().any(|line| matches!(line.split_once(':'), Some(("wifi", state)) if state != "unmanaged"))
}

/// Whether the PC has a Wi-Fi card that NetworkManager can use.
pub fn has_wifi() -> bool {
    match Command::new("nmcli").args(["-t", "-f", "TYPE,STATE", "device"]).output() {
        Ok(out) if out.status.success() => parse_has_wifi(&String::from_utf8_lossy(&out.stdout)),
        _ => false,
    }
}

/// Bytes the connected Wi-Fi interface has received and sent since it came up.
pub fn wifi_bytes() -> Option<u64> {
    let out = Command::new("nmcli").args(["-t", "-f", "DEVICE,TYPE,STATE", "device"]).output().ok()?;
    let device = parse_wifi_device(&String::from_utf8_lossy(&out.stdout))?;
    let read = |what: &str| -> Option<u64> {
        let path = format!("/sys/class/net/{device}/statistics/{what}");
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    };
    Some(read("rx_bytes")?.saturating_add(read("tx_bytes")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_check_address_itself_counts_as_the_internet() {
        assert!(is_from_the_internet("HTTP/1.1 204 No Content\r\nx-networkmanager-status: online\r\n\r\n"));
        assert!(is_from_the_internet("HTTP/2 200 \r\nX-NetworkManager-Status: online\r\n\r\n"));
        assert!(is_from_the_internet("HTTP/1.1 200 OK\r\nServer: x\r\n\r\nNetworkManager is online\n"));
        // A sign-in page, by redirect or in place of the answer.
        assert!(!is_from_the_internet("HTTP/1.1 302 Found\r\nLocation: http://login.example/\r\n\r\n"));
        assert!(!is_from_the_internet("HTTP/1.1 200 OK\r\n\r\n<html>Sign in</html>"));
        assert!(!is_from_the_internet("HTTP/1.1 200 OK\r\n\r\n"));
        assert!(!is_from_the_internet("HTTP/1.1 503 Service Unavailable\r\n\r\nbusy"));
        assert!(!is_from_the_internet(""));

        assert!(is_check_address("http://connectivity-check.example/"));
        for bad in ["", "http://", "file:///etc/passwd", "-o/tmp/x", "http://a b/", "http://a/\n"] {
            assert!(!is_check_address(bad), "{bad:?}");
        }
    }

    #[test]
    fn reads_connectivity_and_the_connected_wifi_device() {
        assert_eq!(parse_connectivity("full\n"), Connectivity::Full);
        assert_eq!(parse_connectivity("limited"), Connectivity::Limited);
        assert_eq!(parse_connectivity("none"), Connectivity::None);
        assert_eq!(parse_connectivity("portal"), Connectivity::Portal);
        assert_eq!(parse_connectivity(""), Connectivity::Unknown);

        let devices = concat!(
            "lo:loopback:connected (externally)\n",
            "p2p-dev-wlp2s0:wifi-p2p:disconnected\n",
            "wlp2s0:wifi:connected\n",
        );
        assert_eq!(parse_wifi_device(devices).as_deref(), Some("wlp2s0"));
        assert_eq!(parse_wifi_device("wlp2s0:wifi:disconnected\n"), None);
        // A name that could leave the statistics folder is never used.
        assert_eq!(parse_wifi_device("../x:wifi:connected\n"), None);
    }

    #[test]
    fn a_pc_has_wifi_only_with_a_card_it_can_use() {
        assert!(parse_has_wifi("ethernet:connected\nwifi:disconnected\n"));
        // Turned off, it can be turned on.
        assert!(parse_has_wifi("wifi:unavailable\n"));
        assert!(!parse_has_wifi(
            "ethernet:connected\nwifi-p2p:disconnected\nloopback:connected (externally)\n"
        ));
        assert!(!parse_has_wifi("wifi:unmanaged\n"));
        assert!(!parse_has_wifi(""));
    }

    #[test]
    fn parses_and_tidies_saved_wifi_profiles() {
        let sample =
            "802-11-wireless:Pixel 9a\n802-3-ethernet:Wired connection 1\nwifi:home\nwifi:Home\nwifi:home\n";
        let names = parse_saved_profiles(sample);
        assert_eq!(names, vec!["Home", "home", "Pixel 9a"]);
    }

    #[test]
    fn reach_in_reports_connected_in_range_or_not() {
        let sample = "yes:Home\nno:Pixel 9a\n";
        let list = parse_in_range(sample);
        assert_eq!(reach_in(&list, "Home"), Reach::Connected);
        assert_eq!(reach_in(&list, "Pixel 9a"), Reach::InRange);
        assert_eq!(reach_in(&list, "Office"), Reach::NotInRange);
    }
}
