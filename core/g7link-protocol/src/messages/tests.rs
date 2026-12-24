// SPDX-License-Identifier: MPL-2.0

mod actions;
mod agent_sessions;
mod agents;
mod camera_capture;
mod clipboard;
mod deck_tiles;
mod device;
mod file_transfer;
mod fuzz;
mod link_reports;
mod media;
mod notifications;
mod pc_screen_capture;
mod phone_calls;
mod phone_photos;
mod phone_storage;
mod phone_toggles;
mod phone_webcam;
mod remote_input;
mod screen_mirror;
mod texts;

use super::*;

fn info() -> DeviceInfo {
    DeviceInfo {
        name: "Pixel 9".into(),
        kind: DeviceKind::Phone,
        os: "android".into(),
        os_ver: "16".into(),
        model: Some("Google Pixel 9".into()),
        accent: None,
        screen: None,
        install_id: None,
        maker: None,
        distro: None,
    }
}

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    t: &str,
    body: &T,
) {
    let env = crate::Envelope::new(t, body).unwrap();
    let back = crate::Envelope::from_cbor(&env.to_cbor()).unwrap();
    assert_eq!(&back.body::<T>().unwrap(), body);
}
