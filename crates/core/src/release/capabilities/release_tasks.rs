//! The scheduler as the release reconciler reaches it: running the tasks
//! of `prepare`, `before` and `finally`.

use std::path::Path;

use urepo_sys::{BoxFuture, Sys};

use crate::error::Error;
use crate::extension::ExtensionCatalog;
use crate::model::TaskAddress;
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::run::{Confirmation, RunObserver, RunOutcome, Scheduler, TaskRunRequest, TaskState};
use crate::session::{Outside, Session};

/// Runs a release's tasks with the scheduler, each where it is stale, with
/// what they wait for.
#[derive(Clone, Copy)]
pub struct ReleaseTasks<'call> {
    /// The scheduler of the workspace.
    pub scheduler: Scheduler<'call>,
    /// The extensions a checkout's workspace is loaded with, as the
    /// workspace's are.
    pub catalog: ExtensionCatalog<'call>,
    /// The world beyond the files that a checkout's workspace reaches.
    pub outside: Outside<'call>,
    /// Where the tasks' progress goes.
    pub observer: &'call dyn RunObserver,
    /// Whether `--yes` answers the tasks' confirmations.
    pub confirmation: Confirmation,
}

impl ReleaseTasks<'_> {
    /// Runs `tasks` with `scheduler`, and says how they ended.
    async fn outcome(
        &self,
        sys: &dyn Sys,
        scheduler: &Scheduler<'_>,
        tasks: &[TaskAddress],
    ) -> Result<TasksOutcome, Error> {
        let options = TaskRunRequest {
            confirmation: self.confirmation,
            ..TaskRunRequest::default()
        };
        let view = scheduler.run(sys, tasks, &options, self.observer).await?;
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
    }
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
        Box::pin(async move { self.outcome(sys, &self.scheduler, tasks).await })
    }

    /// The workspace's own scheduler runs them when `root` is the
    /// workspace; any other root is loaded as its own workspace, with its own
    /// configuration, graph, tools and store.
    fn prepare<'call>(
        &'call self,
        sys: &'call dyn Sys,
        root: &'call Path,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>> {
        Box::pin(async move {
            if root == self.scheduler.graph().workspace().folder {
                return self.outcome(sys, &self.scheduler, tasks).await;
            }
            let session = Session::open(sys, root, self.catalog, self.outside);
            let scheduler = session.scheduler().await?;
            self.outcome(sys, &scheduler, tasks).await
        })
    }
}
