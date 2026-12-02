//! The built-in `github` extension: deployment records, release pull requests
//! and reviews, workflow dispatch, pull request comments, and read-only
//! repository security checks over GitHub's REST API.

mod accounts;
mod api;
mod branches;
mod client;
mod comments;
mod deployments;
mod pulls;
mod rulesets;
mod settings;
mod wire;

pub use client::Github;
