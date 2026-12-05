//! The tasks of `urepo task list [target]`: the selected tasks with their
//! descriptions and the tasks each waits for.

use std::path::Path;

use serde::Serialize;

use crate::error::Error;
use crate::graph::graph::Graph;
use crate::model::{Supplier, TaskAddress};

/// One task of `urepo task list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskListEntry {
    /// The task's address.
    pub task: TaskAddress,
    /// Its `description`, one line.
    pub description: Option<String>,
    /// Who supplied it: a project file, or an extension.
    pub supplier: Supplier,
    /// The tasks it waits for directly, by address.
    pub after: Vec<TaskAddress>,
    /// Whether continuous integration runs it, as `urepo ci jobs` plans it
    /// (see [`Task::in_ci`](crate::model::Task::in_ci)).
    pub ci: bool,
    /// Whether its result is recorded, so that a run with the same key
    /// finds it current: its `cache`.
    pub cache: bool,
}

impl Graph {
    /// The tasks of the projects that [`Graph::select_projects`] selects,
    /// which `urepo task list [target]` reports with their states.
    ///
    /// # Errors
    ///
    /// When the projects cannot be selected.
    pub(crate) fn tasks_in(
        &self,
        target: Option<&str>,
        current: &Path,
    ) -> Result<Vec<TaskListEntry>, Error> {
        let mut tasks = Vec::new();
        for project in self.select_projects(target, current)? {
            for task in project.tasks.values() {
                let address = TaskAddress {
                    project: project.name.clone(),
                    task: task.name.clone(),
                };
                let after = self
                    .predecessors(&address)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect();
                tasks.push(TaskListEntry {
                    task: address,
                    description: task.description.clone(),
                    supplier: task.supplier.clone(),
                    after,
                    ci: task.in_ci(),
                    cache: task.cache,
                });
            }
        }
        Ok(tasks)
    }
}
