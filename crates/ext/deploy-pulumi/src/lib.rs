//! The deploy extension of urepo for Pulumi: `deploy = "pulumi"`.
//!
//! Its deploy is not built yet, so a deploy with it is refused.

use urepo_api::Deploy;

/// The deploy extension for Pulumi.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulumi;

impl Deploy for Pulumi {
    fn name(&self) -> &str {
        "pulumi"
    }
}
