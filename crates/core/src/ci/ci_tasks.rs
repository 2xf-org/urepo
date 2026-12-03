//! The tasks continuous integration runs, by runner label, and what a dry
//! resolution knows of their keys.

use std::collections::BTreeMap;

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Task, TaskAddress, runner_label};
use crate::run::{self, Scheduler, TaskKey};
use crate::store::Records;

/// The runner label of `task`.
pub(crate) fn runner_of(task: &Task) -> &str {
    task.runner.as_deref().unwrap_or(runner_label::DEFAULT)
}

/// Every task that continuous integration runs, with its runner label:
/// every task but those with `confirm` and local tasks without outputs,
/// which still run before the tasks that wait for them.
pub(crate) fn ci_tasks(graph: &Graph) -> BTreeMap<TaskAddress, &str> {
    graph
        .projects()
        .flat_map(|project| {
            project
                .tasks
                .values()
                .filter(|task| task.confirm.is_none() && !(task.local && task.outputs.is_empty()))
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
) -> Result<BTreeMap<TaskAddress, TaskKey>, Error> {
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
pub(crate) const fn is_stale(key: &TaskKey) -> bool {
    matches!(key, TaskKey::Unrecorded { .. } | TaskKey::Waiting { .. })
}
