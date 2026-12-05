//! The variables a job of GitHub Actions gives `urepo`: whether it runs
//! there, whether it writes the remote store, its step outputs and its step
//! summary. The workflows themselves belong to the `github` extension.

mod environment;

pub use environment::running;
pub(crate) use environment::{append_output, append_summary, writes_trusted};
