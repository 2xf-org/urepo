//! The tasks continuous integration runs, by runner label, and what a dry
//! resolution knows of their keys.

use std::collections::BTreeMap;

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Task, TaskAddress, runner_label};
use crate::run::{self, Scheduler, Surveyed};
use crate::store::Records;

/// The group of the task at `address`: the first segment of its project's
/// name, such as `hub` for `hub/api:test`. A group's tasks share a job of
/// the check workflow, so a product's tasks run together and apart from
/// other products'.
pub(crate) fn group_of(address: &TaskAddress) -> &str {
    let name = address.project.as_str();
    name.split_once('/').map_or(name, |(first, _)| first)
}

/// The runner label of `task`.
pub(crate) fn runner_of(task: &Task) -> &str {
    task.runner.as_deref().unwrap_or(runner_label::DEFAULT)
}

/// Every task that continuous integration runs, with its runner label: each
/// that [`Task::in_ci`] says it runs.
pub(crate) fn ci_tasks(graph: &Graph) -> BTreeMap<TaskAddress, &str> {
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
                    (address, runner_of(task))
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
