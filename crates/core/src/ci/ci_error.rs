//! Why a command of the check workflow cannot do what it was asked.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::model::{TaskAddress, words};

/// Why `urepo ci jobs` or `urepo ci run` cannot start. A task that fails is
/// not an error: it is a state of the view, which exits 1.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CiError {
    /// The runner labels of these tasks name no platform, and the tasks
    /// name none.
    #[error(
        "no platform is known for the runner of {}: declare it once in the root file, such as `[runner.{}]` with `platform = \"linux-x86_64\"`, or set `platform` beside the task's `runner`",
        on_runners(tasks),
        tasks.values().next().map_or("", String::as_str)
    )]
    NoPlatform {
        /// Each task, with its runner label.
        tasks: BTreeMap<TaskAddress, String>,
    },
    /// `urepo ci run` was given a runner label and group with no task.
    #[error("no task of the group `{group}` runs on `{runner}`")]
    UnknownJob {
        /// The label as given.
        runner: String,
        /// The group as given.
        group: String,
    },
    /// `urepo ci run` runs on another platform than its tasks are keyed for.
    #[error(
        "{task} is keyed for {expected}, and this runner is {found}: set `platform` beside its `runner` to {found}"
    )]
    WrongPlatform {
        /// The task.
        task: TaskAddress,
        /// The platform its key is computed for.
        expected: String,
        /// This machine's platform.
        found: String,
    },
}

/// Each task with its runner label, such as ``hub:test (`linux-8cpu`)``.
fn on_runners(tasks: &BTreeMap<TaskAddress, String>) -> String {
    words::names(
        tasks
            .iter()
            .map(|(task, runner)| format!("{task} (`{runner}`)")),
    )
}

impl Fault for CiError {
    fn exit_status(&self) -> ExitStatus {
        ExitStatus::Invalid
    }
}
