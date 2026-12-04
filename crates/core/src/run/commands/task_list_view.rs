//! The view of `urepo task list [target]` with whether each task is current.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, Exits};
use crate::graph::TaskListEntry;
use crate::key::InputCache;
use crate::model::TaskAddress;
use crate::run::commands::task_state::{Reason, TaskState};
use crate::run::scheduler::Scheduler;
use crate::run::survey::{self, Surveyed};
use crate::run::task_run_request::StoreUse;

/// The tasks of the selected projects, by address, each with its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskListView {
    /// The version of the view.
    pub v: u32,
    /// The tasks, by address.
    pub tasks: Vec<TaskStatusEntry>,
}

/// One task of `urepo task list`: the graph's row and whether it is current.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskStatusEntry {
    /// The task, its description and its supplier.
    #[serde(flatten)]
    pub entry: TaskListEntry,
    /// `current` when its key has a record; `failed` when it has none and
    /// this machine kept a failure of the key; otherwise `stale`, `waiting`
    /// for a task that would run, `not_applicable` here, or `key_unknown`
    /// when a tool it needs is not locked.
    pub state: TaskState,
    /// Why it is in that state.
    pub reason: Reason,
}

impl Scheduler<'_> {
    /// `urepo task list [target]`: the graph's task list for the projects
    /// [`Graph::select_projects`](crate::graph::Graph::select_projects) selects in
    /// `folder`, with each task's state. A cached task whose key has no
    /// record and a failure in the local store is `failed`, with how its
    /// process ended. Nothing runs and nothing is written.
    ///
    /// # Errors
    ///
    /// When the projects cannot be selected, a key cannot be computed for a
    /// reason other than a tool missing from the lock file, or the store
    /// cannot be read.
    ///
    /// # Panics
    ///
    /// Never: the plan holds every listed task.
    pub async fn task_list(
        &self,
        sys: &dyn Sys,
        target: Option<&str>,
        folder: &Path,
    ) -> Result<TaskListView, Error> {
        let list = self.graph.tasks_in(target, folder)?;
        let listed: Vec<_> = list.iter().map(|entry| entry.task.clone()).collect();
        let plan = self.graph.task_order(&listed);
        let cache = Mutex::new(InputCache::load(sys, &self.graph.workspace().folder));
        let surveyed = survey::survey(
            sys,
            self.keying(),
            self.store.local().records(),
            &plan,
            StoreUse::Use,
            &BTreeSet::new(),
            &cache,
        )
        .await?;
        cache
            .lock()
            .expect("input cache lock is only held for non-panicking map operations")
            .save(sys, &self.graph.workspace().folder);
        let mut by_task: BTreeMap<TaskAddress, Surveyed> = plan.into_iter().zip(surveyed).collect();
        let mut tasks = Vec::with_capacity(list.len());
        for entry in list {
            let state_entry = by_task
                .remove(&entry.task)
                .expect("a plan holds every listed task");
            let (state, reason) = match state_entry {
                Surveyed::Stale {
                    document,
                    reason: Reason::Unrecorded,
                } => match self.store.local().failure(&document.key()).await? {
                    Some(failure) => (
                        TaskState::Failed,
                        Reason::Exited {
                            status: failure.status,
                        },
                    ),
                    None => (TaskState::Stale, Reason::Unrecorded),
                },
                other => other.into_state_and_reason(),
            };
            tasks.push(TaskStatusEntry {
                entry,
                state,
                reason,
            });
        }
        Ok(TaskListView { v: 1, tasks })
    }
}

impl Exits for TaskListView {}
