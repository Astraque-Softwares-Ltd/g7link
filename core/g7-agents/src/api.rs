// SPDX-License-Identifier: MPL-2.0
//! The host socket API, version 1: every type the host and its clients
//! exchange, the limits, the method and event names and the error codes.
//!
//! Field names are snake_case on the wire; times are Unix milliseconds.
//! Unknown fields are ignored on both sides.

mod agents;
mod asking;
mod composer;
mod error;
mod events;
mod fields;
mod folders;
mod git;
mod history;
mod item;
mod limits;
mod names;
mod phone_use;
mod presence;
mod pulls;
mod scripts;
mod sessions;
mod text;
mod thread;
mod wire;
mod words;

pub use agents::*;
pub use asking::*;
pub use composer::*;
pub use error::*;
pub use events::*;
#[cfg(feature = "host")]
pub(crate) use fields::lenient_list;
pub use folders::*;
pub use git::*;
pub use history::*;
pub use item::*;
pub use limits::*;
pub use names::*;
pub use phone_use::*;
pub use presence::*;
pub use pulls::*;
pub use scripts::*;
pub use sessions::*;
pub use text::*;
pub use thread::*;
pub use wire::*;
pub use words::*;

/// The API version this crate speaks.
pub const API_VERSION: u32 = 1;

#[cfg(test)]
mod tests;
