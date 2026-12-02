//! Core views and rows for the tests of the views.

use urepo_core::graph::TaskListEntry;
use urepo_core::model::{Gate, Hash, Supplier, TaskAddress};
use urepo_core::release::{
    DeploymentState, DisagreeingProject, Disagreement, GateReport, GateState, ReleaseStatusRow,
    ReleaseStatusView, StatusGroup,
};
use urepo_core::run::{Reason, TaskState, TaskStatusEntry};

use crate::panes::{Document, ReleasePane, TaskRow};

/// The entry `urepo task list` prints for `task`, in `state`.
pub(crate) fn entry(task: &str, state: TaskState) -> TaskStatusEntry {
    TaskStatusEntry {
        entry: TaskListEntry {
            task: address(task),
            description: Some(format!("the {task} task")),
            supplier: Supplier::Explicit,
        },
        state,
        reason: Reason::Unrecorded,
    }
}

/// The address `text`.
pub(crate) fn address(text: &str) -> TaskAddress {
    text.parse().expect("the fixture's address is valid")
}

/// A row of `task` in `state`, which asks for no confirmation.
pub(crate) fn row(task: &str, state: TaskState) -> TaskRow {
    TaskRow::new(entry(task, state), /* confirms */ false)
}

/// A row of `task` that is stale and has `confirm`.
pub(crate) fn confirming(task: &str) -> TaskRow {
    TaskRow::new(entry(task, TaskState::Stale), /* confirms */ true)
}

/// A release status of `hub/api` held by its window in `prod`, with two
/// projects disagreeing about a contract.
pub(crate) fn release() -> ReleaseStatusView {
    let commit = |text: &str| text.parse().expect("the fixture's commit is valid");
    ReleaseStatusView {
        v: 1,
        rows: vec![
            ReleaseStatusRow {
                project: "hub/api".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                instance: None,
                live: Some(commit("7c1e0d4a9b1f")),
                latest: Some(DeploymentState::Success),
                desired: Some(commit("a3f9c2d41e07")),
                held_by: Some(GateReport {
                    gate: Gate::Window,
                    state: GateState::Held,
                    reason: "outside the window".to_owned(),
                }),
                contracts: Vec::new(),
            },
            ReleaseStatusRow {
                project: "portal".parse().expect("a project"),
                environment: "dev".parse().expect("an environment"),
                instance: None,
                live: None,
                latest: None,
                desired: None,
                held_by: None,
                contracts: Vec::new(),
            },
        ],
        groups: vec![
            StatusGroup {
                project: "hub/api".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                first: 0,
                instances: 1,
                uniform: false,
            },
            StatusGroup {
                project: "portal".parse().expect("a project"),
                environment: "dev".parse().expect("an environment"),
                first: 1,
                instances: 1,
                uniform: true,
            },
        ],
        disagreements: vec![Disagreement {
            contract: "wire".parse().expect("a contract"),
            environment: "prod".parse().expect("an environment"),
            instance: None,
            projects: vec![DisagreeingProject {
                project: "hub/api".parse().expect("a project"),
                live: commit("7c1e0d4a9b1f"),
                hash: Hash::of(b"one"),
                latest: Some(DeploymentState::Success),
            }],
            reason: "the older one is released first".to_owned(),
        }],
    }
}

/// A document of two tasks in `state` and `other`, with the fixture's
/// release status.
pub(crate) fn document() -> Document {
    let mut document = Document::new(vec![
        row("hub/api:build", TaskState::Current),
        row("hub/api:test", TaskState::Stale),
    ]);
    document.set_release(ReleasePane::Available { status: release() });
    document
}
