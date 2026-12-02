//! The view of `urepo task run`: every task of the run with its state.

use serde::Serialize;

use crate::error::{ExitStatus, Exits};
use crate::key::Key;
use crate::model::DryRun;
use crate::model::TaskAddress;
use crate::run::commands::task_state::{Reason, TaskState};

/// Every task of a run, in the order the run settled them, each after the
/// tasks it waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskRunView {
    /// The version of the view.
    pub v: u32,
    /// Whether this was a dry run, which ran and wrote nothing.
    pub dry_run: DryRun,
    /// Whether arguments after `--` made the run partial, so that nothing
    /// it did was recorded.
    pub partial: bool,
    /// The tasks, each after the tasks it waits for.
    pub tasks: Vec<TaskReport>,
    /// Whether every task succeeded; a failure makes `urepo` exit with 1.
    pub outcome: RunOutcome,
    /// What went wrong reading the remote store; each such lookup counted
    /// as a miss.
    pub remote_problems: Vec<String>,
}

/// How a run ended, which decides the exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    /// No task failed or was blocked: exit status 0.
    Succeeded,
    /// A task failed or was blocked: exit status 1.
    Failed,
}

impl RunOutcome {
    /// The exit status of a run that ended so.
    #[must_use]
    pub(crate) const fn exit_status(self) -> ExitStatus {
        match self {
            Self::Succeeded => ExitStatus::Success,
            Self::Failed => ExitStatus::TaskFailed,
        }
    }
}

/// One task of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskReport {
    /// The task.
    pub task: TaskAddress,
    /// Where it ended.
    pub state: TaskState,
    /// Why it is in that state.
    pub reason: Reason,
    /// Its key, once the tasks it waits for let it be known.
    pub key: Option<Key>,
    /// How long its commands ran in this run, in milliseconds.
    pub milliseconds: Option<u64>,
    /// Whether its result stays on this machine, because it sets
    /// `local = true` or names `secrets`.
    pub local: bool,
    /// The last lines of its output when it failed, with secrets masked.
    pub output: Option<String>,
}

/// 1 when a task failed or was blocked.
impl Exits for TaskRunView {
    fn exit_status(&self) -> ExitStatus {
        self.outcome.exit_status()
    }
}
