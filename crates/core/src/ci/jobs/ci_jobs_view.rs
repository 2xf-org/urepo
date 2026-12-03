//! `urepo ci jobs`: the jobs that have stale work, emitted as the matrix for the
//! check workflow.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;
use urepo_sys::Sys;

use crate::actions;
use crate::ci::ci_store::{CiStore, JobPlan, PlannedJob, Unshared};
use crate::ci::jobs::contract_jobs;
use crate::ci::jobs::job::{self, JobId};
use crate::ci::jobs::platforms;
use crate::error::{Error, Exits};
use crate::model::{ProjectName, TaskAddress};
use crate::release::{Capabilities, Reach};
use crate::run::{self, Scheduler, TaskKey};
use crate::session::Session;
use crate::store::{Records, RemotePrefix};

/// The step output name read by `check.yml` as `steps.urepo.outputs.jobs`.
const OUTPUT: &str = "jobs";

/// The view of `urepo ci jobs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiJobsView {
    /// The version of the view.
    pub v: u32,
    /// Each pair of top-level project and runner label with stale work, by
    /// identifier. Empty when nothing is stale.
    pub jobs: Vec<Job>,
    /// The file `GITHUB_OUTPUT` names, to which the line `jobs=<matrix>`
    /// was appended, when the variable is set.
    pub github_output: Option<PathBuf>,
}

/// One job of the matrix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Job {
    /// What `urepo ci run` takes, `<project>+<runner>`.
    pub id: String,
    /// The top-level project.
    pub project: ProjectName,
    /// The runner label, which the matrix gives `runs-on`.
    pub runner: String,
    /// The tasks of the job that are stale or wait for one that is.
    pub stale: Vec<TaskAddress>,
}

/// One matrix entry consumed by `check.yml` (`matrix.job.id` and `matrix.job.runner`).
#[derive(Serialize)]
struct MatrixEntry<'job> {
    id: &'job str,
    runner: &'job str,
}

/// Resolves every task that continuous integration runs, without running
/// anything, and returns one job for each pair of top-level project and
/// runner label that has a task whose key has no record, that waits for
/// such a task, or that sets `cache = false`.
///
/// Records are read from the local store, then the pull request's prefix
/// when the run writes there, then `trusted`, and a task counts as
/// recorded when its key for any platform it may run on has a record (see
/// `platforms`). A task that can run on no platform is left out.
///
/// On the main branch, where the run writes to `trusted`, it also plans
/// one job for each contract's `check` task and each peer commit it has not
/// checked yet, which `releases` finds: a bound project live on a
/// commit whose contract hash differs from this commit's. Elsewhere
/// `releases` is not read, so a pull request makes no GitHub call.
///
/// When `GITHUB_OUTPUT` is set, the line `jobs=<json>` is appended to it,
/// the JSON being a list of `{"id", "runner"}`; in a workflow run that
/// keeps a trail, in the prefix of the store it writes to or in
/// `.urepo/local/trail`, the jobs are also left there for `urepo ci result`.
///
/// # Errors
///
/// When the run would share nothing in continuous integration, a runner
/// label cannot be a job's, a contract's `check` does not pass
/// `UREPO_PEER_COMMIT`, a key cannot be computed, git cannot name this commit,
/// GitHub or the history cannot be read, or the store or the output file
/// cannot be read or written, or the trail cannot be written.
///
/// # Panics
///
/// Never: the matrix is a list of strings, which is JSON.
pub async fn jobs(session: &Session<'_>, releases: Capabilities<'_>) -> Result<CiJobsView, Error> {
    let sys = session.sys();
    let scheduler = session.scheduler().await?;
    let releases = Reach::new(releases, scheduler.registry, Some(scheduler.tools));
    let ci = CiStore::open(
        sys,
        scheduler.store,
        &scheduler.graph.workspace().folder,
        Unshared::Refused,
    )?;
    if let Some(error) = scheduler.graph.checks_without_peer().into_iter().next() {
        return Err(error.into());
    }
    let jobs_of = job::jobs_of(scheduler.graph)?;
    let addresses: Vec<TaskAddress> = jobs_of.keys().cloned().collect();
    let keys = resolve(sys, scheduler, &addresses).await?;
    let mut grouped: BTreeMap<JobId, Vec<TaskAddress>> = BTreeMap::new();
    for (task, job) in &jobs_of {
        if keys.get(task).is_some_and(is_stale) {
            grouped.entry(job.clone()).or_default().push(task.clone());
        }
    }
    if ci.write() == Some(RemotePrefix::Trusted) {
        grouped.extend(contract_jobs::stale_checks(sys, scheduler, releases).await?);
    }
    let jobs: Vec<Job> = grouped
        .into_iter()
        .map(|(id, stale)| Job {
            id: id.to_string(),
            project: id.project.clone(),
            runner: id.runner.clone(),
            stale,
        })
        .collect();
    let plan = JobPlan {
        v: 1,
        jobs: jobs
            .iter()
            .map(|job| PlannedJob {
                id: job.id.clone(),
                stale: job.stale.clone(),
            })
            .collect(),
    };
    ci.put_plan(&plan).await?;
    let matrix: Vec<MatrixEntry<'_>> = jobs
        .iter()
        .map(|job| MatrixEntry {
            id: &job.id,
            runner: &job.runner,
        })
        .collect();
    let line = serde_json::to_string(&matrix).expect("the matrix is JSON");
    let github_output = actions::append_output(sys, OUTPUT, &line)?;
    Ok(CiJobsView {
        v: 1,
        jobs,
        github_output,
    })
}

/// What a dry resolution knows of the key of each of `tasks`, reading the
/// store as continuous integration does, with a key tried for every
/// platform a task may run on (see `platforms`).
pub(crate) async fn resolve(
    sys: &dyn Sys,
    scheduler: Scheduler<'_>,
    tasks: &[TaskAddress],
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
    let layers = scheduler.store.read_layers();
    let tools = platforms::toolboxes(scheduler.tools);
    run::task_keys_on_any_platform(
        sys,
        scheduler.graph,
        scheduler.registry,
        &tools,
        Records::new(&layers),
        tasks,
    )
    .await
}

/// Whether a task of this resolution would run.
pub(crate) const fn is_stale(key: &TaskKey) -> bool {
    matches!(key, TaskKey::Unrecorded { .. } | TaskKey::Waiting { .. })
}

impl Exits for CiJobsView {}
