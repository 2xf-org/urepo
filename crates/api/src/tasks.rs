//! The seam between `task/` and the folders that run a task of a project,
//! such as `deploy/`.

use serde::{Deserialize, Serialize};
use urepo_sys::BoxFuture;

use crate::error::ExtensionError;
use crate::task::TaskName;

/// Runs one task, with the tasks that it waits for, and skips what is
/// cached.
pub trait Tasks: Send + Sync {
    /// Runs the task of `request`, or puts back its result from the cache.
    fn run<'a>(
        &'a self,
        request: &'a TaskRequest,
    ) -> BoxFuture<'a, Result<TaskOutcome, ExtensionError>>;
}

/// A task to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRequest {
    /// The task.
    pub task: TaskName,
    /// Files that the task writes, from the folder of the project, in
    /// addition to its own `outputs`. urepo keeps them with the result and
    /// puts them back when the task is cached.
    pub outputs: Vec<String>,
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
