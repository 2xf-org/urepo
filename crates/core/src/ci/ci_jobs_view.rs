//! `urepo ci jobs`: the runner labels and groups that have stale work,
//! emitted as the matrix of the check workflow.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::actions;
use crate::ci::ci_tasks;
use crate::error::{Error, Exits};
use crate::model::TaskAddress;
use crate::session::Session;

/// The step output name read by `check.yml` as `steps.urepo.outputs.jobs`.
const OUTPUT: &str = "jobs";

/// The view of `urepo ci jobs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiJobsView {
    /// The version of the view.
    pub v: u32,
    /// Each runner label and group with stale work, by label then group.
    /// Empty when nothing is stale.
    pub jobs: Vec<Job>,
    /// The file `GITHUB_OUTPUT` names, to which the line
    /// `jobs=<matrix>` was appended, when the variable is set.
    pub github_output: Option<PathBuf>,
}

/// One job of the matrix: one group of tasks on one runner label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Job {
    /// The runner label, which the matrix gives `runs-on` and
    /// `urepo ci run` takes.
    pub runner: String,
    /// The group: the first segment of the name of each task's project.
    pub group: String,
    /// The tasks on that runner that are stale or wait for one that is.
    pub stale: Vec<TaskAddress>,
}

/// Resolves every task that continuous integration runs, without running
/// anything, and returns one job for each runner label and group that has a
/// task whose key has no record, that waits for such a task, or that sets
/// `cache = false`. A group is the first segment of a project's name, so
/// each product of the workspace runs in a job of its own, and a task that
/// names a `job` runs in a group of its own. Records are read from the local store, then `trusted`,
/// each task keyed for the platform of its runner. A task that cannot run
/// on its platform is left out.
///
/// When `GITHUB_OUTPUT` is set, the line `jobs=<json>` is appended to it,
/// the JSON being the list of jobs, each with its `runner` and `group`.
///
/// # Errors
///
/// When a task's runner names no platform, a key cannot be computed, or the
/// store or the output file cannot be read or written.
///
/// # Panics
///
/// Never: the matrix is a list of pairs of strings, which is JSON.
pub async fn jobs(session: &Session<'_>) -> Result<CiJobsView, Error> {
    let sys = session.sys();
    let scheduler = session.scheduler().await?;
    let tasks = ci_tasks::ci_tasks(scheduler.graph);
    let addresses: Vec<TaskAddress> = tasks.keys().cloned().collect();
    let keys = ci_tasks::resolve(sys, scheduler, &addresses).await?;
    let mut grouped: BTreeMap<(&str, &str), Vec<TaskAddress>> = BTreeMap::new();
    for (task, placement) in &tasks {
        if keys.get(task).is_some_and(ci_tasks::is_stale) {
            grouped
                .entry((placement.runner, &placement.group))
                .or_default()
                .push(task.clone());
        }
    }
    let jobs: Vec<Job> = grouped
        .into_iter()
        .map(|((runner, group), stale)| Job {
            runner: runner.to_owned(),
            group: group.to_owned(),
            stale,
        })
        .collect();
    let matrix: Vec<BTreeMap<&str, &str>> = jobs
        .iter()
        .map(|job| {
            BTreeMap::from([
                ("runner", job.runner.as_str()),
                ("group", job.group.as_str()),
            ])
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

impl Exits for CiJobsView {}
