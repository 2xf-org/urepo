//! The built-in `github` extension: deployment records, release records,
//! workflow dispatch and runs, pull request comments, and read-only
//! repository security checks over GitHub's REST API.

mod accounts;
mod api;
mod branches;
mod client;
mod comments;
mod deployments;
mod rulesets;
mod runs;
mod settings;
mod wire;

pub use client::Github;
