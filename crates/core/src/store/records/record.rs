//! A record: what the store keeps for a key whose task succeeded.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use urepo_sys::Timestamp;

use crate::key::Key;
use crate::model::Hash;
use crate::model::{TaskAddress, Version};
use crate::store::records::record_fields;

/// The cached result of a task key, stored as compact JSON:
///
/// ```json
/// {"v":1,"key":"b3:7d19...","task":"hub/api:test","outputs":"b3:0000...","log":"b3:5c2e...",
///  "seconds":112.4,"urepo":"202612.3.10","runner":"linux-8cpu","finished":"2026-12-01T14:02:11Z"}
/// ```
///
/// A record is readable only while both of its blobs are in the same store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// The version of the record's form, [`Record::VERSION`].
    pub v: u32,
    /// The key the record is for.
    pub key: Key,
    /// The task that ran.
    pub task: TaskAddress,
    /// The hash of the archive of its outputs, which names its blob and
    /// enters the `after` of later tasks.
    pub outputs: Hash,
    /// The hash of its captured output text, which names its blob.
    pub log: Hash,
    /// How long it ran, to the millisecond.
    #[serde(
        serialize_with = "record_fields::serialize_seconds",
        deserialize_with = "record_fields::deserialize_seconds"
    )]
    pub seconds: Duration,
    /// The version of `urepo` that ran it.
    pub urepo: Version,
    /// The identity of the machine class that ran it, such as `linux-8cpu`.
    pub runner: String,
    /// When it finished.
    pub finished: Timestamp,
}

impl Record {
    /// The current version of a record's form.
    pub const VERSION: u32 = 1;

    /// Serializes the record as compact JSON in canonical field order.
    ///
    /// # Panics
    ///
    /// Never: every field is a string or a number.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a record is JSON")
    }

    /// Reads a record, or `None` when the bytes are not one.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|record| record.v == Self::VERSION)
    }

    /// The blobs a record names.
    #[must_use]
    pub const fn blobs(&self) -> [Hash; 2] {
        [self.outputs, self.log]
    }
}
