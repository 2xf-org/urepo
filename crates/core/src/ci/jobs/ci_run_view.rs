//! `urepo ci run <job>`: one job of the check workflow's matrix.

use serde::Serialize;

use crate::ci::ci_error::CiError;
use crate::ci::ci_store::{CiStore, JobSummary, SummaryTask, Unshared};
use crate::ci::jobs::contract_jobs;
use crate::ci::jobs::job::{self, JobId, JobKind};
use crate::ci::jobs::peer_commit;
use crate::error::{Error, ExitStatus, Exits};
use crate::model::{ProjectName, TaskAddress};
use crate::run::{RunObserver, TaskRunRequest, TaskRunView};
use crate::session::Session;

/// The view of `urepo ci run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiRunView {
    /// The version of the view.
    pub v: u32,
    /// The job, `<project>+<runner>`.
    pub id: String,
    /// The top-level project.
    pub project: ProjectName,
    /// The runner label.
    pub runner: String,
    /// The run of the job's tasks; its outcome decides the exit status.
    pub run: TaskRunView,
}

/// Runs the job `id`: every task of its top-level project and the projects
/// nested in it whose runner label is the job's, each where it is still
/// stale, with what they wait for. An exclusive task's job runs that task,
/// with what it waits for. A check job runs the contract's `check`
/// task instead, with `UREPO_PEER_COMMIT` set to the job's peer commit for this
/// run alone. It resolves again rather than trusting
/// `urepo ci jobs`, because another job may have recorded what it needed since.
///
/// When the run ends, and in a workflow run that keeps a trail, the state
/// and duration of every task are left in the trail for `urepo ci result`,
/// or the error that stopped the run.
///
/// # Errors
///
/// When `id` is not a job of this workspace, the run would share nothing in
/// continuous integration, or the scheduler cannot run (the error is left in
/// the trail first).
pub async fn run(
    session: &Session<'_>,
    id: &str,
    observer: &dyn RunObserver,
) -> Result<CiRunView, Error> {
    let sys = session.sys();
    let scheduler = session.scheduler().await?;
    let job = JobId::parse(id)?;
    let graph = scheduler.graph;
    let owned: Vec<TaskAddress> = job::jobs_of(graph)?
        .into_iter()
        .filter(|(_, owner)| *owner == job)
        .map(|(task, _)| task)
        .collect();
    let known = match &job.kind {
        JobKind::Project => job::is_top_level(graph, &job.project),
        JobKind::Exclusive(_) => !owned.is_empty(),
        JobKind::Check(check) => contract_jobs::is_check(graph, &check.task),
    };
    if !known {
        return Err(CiError::UnknownJob { id: id.to_owned() }.into());
    }
    let ci = CiStore::open(
        sys,
        scheduler.store,
        &scheduler.graph.workspace().folder,
        Unshared::Refused,
    )?;
    let options = TaskRunRequest::default();
    let ran = match &job.kind {
        JobKind::Project | JobKind::Exclusive(_) => {
            scheduler.run(sys, &owned, &options, observer).await
        }
        JobKind::Check(check) => {
            if let Some(error) = graph.checks_without_peer().into_iter().next() {
                return Err(error.into());
            }
            let with_peer = peer_commit::with_peer(sys, &check.peer);
            let tasks = [check.task.clone()];
            scheduler.run(&with_peer, &tasks, &options, observer).await
        }
    };
    let summary = JobSummary {
        v: 1,
        id: job.to_string(),
        tasks: ran.as_ref().map_or_else(
            |_| Vec::new(),
            |view| {
                view.tasks
                    .iter()
                    .map(|report| SummaryTask {
                        task: report.task.clone(),
                        state: report.state,
                        milliseconds: report.milliseconds,
                    })
                    .collect()
            },
        ),
        error: ran.as_ref().err().map(ToString::to_string),
    };
    ci.put_summary(&summary).await?;
    Ok(CiRunView {
        v: 1,
        id: job.to_string(),
        project: job.project,
        runner: job.runner,
        run: ran?,
    })
}

/// 1 when a task of the job failed.
impl Exits for CiRunView {
    fn exit_status(&self) -> ExitStatus {
        self.run.outcome.exit_status()
    }
}
