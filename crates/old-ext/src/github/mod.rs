//! The built-in `github` extension: the deployments that record releases
//! and the runs of the release workflow that request them, over GitHub's
//! REST API, and the two workflows it generates from the configuration.
//!
//! Everything that is GitHub's lives here: the workflows, the inputs of a
//! dispatch and the name of its run, the names of GitHub environments, and
//! the steps and variables a repository adds to its jobs. The core sees it
//! as a [`Forge`](urepo_old_core::release::Forge).

mod api;
mod branches;
mod client;
mod deployments;
mod runs;
mod settings;
mod wire;
mod workflows;

pub use client::Github;
pub use workflows::WorkflowError;
