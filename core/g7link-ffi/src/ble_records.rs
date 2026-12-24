// SPDX-License-Identifier: MPL-2.0
//! Records of Bluetooth LE: holds, beacon keys and the endpoint.

use std::sync::Arc;

use g7link_core as core;

use crate::Result;

/// Where a PC stands on keeping a Bluetooth link with this phone (`ble_use`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BleUseState {
    /// The link is up and held.
    Linked,
    /// Held: the PC can be connected to now (scan for its connect tag).
    Open,
    /// The PC's user is being asked: ask again (`ask` false) every 1.5 s.
    Asking,
    /// Not held: the PC's user said no, or its toggle is off.
    Off,
    /// The PC can't serve a link now (no GATT adapter, Bluetooth off).
    Unavailable,
    /// Another phone holds the PC's one link.
    Busy,
}

/// A PC's whole answer to `ble_use`: with `Open`, a PC from 0.1.14 also says
/// for how many seconds its connect window stays open (`window_secs`, 0: none
/// now) and, with none, in how many a renewal can open one (`retry_secs`;
/// `None` when it was told not to open one, `ble_use_renew`). Both are `None`
/// from an older PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct BleUseReply {
    pub state: BleUseState,
    pub window_secs: Option<u32>,
    pub retry_secs: Option<u32>,
}

impl From<core::BleUseReply> for BleUseReply {
    fn from(reply: core::BleUseReply) -> Self {
        Self { state: reply.state.into(), window_secs: reply.window, retry_secs: reply.retry }
    }
}

impl From<core::BleUseState> for BleUseState {
    fn from(state: core::BleUseState) -> Self {
        match state {
            core::BleUseState::Linked => BleUseState::Linked,
            core::BleUseState::Open => BleUseState::Open,
            core::BleUseState::Asking => BleUseState::Asking,
            core::BleUseState::Off => BleUseState::Off,
            core::BleUseState::Unavailable => BleUseState::Unavailable,
            core::BleUseState::Busy => BleUseState::Busy,
        }
    }
}

/// The key a paired PC's Bluetooth beacon is recognised by.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct BleBeaconKey {
    /// The PC's device id.
    pub id: String,
    pub key: Vec<u8>,
}

impl std::fmt::Debug for BleBeaconKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleBeaconKey").field("id", &self.id).finish_non_exhaustive()
    }
}

/// One end of a Bluetooth link with a paired PC (docs/protocol/bluetooth.md):
/// give it each value notified on TX, write what `next_outbound` gives to RX
/// in order, and end it on any error or disconnect.
#[derive(Debug, uniffi::Object)]
pub struct BleEndpoint(pub(crate) Arc<core::BleEndpoint>);

#[uniffi::export]
impl BleEndpoint {
    /// What `Event::BleOutbound` names this end by.
    pub fn id(&self) -> u64 {
        self.0.id()
    }

    /// The link's ATT MTU, once negotiated.
    pub fn set_mtu(&self, att_mtu: u16) {
        self.0.set_mtu(att_mtu);
    }

    /// A value the PC notified. An error means the link is done.
    pub fn receive(&self, value: Vec<u8>) -> Result<()> {
        Ok(self.0.receive(&value)?)
    }

    /// The next value to write, or none.
    pub fn next_outbound(&self) -> Option<Vec<u8>> {
        self.0.next_outbound()
    }

    /// The PC's device ID, once it has proved who it is.
    pub fn peer(&self) -> Option<String> {
        self.0.peer().map(|p| p.to_string())
    }

    /// Ends the link (`close` frees the object, as for every object).
    pub fn end(&self) {
        self.0.close();
    }
}
