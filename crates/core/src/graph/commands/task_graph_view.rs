//! The view of `urepo task graph [target]`: the selected tasks, the tasks they
//! wait for, and the edges between them.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::graph::graph::Graph;
use crate::model::TaskAddress;

/// A part of the task graph: the tasks of the selected projects and every
/// task they wait for, directly or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskGraphView {
    /// The version of the view.
    pub v: u32,
    /// The tasks, each after the tasks it waits for.
    pub nodes: Vec<TaskGraphNode>,
    /// Every edge between two of the nodes, by address of `to`, then of `from`.
    pub edges: Vec<TaskGraphEdge>,
}

/// One task of the graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskGraphNode {
    /// The task's address.
    pub task: TaskAddress,
    /// Whether the target selected it, rather than a selected task waiting
    /// for it.
    pub selected: bool,
}

/// `to` waits for `from` to finish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskGraphEdge {
    /// The task that finishes first.
    pub from: TaskAddress,
    /// The task that waits.
    pub to: TaskAddress,
}

impl Graph {
    /// The view of `urepo task graph [target]`: the tasks of the projects that
    /// [`Graph::select_projects`] selects, with what they wait for.
    ///
    /// # Errors
    ///
    /// When the projects cannot be selected.
    pub fn task_graph(&self, target: Option<&str>, current: &Path) -> Result<TaskGraphView, Error> {
        let mut selected: BTreeSet<TaskAddress> = BTreeSet::new();
        for project in self.select_projects(target, current)? {
            for task in project.tasks.keys() {
                selected.insert(TaskAddress {
                    project: project.name.clone(),
                    task: task.clone(),
                });
            }
        }
        let order = self.task_order(&selected);
        let mut edges = Vec::new();
        for to in &order {
            for from in self.predecessors(to).into_iter().flatten() {
                edges.push(TaskGraphEdge {
                    from: from.clone(),
                    to: to.clone(),
                });
            }
        }
        edges.sort_by(|left, right| (&left.to, &left.from).cmp(&(&right.to, &right.from)));
        let nodes = order
            .into_iter()
            .map(|task| TaskGraphNode {
                selected: selected.contains(&task),
                task,
            })
            .collect();
        Ok(TaskGraphView { v: 1, nodes, edges })
    }
}

impl Exits for TaskGraphView {}
