//! Repository policies. Each policy is an integration test in `tests/`, and this library holds
//! the checks they share, written over text and parsed manifests so a test can plant a
//! violation and see it reported.

#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the policies read the repository and run cargo, outside urepo"
)]

mod layers;
mod metadata;
mod page;
mod tree;

pub use layers::{Group, Layers};
pub use metadata::{Dependency, Metadata, Package};
pub use page::Page;
pub use tree::Tree;
