//! Running the tasks of `prepare`.

use std::fmt::{self, Display};
use std::path::Path;

use serde::Serialize;
use urepo_sys::{BoxFuture, Sys};

use crate::error::Error;
use crate::model::TaskAddress;

/// Runs the tasks of a release's `prepare`. The scheduler implements it.
pub trait TaskRunner: Send + Sync {
    /// Runs `tasks`, with what they wait for, in the workspace whose root is
    /// `root`: the checkout a release's `plan` and `apply` commands run in,
    /// which is a tree of another commit beside the workspace when the
    /// release deploys one. A failing task is an outcome. An error says the
    /// tasks could not be run at all, such as a configuration that is wrong
    /// or a store that does not answer; the caller wraps it in
    /// [`ReleaseError::Tasks`](crate::release::ReleaseError::Tasks).
    fn run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        root: &'call Path,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>>;
}

/// How the tasks of `prepare` ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TasksOutcome {
    /// Every task succeeded, or there was none.
    Succeeded,
    /// A task failed.
    Failed {
        /// What the failing tasks wrote, for the report.
        output: String,
    },
}

/// Whether the tasks succeeded; a failure's output is the report's to show.
impl Display for TasksOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Succeeded => "succeeded",
            Self::Failed { .. } => "failed",
        })
    }
}
