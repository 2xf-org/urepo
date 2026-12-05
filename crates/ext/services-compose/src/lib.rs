//! The services extension of urepo for Docker Compose.
//!
//! It has its name, and starts no service yet. `urepo up` and `urepo down`
//! refuse to run.

use urepo_api::Services;

/// The services extension for Docker Compose.
#[derive(Clone, Copy, Debug, Default)]
pub struct Compose;

impl Services for Compose {
    fn name(&self) -> &str {
        "compose"
    }
}
