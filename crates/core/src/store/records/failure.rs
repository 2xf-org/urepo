//! A failure: what this machine keeps of a task that did not succeed, so
//! that `urepo task why` can report it.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use urepo_sys::Timestamp;

use crate::key::Key;
use crate::model::Hash;
use crate::model::{TaskAddress, Version};
use crate::store::records::record_fields;

/// The last failure of a key on this machine.
///
/// It lives under `v1/failures/` of the local store, never in a bucket, and
/// never satisfies a lookup. A later success of the key removes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    /// The version of the failure's form, 1.
    pub v: u32,
    /// The key that failed.
    pub key: Key,
    /// The task that ran.
    pub task: TaskAddress,
    /// How the task's process exited: its status, or `None` when a signal
    /// ended it.
    pub status: Option<i32>,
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
    /// The identity of the machine class that ran it.
    pub runner: String,
    /// When it finished.
    pub finished: Timestamp,
}

impl Failure {
    /// The failure as the store writes it.
    ///
    /// # Panics
    ///
    /// Never: every field is a string or a number.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a failure is JSON")
    }

    /// Reads a failure, or `None` when the bytes are not one.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|failure| failure.v == 1)
    }
}
