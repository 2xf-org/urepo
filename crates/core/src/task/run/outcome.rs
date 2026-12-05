//! What a run of tasks shows.

use std::time::Duration;

use serde::Serialize;
use urepo_api::{Reason, TaskName};

/// What a task would do, for `--dry-run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Planned {
    /// The task, as `project:task`.
    pub task: TaskName,
    /// Why it would run, or `None` when it is cached.
    pub reason: Option<Reason>,
    /// Why it would fail before it runs, with the fix, or `None`.
    pub fails: Option<String>,
}

/// How a task of a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finished {
    /// The task, as `project:task`.
    pub task: TaskName,
    /// How it ended.
    pub state: State,
    /// How long it ran, or `None` when it did not run.
    pub time: Option<Duration>,
    /// Why it ran, or `None` when it did not run.
    pub reason: Option<Reason>,
}

/// How a task ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// It ran and passed.
    Ran,
    /// Its result came from the cache.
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
