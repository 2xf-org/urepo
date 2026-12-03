//! `urepo ci result`: the one check a ruleset requires, which summarizes every
//! job of the run and keeps the pull request's comment.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::ci::ci_store::{CiStore, RunTrail, Unshared};
use crate::ci::jobs::ci_jobs_view;
use crate::ci::jobs::job::{self, JobId, JobKind};
use crate::ci::result::pull_request_comment::PullRequestComment;
use crate::ci::result::result_comment;
use crate::error::{Error, ExitStatus, Exits};
use crate::graph::Graph;
use crate::model::{EnvironmentName, ProjectName, TaskAddress};
use crate::run::{RunOutcome, TaskKey, TaskState};
use crate::session::Session;
use crate::store::{RemotePrefix, Sharing};

/// The marker that finds the comment again on every later run.
const MARKER: &str = "ci-result";

/// The view of `urepo ci result`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiResultView {
    /// The version of the view.
    pub v: u32,
    /// Whether every job succeeded; a failure makes `urepo` exit with 1.
    pub outcome: RunOutcome,
    /// The tasks that ran in this workflow run, each once, by job.
    pub ran: Vec<RanTask>,
    /// How many tasks were current and did not run.
    pub current: usize,
    /// What failed.
    pub failures: Vec<CheckFailure>,
    /// For each environment with release tables, what the change touches.
    pub environments: Vec<EnvironmentImpact>,
    /// The pull request whose comment was kept, or `None` on a branch.
    pub pull_request: Option<u64>,
    /// The comment, in Markdown.
    pub comment: String,
}

/// A task that ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RanTask {
    /// The task.
    pub task: TaskAddress,
    /// How long its commands ran, in milliseconds.
    pub milliseconds: Option<u64>,
}

/// What made the check fail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckFailure {
    /// A task failed or was blocked in a job.
    Task {
        /// The task.
        task: TaskAddress,
        /// `failed` or `blocked`.
        state: TaskState,
        /// The job that reported it.
        job: String,
    },
    /// A job stopped before its tasks settled.
    Stopped {
        /// The job.
        job: String,
        /// Why.
        error: String,
    },
    /// A job of the plan left nothing in the trail: it died, was cancelled,
    /// or never started.
    Lost {
        /// The job.
        job: String,
    },
    /// A task has no record after the run, and no job reported it.
    Unrecorded {
        /// The task.
        task: TaskAddress,
    },
    /// `urepo ci jobs` left no plan in the trail, so the run cannot be checked.
    NoPlan,
}

/// The projects one environment would release because of the change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvironmentImpact {
    /// The environment.
    pub environment: EnvironmentName,
    /// The projects with a release table for it that the change affects:
    /// those whose tasks were stale, and every project that depends on one.
    pub affected: Vec<ProjectName>,
    /// The projects with a release table for it that the change leaves as
    /// they are.
    pub untouched: Vec<ProjectName>,
}

/// Reads what every job of this workflow run left in its trail, resolves
/// every task again, and keeps the pull request's comment.
///
/// A task fails the check when a job reports it failed or blocked, or when
/// it is a cached task whose result is shared, it still has no record, and
/// no job reported it. A job of the plan that left nothing behind fails the
/// check, as does a run that left no plan. The comment is kept only when
/// the run's event is a pull request's that writes to its prefix.
///
/// # Errors
///
/// When there is no trail to read (a remote store in use and no prefix of
/// it), `GITHUB_RUN_ID` is not set, a key cannot be
/// computed, the trail or the store cannot be read, or the comment cannot
/// be kept.
pub async fn result(
    session: &Session<'_>,
    comment: &dyn PullRequestComment,
) -> Result<CiResultView, Error> {
    let sys = session.sys();
    let scheduler = session.scheduler().await?;
    let graph = scheduler.graph;
    let ci = CiStore::open(
        sys,
        scheduler.store,
        &scheduler.graph.workspace().folder,
        Unshared::Required,
    )?;
    let trail = ci.trail().await?;
    let jobs_of = job::jobs_of(graph)?;
    let addresses: Vec<TaskAddress> = jobs_of.keys().cloned().collect();
    let keys = ci_jobs_view::resolve(sys, scheduler, &addresses).await?;
    let (ran, mut failures) = reported(&trail);
    let settled: BTreeSet<&TaskAddress> = trail
        .summaries
        .iter()
        .flat_map(|summary| &summary.tasks)
        .map(|entry| &entry.task)
        .collect();
    for (task, key) in &keys {
        if jobs_of.contains_key(task)
            && ci_jobs_view::is_stale(key)
            && shared(graph, task)
            && !settled.contains(task)
        {
            failures.push(CheckFailure::Unrecorded { task: task.clone() });
        }
    }
    let ran_tasks: BTreeSet<&TaskAddress> = ran.iter().map(|ran| &ran.task).collect();
    let current = keys
        .iter()
        .filter(|(task, key)| {
            jobs_of.contains_key(task)
                && matches!(key, TaskKey::Recorded { .. })
                && !ran_tasks.contains(task)
        })
        .count();
    let changed: BTreeSet<ProjectName> = trail
        .plans
        .iter()
        .flat_map(|plan| &plan.jobs)
        .filter(|job| JobId::parse(&job.id).is_ok_and(|id| !matches!(id.kind, JobKind::Check(_))))
        .flat_map(|job| &job.stale)
        .filter(|task| shared(graph, task))
        .map(|task| task.project.clone())
        .collect();
    let environments = impacts(graph, &changed);
    let pull_request = match ci.write() {
        Some(RemotePrefix::PullRequest(number)) => Some(number),
        Some(RemotePrefix::Trusted) | None => None,
    };
    let mut view = CiResultView {
        v: 1,
        outcome: if failures.is_empty() {
            RunOutcome::Succeeded
        } else {
            RunOutcome::Failed
        },
        ran,
        current,
        failures,
        environments,
        pull_request,
        comment: String::new(),
    };
    view.comment = result_comment::render(&view);
    if let Some(number) = pull_request {
        comment.keep(sys, number, MARKER, &view.comment).await?;
    }
    Ok(view)
}

/// The tasks the jobs report as ran, each once, and what they report as
/// failed: failed and blocked tasks, jobs that stopped, and jobs of the plan
/// with no summary.
fn reported(trail: &RunTrail) -> (Vec<RanTask>, Vec<CheckFailure>) {
    let mut failures = Vec::new();
    if trail.plans.is_empty() {
        failures.push(CheckFailure::NoPlan);
    }
    let summarized: BTreeSet<&str> = trail
        .summaries
        .iter()
        .map(|summary| summary.id.as_str())
        .collect();
    let planned: BTreeSet<&str> = trail
        .plans
        .iter()
        .flat_map(|plan| &plan.jobs)
        .map(|job| job.id.as_str())
        .collect();
    for job in planned.difference(&summarized) {
        failures.push(CheckFailure::Lost {
            job: (*job).to_owned(),
        });
    }
    let mut ran: BTreeMap<&TaskAddress, Option<u64>> = BTreeMap::new();
    let mut failed: BTreeSet<&TaskAddress> = BTreeSet::new();
    for summary in &trail.summaries {
        if let Some(error) = &summary.error {
            failures.push(CheckFailure::Stopped {
                job: summary.id.clone(),
                error: error.clone(),
            });
        }
        for entry in &summary.tasks {
            match entry.state {
                TaskState::Ran => {
                    ran.entry(&entry.task).or_insert(entry.milliseconds);
                }
                TaskState::Failed | TaskState::Blocked => {
                    if failed.insert(&entry.task) {
                        failures.push(CheckFailure::Task {
                            task: entry.task.clone(),
                            state: entry.state,
                            job: summary.id.clone(),
                        });
                    }
                }
                TaskState::Current
                | TaskState::NotApplicable
                | TaskState::Stale
                | TaskState::Waiting
                | TaskState::KeyUnknown => {}
            }
        }
    }
    let ran = ran
        .into_iter()
        .map(|(task, milliseconds)| RanTask {
            task: task.clone(),
            milliseconds,
        })
        .collect();
    (ran, failures)
}

/// Whether `task` is cached and may enter the remote store, so that a
/// lookup in another job can find its record.
fn shared(graph: &Graph, task: &TaskAddress) -> bool {
    graph
        .task(task)
        .is_some_and(|task| task.cache && Sharing::of(task) == Sharing::Shared)
}

/// For each environment that some project releases to, the projects the
/// change affects: the `changed` projects and those that depend on them.
fn impacts(graph: &Graph, changed: &BTreeSet<ProjectName>) -> Vec<EnvironmentImpact> {
    let mut affected: BTreeSet<&ProjectName> = changed.iter().collect();
    for project in changed {
        affected.extend(graph.dependents(project));
    }
    graph
        .workspace()
        .environments
        .iter()
        .filter_map(|environment| {
            let (hit, missed): (Vec<&ProjectName>, Vec<&ProjectName>) = graph
                .projects()
                .filter(|project| project.releases.contains_key(&environment.name))
                .map(|project| &project.name)
                .partition(|name| affected.contains(name));
            if hit.is_empty() && missed.is_empty() {
                return None;
            }
            Some(EnvironmentImpact {
                environment: environment.name.clone(),
                affected: hit.into_iter().cloned().collect(),
                untouched: missed.into_iter().cloned().collect(),
            })
        })
        .collect()
}

/// 1 when a task of a job failed.
impl Exits for CiResultView {
    fn exit_status(&self) -> ExitStatus {
        self.outcome.exit_status()
    }
}
