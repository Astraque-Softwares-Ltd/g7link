// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::Envelope;

#[test]
fn phone_toggles_validate_and_round_trip() {
    let state = PhoneToggles {
        dnd: false,
        ringer: ringer_modes::RING.into(),
        flashlight: Some(true),
        volume: 65,
        brightness: 50,
        wifi: true,
        bluetooth: true,
        hotspot: Some(false),
    };
    assert!(state.is_valid());
    let env = Envelope::new(types::TOGGLES_STATE, &state).unwrap();
    let back: PhoneToggles = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, state);

    // Without flash hardware, `flashlight` is omitted on the wire.
    let no_flash = PhoneToggles { flashlight: None, ..state.clone() };
    let env = Envelope::new(types::TOGGLES_STATE, &no_flash).unwrap();
    assert!(!format!("{:?}", env.b).contains("flashlight"));
    let back: PhoneToggles = Envelope::from_cbor(&env.to_cbor()).unwrap().body().unwrap();
    assert_eq!(back, no_flash);

    // Invalid ringer mode is rejected; out-of-range volume/brightness clamp in sanitized().
    assert!(!PhoneToggles { ringer: "loud".into(), ..state.clone() }.is_valid());
    assert_eq!(PhoneToggles { ringer: "loud".into(), ..state.clone() }.sanitized(), None);
    assert!(!PhoneToggles { volume: 120, ..state.clone() }.is_valid());
    assert_eq!(PhoneToggles { volume: 120, brightness: 200, ..state }.sanitized().unwrap().volume, 100);

    // `toggles.set` validation for every toggle ID and value kind.
    for id in [toggle_ids::DND, toggle_ids::FLASHLIGHT, toggle_ids::WIFI, toggle_ids::BLUETOOTH] {
        let set = PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Bool(true) };
        assert!(set.is_valid(), "{id}");
        let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(), set);
        assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(1) }.is_valid());
        assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Mode("on".into()) }.is_valid());
    }
    for id in [toggle_ids::VOLUME, toggle_ids::BRIGHTNESS] {
        for level in [0, 50, 100] {
            let set = PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(level) };
            assert!(set.is_valid());
            let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
            assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(), set);
        }
        assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Level(101) }.is_valid());
        assert!(!PhoneToggleSet { id: id.into(), value: PhoneToggleValue::Bool(true) }.is_valid());
    }
    for mode in [ringer_modes::RING, ringer_modes::VIBRATE, ringer_modes::SILENT] {
        let set =
            PhoneToggleSet { id: toggle_ids::RINGER.into(), value: PhoneToggleValue::Mode(mode.into()) };
        assert!(set.is_valid());
        let env = Envelope::new(types::TOGGLES_SET, &set).unwrap();
        assert_eq!(Envelope::from_cbor(&env.to_cbor()).unwrap().body::<PhoneToggleSet>().unwrap(), set);
    }
    assert!(
        !PhoneToggleSet { id: toggle_ids::RINGER.into(), value: PhoneToggleValue::Mode("mute".into()) }
            .is_valid()
    );
    assert!(!PhoneToggleSet { id: "airplane".into(), value: PhoneToggleValue::Bool(true) }.is_valid());
}
