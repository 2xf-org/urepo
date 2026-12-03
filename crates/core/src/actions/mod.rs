//! GitHub Actions environment variables and generated workflow templates.

mod environment;
mod workflows;

pub(crate) use environment::{
    RUN_ID, append_output, append_summary, event_bytes, run_identity, running, writes_trusted,
};
pub use workflows::StoreCredentials;
pub(crate) use workflows::{
    CHECK_WORKFLOW_PATH, TRUSTED_ENVIRONMENT, github_setup, workflow_files,
};
