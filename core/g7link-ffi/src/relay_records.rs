// SPDX-License-Identifier: MPL-2.0
//! Records of relays, peer addresses and reach away from home.

use g7link_core as core;

#[derive(Debug, uniffi::Enum)]
pub enum RelayRegion {
    NorthAmericaEast,
    NorthAmericaWest,
    Europe,
    AsiaPacific,
    Custom,
}

#[derive(Debug, uniffi::Record)]
pub struct RelayServer {
    pub url: String,
    pub provider: String,
    pub region: RelayRegion,
    pub enabled: bool,
}

#[derive(Debug, uniffi::Record)]
pub struct HomeRelay {
    pub url: String,
    pub connected: bool,
    pub failed: bool,
}

#[derive(Debug, uniffi::Record)]
pub struct RelayRoute {
    pub device: String,
    pub url: String,
}

#[derive(Debug, uniffi::Record)]
pub struct RelaySnapshot {
    pub servers: Vec<RelayServer>,
    pub home: Vec<HomeRelay>,
    pub routes: Vec<RelayRoute>,
}

#[derive(Debug, uniffi::Record)]
pub struct RelayProbe {
    pub url: String,
    pub rtt_ms: Option<u32>,
    pub timed_out: bool,
}

#[derive(Debug, uniffi::Enum)]
pub enum RelayEdit {
    Add,
    Enable,
    Disable,
    Remove,
}

#[derive(Debug, uniffi::Enum)]
pub enum RelayEditResult {
    Saved,
    InvalidAddress,
    Duplicate,
    Limit,
    Failed,
}

/// What saving an address typed for a PC came to (`set_peer_address`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PeerAddressResult {
    /// The address was removed.
    Cleared,
    /// Saved and in use.
    Ready,
    /// Saved, but the name has no answer right now.
    NotFound,
    /// Saved, but used only with Away mode on.
    NotAllowed,
    /// Not an address or a name; nothing saved.
    Invalid,
}

impl From<core::reach::PeerAddressOutcome> for PeerAddressResult {
    fn from(outcome: core::reach::PeerAddressOutcome) -> Self {
        use core::reach::PeerAddressOutcome as O;
        match outcome {
            O::Cleared => PeerAddressResult::Cleared,
            O::Ready => PeerAddressResult::Ready,
            O::NotFound => PeerAddressResult::NotFound,
            O::NotAllowed => PeerAddressResult::NotAllowed,
            O::Invalid => PeerAddressResult::Invalid,
        }
    }
}

/// How a PC would be reached away from home, from what the phone knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AwayReach {
    Tailscale,
    MobileData,
    TailscaleOff,
    HomeOnly,
}

impl From<core::reach::AwayReach> for AwayReach {
    fn from(reach: core::reach::AwayReach) -> Self {
        use core::reach::AwayReach as R;
        match reach {
            R::Tailscale => AwayReach::Tailscale,
            R::MobileData => AwayReach::MobileData,
            R::TailscaleOff => AwayReach::TailscaleOff,
            R::HomeOnly => AwayReach::HomeOnly,
        }
    }
}
