//! The view of `urepo stack logs`.

use serde::Serialize;

use crate::error::{ExitStatus, Exits};
use crate::model::{DryRun, ProjectName};
use crate::stack::commands::follow_ending::FollowEnding;

/// The stack whose output `urepo stack logs` followed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackLogsView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether nothing was followed.
    pub dry_run: DryRun,
    /// The project that owns the stack.
    pub project: ProjectName,
    /// The compose project name of the stack.
    pub compose_project: String,
    /// The command that follows it, as its program followed by its arguments.
    pub command: Vec<String>,
    /// Why following ended; `None` in a dry run. A failure exits 1.
    pub ending: Option<FollowEnding>,
}

/// 1 when following the output stopped on a refusal.
impl Exits for StackLogsView {
    fn exit_status(&self) -> ExitStatus {
        match self.ending {
            Some(FollowEnding::Failed { .. }) => ExitStatus::TaskFailed,
            Some(FollowEnding::Stopped) | None => ExitStatus::Success,
        }
    }
}
