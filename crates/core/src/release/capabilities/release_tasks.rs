//! The scheduler as the release reconciler reaches it: running the tasks
//! of `before` and `finally`.

use urepo_sys::{BoxFuture, Sys};

use crate::error::Error;
use crate::model::TaskAddress;
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::run::{Confirmation, RunObserver, RunOutcome, Scheduler, TaskRunRequest, TaskState};

/// Runs a release's tasks with the scheduler, each where it is stale, with
/// what they wait for.
#[derive(Clone, Copy)]
pub struct ReleaseTasks<'call> {
    /// The scheduler.
    pub scheduler: Scheduler<'call>,
    /// Where the tasks' progress goes.
    pub observer: &'call dyn RunObserver,
    /// Whether `--yes` answers the tasks' confirmations.
    pub confirmation: Confirmation,
}

impl TaskRunner for ReleaseTasks<'_> {
    /// A task that fails is the outcome `failed`; a run that cannot happen,
    /// such as one whose store does not answer, is the scheduler's error,
    /// for the reconciler to name the release.
    fn run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>> {
        Box::pin(async move {
            let options = TaskRunRequest {
                confirmation: self.confirmation,
                ..TaskRunRequest::default()
            };
            let view = self
                .scheduler
                .run(sys, tasks, &options, self.observer)
                .await?;
            if view.outcome == RunOutcome::Succeeded {
                return Ok(TasksOutcome::Succeeded);
            }
            let failed: Vec<String> = view
                .tasks
                .iter()
                .filter(|report| report.state == TaskState::Failed)
                .map(|report| {
                    format!(
                        "{}:\n{}",
                        report.task,
                        report.output.as_deref().unwrap_or_default()
                    )
                })
                .collect();
            Ok(TasksOutcome::Failed {
                output: failed.join("\n"),
            })
        })
    }
}
