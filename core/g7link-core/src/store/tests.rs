// SPDX-License-Identifier: MPL-2.0

mod chat_notifications;
mod chats;
mod drops;
mod migrations;
mod peers;
mod queue_seal;
mod send_queue;
mod timeline;
mod v11;

use g7link_protocol::messages::{DeviceInfo, DeviceKind, ScreenCorners, ScreenRect, ScreenShape};

use super::*;

fn info(name: &str) -> DeviceInfo {
    DeviceInfo {
        name: name.into(),
        kind: DeviceKind::Phone,
        os: "android".into(),
        os_ver: "16".into(),
        model: None,
        accent: Some(0xFF8A5100),
        screen: Some(ScreenShape {
            v: 1,
            aspect: 0.45,
            corners: Some(ScreenCorners { tl: 0.085, tr: 0.085, br: 0.085, bl: 0.085 }),
            cutouts: vec![ScreenRect { x: 0.46, y: 0.018, w: 0.08, h: 0.036 }],
            cutout_path: Some("M 0.5 0.018 L 0.54 0.036 L 0.5 0.054 L 0.46 0.036 Z".into()),
        }),
        install_id: None,
        maker: None,
        distro: None,
    }
}
