//! The seam between `task/run/` and the folders that run a task of a
//! project, such as `deploy/`.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urepo_sys::BoxFuture;

use crate::TaskName;

/// Runs one task, with the tasks that it waits for, and skips what is
/// cached.
pub trait Tasks: Send + Sync {
    /// Runs `task`, or puts back its result and its outputs from the cache.
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>>;

    /// Installs the dependencies of the workspace of `project`, as before
    /// its first task, when what they come from changed.
    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>>;
}

/// How a task ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TaskOutcome {
    /// It ran and passed.
    Ran,
    /// Its result came from the cache, with its outputs put back.
    Cached,
    /// It ran and failed.
    Failed {
        /// The end of what it printed.
        output: String,
    },
    /// It did not run, because a task that it waits for failed.
    Skipped {
        /// The task that failed.
        failed: TaskName,
    },
}

/// Why a task cannot be run at all, such as a task that does not exist. A
/// task that runs and fails is a [`TaskOutcome::Failed`].
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct TasksError {
    /// What is wrong, and what corrects it.
    pub message: String,
}
