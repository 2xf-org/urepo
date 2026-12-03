//! The built-in extensions compiled into urepo and the runner for local repository extensions.
//!
//! Each extension implements [`urepo_core::extension::Extension`] and uses nothing of
//! the core beyond it and the seam, as a local extension would. [`available`]
//! builds every extension a workspace has, ready for
//! [`urepo_core::extension::Registry::new`].

mod asking;
mod cargo;
mod catalog;
mod compose;
mod docker;
mod floating_tag;
mod github;
mod js;
mod local;
mod members;
mod pulumi;
mod uv;

pub use cargo::Cargo;
pub use catalog::{available, built_in, built_in_names};
pub use compose::Compose;
pub use docker::Docker;
pub use github::Github;
pub use js::Js;
pub use local::Local;
pub use pulumi::Pulumi;
pub use uv::Uv;
