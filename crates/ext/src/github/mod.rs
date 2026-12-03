//! The built-in `github` extension: the deployments that record releases,
//! and the release workflow's runs and dispatch, over GitHub's REST API.

mod api;
mod branches;
mod client;
mod deployments;
mod runs;
mod settings;
mod wire;

pub use client::Github;
