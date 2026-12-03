//! Why a command of the check workflow cannot do what it was asked.

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::model::TaskAddress;

/// Why `urepo ci jobs`, `urepo ci run` or `urepo ci result` cannot start. A task that
/// fails is not an error: it is a state of the view, which exits 1.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CiError {
    /// A job of continuous integration would share nothing with the others.
    #[error(
        "UREPO_STORE_WRITE is not set, so this job would share nothing through the remote store: set it to `pr/<number>` on a pull request and `trusted` on the main branch, or set UREPO_CI_TRAIL to a folder to keep the jobs' trail there"
    )]
    StoreWriteUnset,
    /// `urepo ci result` has no trail to read: no folder, and no prefix of
    /// the remote store.
    #[error(
        "urepo ci result reads the trail the jobs left: set UREPO_CI_TRAIL to the folder that holds it, or give the workspace `remote` in [store] and set UREPO_STORE_WRITE to the prefix the jobs wrote to"
    )]
    NoSharedStore,
    /// A variable of the workflow run is missing or is not a number.
    #[error("{name} is {}, and urepo ci result needs the number GitHub Actions sets", value.as_deref().map_or_else(|| "not set".to_owned(), |value| format!("`{value}`")))]
    RunVariable {
        /// The variable, `GITHUB_RUN_ID` or `GITHUB_RUN_ATTEMPT`.
        name: String,
        /// Its value, when it has one.
        value: Option<String>,
    },
    /// A job identifier is not `<project>+<runner>`.
    #[error("the job `{id}` is not a top-level project and a runner label joined by `+`")]
    JobId {
        /// The identifier as given.
        id: String,
    },
    /// A job identifier names a project that is not a top-level project.
    #[error("the job `{id}` names no top-level project of this workspace")]
    UnknownJob {
        /// The identifier as given.
        id: String,
    },
    /// A runner label cannot travel through a job identifier.
    #[error(
        "the runner label `{runner}` of {task} is not letters, digits, `-`, `_` and `.`, which a job identifier needs"
    )]
    Runner {
        /// The task whose `runner` key holds it.
        task: TaskAddress,
        /// The label.
        runner: String,
    },
}

impl Fault for CiError {
    fn exit_status(&self) -> ExitStatus {
        ExitStatus::Invalid
    }
}
