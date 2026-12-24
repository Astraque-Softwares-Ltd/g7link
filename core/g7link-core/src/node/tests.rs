// SPDX-License-Identifier: MPL-2.0

mod away;
mod lan_ask;
#[cfg(target_os = "linux")]
mod mdns_interface;
mod seen_on_lan;

use super::allowed_paths::{allowed_via_gateway, parse_default_gateways};
use super::dialing::{EndReason, next_redial_wait};
use super::*;
