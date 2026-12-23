// SPDX-License-Identifier: GPL-3.0-or-later
//! The advertisements as BlueZ reads them: the rotating beacon at two intervals, the
//! old beacon, and the one a phone can connect to.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use zbus::zvariant::{OwnedValue, Value};

use super::COMPANY_ID;
use super::worker::Wake;

/// The beacon's advertising interval: phones see it within a fraction of a
/// second, where the controller's default is about 1.28 s.
pub(super) const MIN_INTERVAL_MS: u32 = 100;
pub(super) const MAX_INTERVAL_MS: u32 = 200;

/// The rotating beacon as BlueZ reads it: a non-connectable broadcast that
/// carries only the manufacturer data. BlueZ reads it when it's registered,
/// so a new payload means registering it again.
#[derive(Clone)]
pub(super) struct Advertisement {
    pub(super) payload: Arc<Mutex<Vec<u8>>>,
    pub(super) released: Arc<AtomicBool>,
    pub(super) wake: Arc<Wake>,
}

impl Advertisement {
    /// BlueZ dropped the beacon (its adapter went away); it is registered again.
    fn on_release(&self) {
        self.released.store(true, Ordering::SeqCst);
        self.wake.set(|w| w.resync = true);
    }

    fn data(&self) -> HashMap<u16, OwnedValue> {
        let payload = self.payload.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let bytes = OwnedValue::try_from(Value::from(payload)).expect("byte arrays hold no fds");
        HashMap::from([(COMPANY_ID, bytes)])
    }
}

/// The beacon every 100-200 ms.
pub(super) struct FastAdvertisement(pub(super) Advertisement);

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl FastAdvertisement {
    fn release(&self) {
        self.0.on_release();
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "broadcast".to_owned()
    }

    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        self.0.data()
    }

    #[zbus(property)]
    fn min_interval(&self) -> u32 {
        MIN_INTERVAL_MS
    }

    #[zbus(property)]
    fn max_interval(&self) -> u32 {
        MAX_INTERVAL_MS
    }
}

/// The beacon at the controller's default interval.
pub(super) struct DefaultIntervalAdvertisement(pub(super) Advertisement);

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl DefaultIntervalAdvertisement {
    fn release(&self) {
        self.0.on_release();
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "broadcast".to_owned()
    }

    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        self.0.data()
    }
}

/// The old beacon, at the controller's default interval.
pub(super) struct LegacyAdvertisement(pub(super) Advertisement);

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl LegacyAdvertisement {
    fn release(&self) {
        self.0.on_release();
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "broadcast".to_owned()
    }

    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        self.0.data()
    }
}

/// The advertisement a phone can connect to, during a window: BlueZ adds the
/// flags and makes it connectable.
pub(super) struct ConnectAdvertisement(pub(super) Advertisement);

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl ConnectAdvertisement {
    fn release(&self) {
        self.0.on_release();
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "peripheral".to_owned()
    }

    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        self.0.data()
    }

    #[zbus(property)]
    fn discoverable(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn min_interval(&self) -> u32 {
        MIN_INTERVAL_MS
    }

    #[zbus(property)]
    fn max_interval(&self) -> u32 {
        MAX_INTERVAL_MS
    }
}
