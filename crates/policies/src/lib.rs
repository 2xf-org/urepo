//! Repository policies. Each policy is an integration test in `tests/`, and this library holds
//! the checks they share, written over text and parsed manifests so a test can plant a
//! violation and see it reported.

#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the policies read the repository and run cargo, outside urepo"
)]

mod api;
mod committed;
mod homes;
mod layers;
mod metadata;
mod modules;
mod page;
mod source;
mod tree;

pub use api::{Api, ApiItem, Usage};
pub use committed::Committed;
pub use homes::{Find, Homes, Mechanism, Site};
pub use layers::{Group, Layers};
pub use metadata::{Dependency, Metadata, Package};
pub use modules::{Edge, Exception, Module, Modules};
pub use page::Page;
pub use source::{Crate, Source};
pub use tree::Tree;
