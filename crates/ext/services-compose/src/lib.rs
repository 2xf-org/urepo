//! The services extension of urepo for Docker Compose.
//!
//! `up`, `down`, and `status` are not built yet, so each one is refused.

use urepo_api::Services;

/// The services extension for Docker Compose.
#[derive(Clone, Copy, Debug, Default)]
pub struct Compose;

impl Services for Compose {
    fn name(&self) -> &str {
        "compose"
    }
}
