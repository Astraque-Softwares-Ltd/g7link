// SPDX-License-Identifier: MPL-2.0
//! Who a device is: its kind, power, screen and name, the hello, its battery and how it is reached.

use serde::{Deserialize, Serialize};

use super::notifications::clean_text;

/// What kind of device this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Phone,
    Tablet,
    Desktop,
    Laptop,
    #[serde(other)]
    Unknown,
}

/// A device's power level (see PLAN.md §4.6). Desktops report `NotApplicable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerLevel {
    Basic,
    Assist,
    Elevated,
    #[serde(rename = "n/a")]
    NotApplicable,
    /// Unknown values (e.g. from a newer peer) are treated as Basic.
    #[serde(other)]
    Unknown,
}

impl PowerLevel {
    /// The level to use for capability decisions.
    pub fn effective(self) -> PowerLevel {
        match self {
            PowerLevel::Unknown => PowerLevel::Basic,
            other => other,
        }
    }
}

/// Limits for measured display geometry (`DeviceInfo.screen`, protocol §5.1).
pub mod screen_limits {
    pub const VERSION: u32 = 1;
    pub const MIN_ASPECT: f32 = 0.2;
    pub const MAX_ASPECT: f32 = 5.0;
    pub const MAX_CORNER_RADIUS: f32 = 0.5;
    pub const MAX_CUTOUTS: usize = 8;
    pub const MAX_CUTOUT_PATH_BYTES: usize = 4096;
}

fn approx_eq_f32(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a - b).abs() <= 1e-5
}

fn round_norm(v: f32) -> f32 {
    (v * 10000.0).round() / 10000.0
}

/// Normalized `[0.0, 1.0]` bounding rectangle on the upright portrait display.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PartialEq for ScreenRect {
    fn eq(&self, other: &Self) -> bool {
        approx_eq_f32(self.x, other.x)
            && approx_eq_f32(self.y, other.y)
            && approx_eq_f32(self.w, other.w)
            && approx_eq_f32(self.h, other.h)
    }
}

impl Eq for ScreenRect {}

impl ScreenRect {
    pub fn sanitized(self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.w.is_finite()
            || !self.h.is_finite()
            || self.w <= 0.0
            || self.h <= 0.0
        {
            return None;
        }
        let x = round_norm(self.x.clamp(0.0, 1.0));
        let y = round_norm(self.y.clamp(0.0, 1.0));
        let w = round_norm(self.w.clamp(0.0, (1.0 - x).max(0.0)));
        let h = round_norm(self.h.clamp(0.0, (1.0 - y).max(0.0)));
        (w > 0.0 && h > 0.0).then_some(Self { x, y, w, h })
    }
}

/// Normalized rounded-corner radii `[tl, tr, br, bl]` as fractions of upright screen width (`0.0..=0.5`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ScreenCorners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl PartialEq for ScreenCorners {
    fn eq(&self, other: &Self) -> bool {
        approx_eq_f32(self.tl, other.tl)
            && approx_eq_f32(self.tr, other.tr)
            && approx_eq_f32(self.br, other.br)
            && approx_eq_f32(self.bl, other.bl)
    }
}

impl Eq for ScreenCorners {}

impl ScreenCorners {
    pub fn sanitized(self) -> Option<Self> {
        if !self.tl.is_finite() || !self.tr.is_finite() || !self.br.is_finite() || !self.bl.is_finite() {
            return None;
        }
        Some(Self {
            tl: round_norm(self.tl.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            tr: round_norm(self.tr.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            br: round_norm(self.br.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
            bl: round_norm(self.bl.clamp(0.0, screen_limits::MAX_CORNER_RADIUS)),
        })
    }
}

/// Measured front-display geometry of a phone or tablet (`DeviceInfo.screen`, protocol §5.1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenShape {
    /// Schema version (currently `1`).
    pub v: u32,
    /// Upright display aspect ratio (`width / height`, e.g. `0.45` for 9:20).
    pub aspect: f32,
    /// Measured corner radii as fractions of screen width (`Display.getRoundedCorner()` on API 31+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<ScreenCorners>,
    /// Measured cutout bounding boxes (`DisplayCutout.getBoundingRects()`, normalized `0.0..=1.0`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutouts: Vec<ScreenRect>,
    /// Measured cutout vector path (`DisplayCutout.getCutoutPath()` on API 31+, normalized SVG path in `0.0..=1.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutout_path: Option<String>,
}

impl PartialEq for ScreenShape {
    fn eq(&self, other: &Self) -> bool {
        self.v == other.v
            && approx_eq_f32(self.aspect, other.aspect)
            && self.corners == other.corners
            && self.cutouts == other.cutouts
            && self.cutout_path == other.cutout_path
    }
}

impl Eq for ScreenShape {}

impl ScreenShape {
    pub fn sanitized(self) -> Option<Self> {
        if self.v != screen_limits::VERSION
            || !self.aspect.is_finite()
            || !(screen_limits::MIN_ASPECT..=screen_limits::MAX_ASPECT).contains(&self.aspect)
        {
            return None;
        }
        let cutout_path = self.cutout_path.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.len() > screen_limits::MAX_CUTOUT_PATH_BYTES {
                return None;
            }
            let valid_chars = trimmed.chars().all(|c| {
                c.is_ascii_digit()
                    || c.is_ascii_whitespace()
                    || matches!(
                        c,
                        'M' | 'L'
                            | 'H'
                            | 'V'
                            | 'C'
                            | 'S'
                            | 'Q'
                            | 'T'
                            | 'A'
                            | 'Z'
                            | 'm'
                            | 'l'
                            | 'h'
                            | 'v'
                            | 'c'
                            | 's'
                            | 'q'
                            | 't'
                            | 'a'
                            | 'z'
                            | '.'
                            | '-'
                            | '+'
                            | ','
                    )
            });
            valid_chars.then(|| trimmed.to_owned())
        });
        let cutouts = self
            .cutouts
            .into_iter()
            .filter_map(ScreenRect::sanitized)
            .take(screen_limits::MAX_CUTOUTS)
            .collect();
        Some(Self {
            v: screen_limits::VERSION,
            aspect: round_norm(self.aspect),
            corners: self.corners.and_then(ScreenCorners::sanitized),
            cutouts,
            cutout_path,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub kind: DeviceKind,
    pub os: String,
    pub os_ver: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Optional ARGB seed color for Material You sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
    /// Optional measured front-display geometry for phones/tablets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenShape>,
    /// Identifies the physical device across app reinstalls (a new identity key each
    /// time), so a re-paired device replaces its old entry instead of appearing twice.
    /// A salted hash, never the raw platform ID; see `install_id_from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_id: Option<String>,
    /// A phone's or tablet's maker, a token from a closed list
    /// ([`crate::marks::maker_token`]), so the PC can show the maker's logo.
    /// A receiver keeps only a listed token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// A Linux PC's distribution, a token from a closed list
    /// ([`crate::marks::distro_token`]), so the phone can show its logo. A
    /// receiver keeps only a listed token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distro: Option<String>,
}

/// A device's name or model, at most, in characters.
pub const MAX_DEVICE_NAME_CHARS: usize = 64;
/// A device's OS name or version, at most, in characters.
pub const MAX_DEVICE_OS_CHARS: usize = 32;

/// `text` without control characters or the invisible marks that reorder
/// text (a name could otherwise show reversed or disguised), cut to
/// `max_chars` and trimmed.
fn clean_device_text(text: &str, max_chars: usize) -> String {
    let is_direction_mark = |c: char| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let clean: String =
        text.chars().filter(|c| !c.is_control() && !is_direction_mark(*c)).take(max_chars).collect();
    clean.trim().to_owned()
}

impl DeviceInfo {
    /// What another device says about itself, made safe to store and show.
    pub fn sanitized(mut self) -> Self {
        self.name = clean_device_text(&self.name, MAX_DEVICE_NAME_CHARS);
        self.os = clean_device_text(&self.os, MAX_DEVICE_OS_CHARS);
        self.os_ver = clean_device_text(&self.os_ver, MAX_DEVICE_OS_CHARS);
        self.model =
            self.model.map(|m| clean_device_text(&m, MAX_DEVICE_NAME_CHARS)).filter(|m| !m.is_empty());
        self.screen = self.screen.and_then(ScreenShape::sanitized);
        self.install_id = self.install_id.filter(|id| is_valid_install_id(id));
        // Never a name to build a path or a resource name from: a listed token or nothing.
        self.maker = self.maker.filter(|token| crate::marks::is_maker(token));
        self.distro = self.distro.filter(|token| crate::marks::is_distro(token));
        self
    }
}

/// Length of an install ID in hex characters (128 bits).
pub const INSTALL_ID_LEN: usize = 32;

/// Whether `id` is a well-formed install ID: lowercase hex, [`INSTALL_ID_LEN`] long.
pub fn is_valid_install_id(id: &str) -> bool {
    id.len() == INSTALL_ID_LEN && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Body of `hello` (`docs/protocol/v1.md` §6). `proto` must equal
/// [`crate::PROTOCOL_VERSION`]: there is no negotiation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub proto: u32,
    pub app: String,
    pub device: DeviceInfo,
    #[serde(default)]
    pub caps: Vec<String>,
    pub power: PowerLevel,
    /// The sender's LocalSend certificate fingerprint, when it answers
    /// LocalSend, so the receiver can leave it out of its LocalSend nearby
    /// list: it's reached as a paired device already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localsend: Option<String>,
}

impl Hello {
    /// [`Hello::localsend`] when it looks like a certificate fingerprint
    /// (hex, as LocalSend writes a SHA-256), else nothing.
    pub fn localsend_fingerprint(&self) -> Option<&str> {
        self.localsend
            .as_deref()
            .filter(|f| (16..=128).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_hexdigit()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<PowerLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Sender's monotonic clock in milliseconds.
    pub ts: u64,
}

/// Echoes the `ts` of the matching ping.
pub type Pong = Ping;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    pub level: u8,
    pub charging: bool,
    /// "ac", "usb" or "wireless".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugged: Option<String>,
    /// Estimated minutes until full when charging (`BatteryManager.computeChargeTimeRemaining()`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_in: Option<u16>,
    /// Cellular signal strength in bars (`0..=4`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_bars: Option<u8>,
    /// Cellular network generation/type (`"5G"`, `"LTE"`, `"4G"`, `"3G"`, `"2G"`), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_type: Option<String>,
    /// Wi-Fi signal strength in bars (`0..=4`), if connected to Wi-Fi and known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_bars: Option<u8>,
}

impl Battery {
    pub fn sanitized(mut self) -> Self {
        self.level = self.level.min(100);
        if !self.charging {
            self.full_in = None;
        } else if let Some(mins) = self.full_in
            && (mins == 0 || mins > 24 * 60)
        {
            self.full_in = None;
        }
        self.cell_bars = self.cell_bars.map(|b| b.min(4));
        self.cell_type =
            clean_text(self.cell_type.map(|s| s.chars().filter(|c| !c.is_control()).collect()), 8);
        self.wifi_bars = self.wifi_bars.map(|b| b.min(4));
        self.plugged = self.plugged.filter(|p| matches!(p.as_str(), "ac" | "usb" | "wireless"));
        self
    }
}

/// Limits for `device.reach`.
pub mod reach {
    /// Tailnet socket addresses in one message at most.
    pub const MAX_ADDRS: usize = 4;
}

/// Body of `device.reach`: how the sender can be reached away from its home
/// network.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceReach {
    /// The sender's own tailnet socket addresses (`"100.101.102.103:7718"`,
    /// `"[fd7a:115c:a1e0::1]:7718"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tailnet: Vec<String>,
    /// Whether the sender connects through relays (its Away mode is on).
    #[serde(default)]
    pub away: bool,
}

/// Never prints addresses in logs (protocol v1 §11).
impl std::fmt::Debug for DeviceReach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceReach").field("tailnet", &self.tailnet.len()).field("away", &self.away).finish()
    }
}

impl DeviceReach {
    /// At most [`reach::MAX_ADDRS`] addresses, each a socket address with a
    /// port.
    pub fn is_valid(&self) -> bool {
        self.tailnet.len() <= reach::MAX_ADDRS && self.tailnet.iter().all(|a| parse_reach_addr(a).is_some())
    }

    /// The addresses that parse, deduplicated, at most [`reach::MAX_ADDRS`].
    pub fn addrs(&self) -> Vec<std::net::SocketAddr> {
        let mut addrs = Vec::new();
        for addr in self.tailnet.iter().filter_map(|a| parse_reach_addr(a)) {
            if !addrs.contains(&addr) {
                addrs.push(addr);
                if addrs.len() >= reach::MAX_ADDRS {
                    break;
                }
            }
        }
        addrs
    }
}

fn parse_reach_addr(s: &str) -> Option<std::net::SocketAddr> {
    s.parse::<std::net::SocketAddr>().ok().filter(|a| a.port() != 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ring {
    pub on: bool,
    /// Identifies a request across reconnects. Older peers only read `on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingStopped {
    pub token: u64,
}

/// Capability: tells and hears of new G7 Link builds (`device.update`).
pub const UPDATE_HINT: &str = "update.hint";

/// Body of `device.update`: a new build of G7 Link is out on `channel`.
/// A device that checks for updates (usually the PC, which is plugged in)
/// tells its peers, so a phone needn't check on its own. Only a hint: the
/// receiver checks the channel's feed itself before installing anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateHint {
    /// `stable` or `nightly`.
    pub channel: String,
    pub version: String,
}

impl UpdateHint {
    /// The hint if it's well formed: a known channel, and a short version
    /// of digits, letters, dots and dashes.
    pub fn sanitized(self) -> Option<Self> {
        let channel_ok = matches!(self.channel.as_str(), "stable" | "nightly");
        let version_ok = !self.version.is_empty()
            && self.version.len() <= 64
            && self.version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
        (channel_ok && version_ok).then_some(self)
    }
}
