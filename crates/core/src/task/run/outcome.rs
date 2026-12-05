//! What a run of tasks shows.

use std::fmt::{self, Display};
use std::time::Duration;

use serde::Serialize;
use urepo_api::{Reason, Shard, TaskName};

/// One row of a run: a task, or one shard of a task with `shards`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Row {
    /// The task, as `project:task`.
    pub task: TaskName,
    /// Its shard, or `None` for the whole task.
    pub shard: Option<Shard>,
}

impl Display for Row {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.shard {
            Some(shard) => write!(formatter, "{} {shard}", self.task),
            None => write!(formatter, "{}", self.task),
        }
    }
}

/// What a task would do, for `--dry-run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Planned {
    /// The task, as `project:task`.
    pub task: TaskName,
    /// The folder of the workspace of its project, from the root.
    pub workspace: String,
    /// Its shard, when the task has shards.
    pub shard: Option<Shard>,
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
    /// Its shard, when the task has shards.
    pub shard: Option<Shard>,
    /// How it ended.
    pub state: State,
    /// How long it ran, or `None` when it did not run.
    pub time: Option<Duration>,
    /// Why it ran, or `None` when it did not run.
    pub reason: Option<Reason>,
    /// The retry that passed, from 1, or `None` when it passed the first
    /// time or did not pass.
    pub retry: Option<u32>,
}

impl Finished {
    /// `row` in `state`, with no time and no reason.
    pub(crate) fn quiet(row: Row, state: State) -> Self {
        Self {
            task: row.task,
            shard: row.shard,
            state,
            time: None,
            reason: None,
            retry: None,
        }
    }

    /// The row of the task.
    #[must_use]
    pub fn row(&self) -> Row {
        Row {
            task: self.task.clone(),
            shard: self.shard,
        }
    }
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

impl State {
    /// The task that failed, when this task failed or was skipped for it.
    pub(crate) fn failure(&self, task: &TaskName) -> Option<TaskName> {
        match self {
            Self::Failed { .. } => Some(task.clone()),
            Self::Skipped { failed } => Some(failed.clone()),
            Self::Ran | Self::Cached => None,
        }
    }
}
