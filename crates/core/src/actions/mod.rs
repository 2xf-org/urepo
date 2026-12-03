//! GitHub Actions environment variables and generated workflow templates.

mod environment;
mod workflows;

pub use environment::running;
pub(crate) use environment::{append_output, append_summary, writes_trusted};
pub use workflows::StoreCredentials;
pub(crate) use workflows::{CHECK_WORKFLOW_PATH, github_setup, workflow_files};
