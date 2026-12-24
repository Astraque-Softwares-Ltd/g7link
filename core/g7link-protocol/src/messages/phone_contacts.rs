// SPDX-License-Identifier: MPL-2.0
//! Contacts (docs/protocol/contacts.md).

use serde::{Deserialize, Serialize};

// ---- Contacts (docs/protocol/contacts.md) ----

pub mod contacts {
    /// Offered by phones that share their contacts.
    pub const READ: &str = "contacts.read";
    /// Offered by PCs that show contacts.
    pub const SHOW: &str = "contacts.show";
    /// Most contacts in one answer.
    pub const MAX_PAGE: u32 = 200;
    /// A search query: at most this many bytes.
    pub const MAX_QUERY_BYTES: usize = 256;
    /// Most phone numbers on one contact.
    pub const MAX_NUMBERS: usize = 16;
    /// A contact's photo: a JPEG of at most this many bytes.
    pub const MAX_PHOTO_BYTES: usize = 16 * 1024;
}

/// One phone number on a contact.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactNumber {
    pub number: String,
    /// Optional type/label, e.g. `"mobile"`, `"home"`, `"work"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Never prints the number or label (protocol v1 §11).
impl std::fmt::Debug for ContactNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContactNumber").finish_non_exhaustive()
    }
}

/// A contact on the phone (`contacts.list`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub numbers: Vec<ContactNumber>,
    /// Favorite / starred on the phone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starred: bool,
    /// Small JPEG thumbnail (at most 16 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    pub photo: Option<Vec<u8>>,
}

/// Never prints the name, numbers or photo (protocol v1 §11).
impl std::fmt::Debug for Contact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contact")
            .field("id", &self.id)
            .field("numbers", &self.numbers.len())
            .field("starred", &self.starred)
            .finish_non_exhaustive()
    }
}

/// Body of `contacts.list` request.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsListGet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: u32,
    pub limit: u32,
}

pub(super) fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Never prints the search query (protocol v1 §11).
impl std::fmt::Debug for ContactsListGet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContactsListGet")
            .field("has_query", &self.query.is_some())
            .field("offset", &self.offset)
            .field("limit", &self.limit)
            .finish()
    }
}

/// Answer to `contacts.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsList {
    pub contacts: Vec<Contact>,
}

/// Body of `contacts.changed`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactsChanged {}
