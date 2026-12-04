//! Why a command of the check workflow cannot do what it was asked.

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::model::TaskAddress;

/// Why `urepo ci jobs` or `urepo ci run` cannot start. A task that fails is
/// not an error: it is a state of the view, which exits 1.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CiError {
    /// A task's runner label names no platform, and the task names none.
    #[error(
        "{task} runs on `{runner}`, which names no platform urepo knows: set `platform` beside `runner` to the runner's platform, such as \"linux-aarch64\""
    )]
    NoPlatform {
        /// The task.
        task: TaskAddress,
        /// Its runner label.
        runner: String,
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

impl Fault for CiError {
    fn exit_status(&self) -> ExitStatus {
        ExitStatus::Invalid
    }
}
