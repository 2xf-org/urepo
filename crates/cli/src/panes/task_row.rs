//! One task of the tasks pane.

use serde::Serialize;
use urepo_core::model::TaskAddress;
use urepo_core::run::{TaskState, TaskStatusEntry};

/// A task with its state from the core's `urepo task list` view, and what the
/// views add: whether it asks a person, whether it is running, and the lines
/// it wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct TaskRow {
    /// The address, description, supplier and state, as `urepo --json task list`
    /// prints them.
    #[serde(flatten)]
    pub(crate) status: TaskStatusEntry,
    /// Whether the task has `confirm`, so that a view never starts it.
    pub(crate) confirm: bool,
    /// Whether its commands are running now.
    pub(crate) running: bool,
    /// The lines it wrote in the last run this view started, without escape
    /// sequences.
    pub(crate) output: Vec<String>,
    /// Whether this row's `failed` or `blocked` state came from an in-process
    /// run, so a post-run reload preserves it when the store reports `stale`
    /// (for instance a blocked task or an uncached failure).
    #[serde(skip)]
    pub(crate) keep_failure: bool,
}

impl TaskRow {
    /// A row for `status` that has not run.
    pub(crate) const fn new(status: TaskStatusEntry, confirm: bool) -> Self {
        Self {
            status,
            confirm,
            running: false,
            output: Vec::new(),
            keep_failure: false,
        }
    }

    /// The task's address.
    pub(crate) const fn address(&self) -> &TaskAddress {
        &self.status.entry.task
    }

    /// The task's state.
    pub(crate) const fn state(&self) -> TaskState {
        self.status.state
    }

    /// The word the views show for the row: `running` while its commands
    /// run, and the word of its state otherwise.
    pub(crate) const fn word(&self) -> &'static str {
        if self.running {
            "running"
        } else {
            self.status.state.as_str()
        }
    }
}
