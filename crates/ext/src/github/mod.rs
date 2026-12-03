//! The built-in `github` extension: deployment records, release records,
//! workflow dispatch and runs, and pull request comments over GitHub's REST
//! API.

mod accounts;
mod api;
mod branches;
mod client;
mod comments;
mod deployments;
mod runs;
mod settings;
mod wire;

pub use client::Github;
