//! The view of `urepo ci canary`: every task run while ignoring the store, and
//! compared with the record under its key.

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, ExitStatus, Exits};
use crate::key::Key;
use crate::model::Hash;
use crate::model::TaskAddress;
use crate::run::commands::task_run_view::RunOutcome;
use crate::run::commands::task_state::TaskState;
use crate::run::run_observer::RunObserver;
use crate::run::scheduler::{Mode, Scheduler};
use crate::run::task_run_request::{Confirmation, TaskRunRequest};

/// Every task of the canary with its verdict. A disagreement means an
/// undeclared input or a task that is not repeatable; its record is removed
/// and the canary fails.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiCanaryView {
    /// The version of the view.
    pub v: u32,
    /// The tasks, each after the tasks it waits for.
    pub tasks: Vec<CanaryReport>,
    /// `failed` when a task disagreed with its record, failed or was
    /// blocked: exit status 1.
    pub outcome: RunOutcome,
    /// What went wrong reading the remote store; each such lookup counted
    /// as a miss.
    pub remote_problems: Vec<String>,
}

/// One task of the canary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CanaryReport {
    /// The task.
    pub task: TaskAddress,
    /// Where it ended in the canary's run.
    pub state: TaskState,
    /// Its key.
    pub key: Option<Key>,
    /// How its result compares with the record under its key.
    pub verdict: CanaryVerdict,
    /// The outputs hash the record held.
    pub recorded: Option<Hash>,
    /// The outputs hash the canary's run produced.
    pub produced: Option<Hash>,
    /// Whether the canary removed the record.
    pub removed: bool,
}

/// How a task's fresh result compares with its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CanaryVerdict {
    /// It succeeded with the outputs the record holds.
    Agreed,
    /// It succeeded with other outputs than the record holds.
    OutputsDiffer,
    /// The record says it succeeded, and now it failed.
    NowFails,
    /// No record was under its key; a success is recorded now.
    Unrecorded,
    /// Nothing to compare: it did not run, or always runs.
    Uncompared,
}

impl CanaryVerdict {
    /// Whether the verdict is a disagreement.
    #[must_use]
    pub const fn disagrees(self) -> bool {
        matches!(self, Self::OutputsDiffer | Self::NowFails)
    }
}

impl Scheduler<'_> {
    /// `urepo ci canary`: runs every cached task of the workspace, with what it
    /// waits for, while ignoring the store, and compares each verdict and
    /// each outputs hash with the record under the same key. A disagreeing
    /// record is removed.
    ///
    /// Tasks with `cache = false` run only when a cached task waits for
    /// them, since they have no record to compare and may change the world.
    ///
    /// # Errors
    ///
    /// As [`Scheduler::run`].
    pub async fn ci_canary(
        &self,
        sys: &dyn Sys,
        confirmation: Confirmation,
        observer: &dyn RunObserver,
    ) -> Result<CiCanaryView, Error> {
        let cached: Vec<TaskAddress> = self
            .graph
            .task_addresses()
            .filter(|address| self.graph.task(address).is_some_and(|task| task.cache))
            .cloned()
            .collect();
        let options = TaskRunRequest {
            confirmation,
            ..TaskRunRequest::default()
        };
        let walked = self
            .walk(sys, &cached, &options, Mode::Canary, observer)
            .await?;
        let mut tasks = Vec::with_capacity(walked.len());
        let mut outcome = RunOutcome::Succeeded;
        for (task, settled) in walked {
            let check = settled.canary.unwrap_or_default();
            if check.verdict.disagrees()
                || matches!(settled.state, TaskState::Failed | TaskState::Blocked)
            {
                outcome = RunOutcome::Failed;
            }
            tasks.push(CanaryReport {
                task,
                state: settled.state,
                key: settled.key,
                verdict: check.verdict,
                recorded: check.recorded,
                produced: check.produced,
                removed: check.verdict.disagrees(),
            });
        }
        Ok(CiCanaryView {
            v: 1,
            tasks,
            outcome,
            remote_problems: self.remote_problems(),
        })
    }
}

/// What the canary found for one task.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CanaryCheck {
    pub(crate) verdict: CanaryVerdict,
    pub(crate) recorded: Option<Hash>,
    pub(crate) produced: Option<Hash>,
}

impl Default for CanaryCheck {
    fn default() -> Self {
        Self {
            verdict: CanaryVerdict::Uncompared,
            recorded: None,
            produced: None,
        }
    }
}

/// 1 when a task failed.
impl Exits for CiCanaryView {
    fn exit_status(&self) -> ExitStatus {
        self.outcome.exit_status()
    }
}
