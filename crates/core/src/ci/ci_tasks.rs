//! The tasks continuous integration runs, by runner label, and what a dry
//! resolution knows of their keys.

use std::collections::BTreeMap;

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Task, TaskAddress, runner_label};
use crate::run::{self, Scheduler, Surveyed};
use crate::store::Records;

/// Where continuous integration runs a task: the job of one runner label
/// and group.
pub(crate) struct Placement<'graph> {
    /// The runner label.
    pub(crate) runner: &'graph str,
    /// The group.
    pub(crate) group: String,
}

/// The group of `task` at `address`: the first segment of its project's
/// name, such as `hub` for `hub/api:test`, and `/<job>` after it when the
/// task names a `job`, such as `hub/e2e`. A group's tasks share a job of the
/// check workflow, so a product's tasks run together and apart from other
/// products'.
fn group_of(address: &TaskAddress, task: &Task) -> String {
    let name = address.project.as_str();
    let product = name.split_once('/').map_or(name, |(first, _)| first);
    match &task.job {
        Some(job) => format!("{product}/{job}"),
        None => product.to_owned(),
    }
}

/// The runner label of `task`.
pub(crate) fn runner_of(task: &Task) -> &str {
    task.runner.as_deref().unwrap_or(runner_label::DEFAULT)
}

/// Every task that continuous integration runs, with its runner label and
/// group: each that [`Task::in_ci`] says it runs.
pub(crate) fn ci_tasks(graph: &Graph) -> BTreeMap<TaskAddress, Placement<'_>> {
    graph
        .projects()
        .flat_map(|project| {
            project
                .tasks
                .values()
                .filter(|task| task.in_ci())
                .map(|task| {
                    let address = TaskAddress {
                        project: project.name.clone(),
                        task: task.name.clone(),
                    };
                    let placement = Placement {
                        runner: runner_of(task),
                        group: group_of(&address, task),
                    };
                    (address, placement)
                })
        })
        .collect()
}

/// What a dry resolution knows of the key of each of `tasks`, reading the
/// local store and `trusted` in place, each task keyed for the platform of
/// its runner.
pub(crate) async fn resolve(
    sys: &dyn Sys,
    scheduler: Scheduler<'_>,
    tasks: &[TaskAddress],
) -> Result<BTreeMap<TaskAddress, Surveyed>, Error> {
    let layers = scheduler.store.read_layers();
    run::ci_task_keys(
        sys,
        scheduler.graph,
        scheduler.registry,
        scheduler.tools,
        Records::new(&layers),
        tasks,
    )
    .await
}

/// Whether a task of this resolution would run.
pub(crate) const fn is_stale(key: &Surveyed) -> bool {
    matches!(key, Surveyed::Stale { .. } | Surveyed::Waiting { .. })
}
