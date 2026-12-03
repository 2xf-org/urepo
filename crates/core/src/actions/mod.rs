//! GitHub Actions environment variables and generated workflow templates.

mod environment;
mod workflows;

pub(crate) use environment::{
    RUN_ID, RunIdentity, StoreRole, append_output, append_summary, run_identity, running,
    store_role,
};
pub use workflows::StoreCredentials;
pub(crate) use workflows::{
    CHECK_WORKFLOW_PATH, PULL_REQUEST_ENVIRONMENT, TRUSTED_ENVIRONMENT, github_setup,
    workflow_files,
};
