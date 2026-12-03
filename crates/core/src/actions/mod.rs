//! GitHub Actions environment variables and generated workflow templates.

mod environment;
mod workflows;

pub(crate) use environment::{
    RUN_ID, RunIdentity, append_output, event_bytes, run_identity, running,
};
pub use workflows::StoreCredentials;
pub(crate) use workflows::{
    CHECK_WORKFLOW_PATH, PULL_REQUEST_ENVIRONMENT, TRUSTED_ENVIRONMENT, github_setup,
    workflow_files,
};
