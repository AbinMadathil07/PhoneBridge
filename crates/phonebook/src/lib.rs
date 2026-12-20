//! A paired phone's contacts, read over Bluetooth with the Phone Book Access
//! Profile (PBAP), the way car kits show caller names.
//!
//! The phone runs the phonebook server; the Mac connects to it over an RFCOMM
//! channel, speaks just enough OBEX to download `telecom/pb.vcf`, and reads
//! the names and numbers out of the vCards. [`Directory`] then finds the
//! contact for a number, however each side happened to write it.

mod directory;
mod obex;
mod pull;
mod vcard;

#[cfg(target_os = "macos")]
mod client;

use serde::{Deserialize, Serialize};

pub use directory::Directory;
pub use pull::{PullError, PullResult};
pub use vcard::parse_vcards;

#[cfg(target_os = "macos")]
pub use client::{pull_blocking, PhonebookPull};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub name: String,
    pub numbers: Vec<ContactNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactNumber {
    /// As the phone stores it, e.g. `+91 98123 45678`.
    pub number: String,
    /// "Mobile", "Home", "Work", … when the phone says which.
    pub label: Option<String>,
}
