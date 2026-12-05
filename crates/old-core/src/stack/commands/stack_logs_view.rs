//! The view of `urepo stack logs`.

use serde::Serialize;

use crate::error::{ExitStatus, Exits};
use crate::model::ProjectName;
use crate::stack::commands::follow_ending::FollowEnding;

/// The stacks whose output `urepo stack logs` followed: a project's and
/// those it requires.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackLogsView {
    /// The version of this view, 1.
    pub v: u32,
    /// The project whose stack is followed.
    pub project: ProjectName,
    /// The command that follows it, as its program followed by its arguments.
    pub command: Vec<String>,
    /// Why following ended. A failure exits 1.
    pub ending: FollowEnding,
}

/// 1 when following the output stopped on a refusal.
impl Exits for StackLogsView {
    fn exit_status(&self) -> ExitStatus {
        match self.ending {
            FollowEnding::Failed { .. } => ExitStatus::TaskFailed,
            FollowEnding::Stopped => ExitStatus::Success,
        }
    }
}
