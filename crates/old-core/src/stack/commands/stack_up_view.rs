//! The view of `urepo stack up`.

use serde::Serialize;

use crate::error::{ExitStatus, Exits};
use crate::model::{DryRun, ProjectName};
use crate::stack::ports::port_assignment::{PortAssignment, PortBlock};
use crate::stack::worktree::Worktree;

/// The stacks that `urepo stack up` started with one compose call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackUpView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether nothing was started.
    pub dry_run: DryRun,
    /// The worktree the stacks belong to.
    pub worktree: Worktree,
    /// The worktree's block of host ports; `None` when no stack names a port.
    pub block: Option<PortBlock>,
    /// Each port name with its port.
    pub ports: Vec<PortAssignment>,
    /// The projects whose stacks start, each after the projects it requires.
    pub projects: Vec<ProjectName>,
    /// The command that starts them, as its program followed by its
    /// arguments.
    pub command: Vec<String>,
    /// Why compose refused to start them, which exits 1.
    pub failure: Option<StackFailure>,
    /// The command that follows their output once they are up, which
    /// `Stacks::follow` runs.
    pub follow: Vec<String>,
}

/// Compose's refusal to start the stacks. Their compose files and services
/// belong to the workspace, so this counts as a task-level failure (exit
/// status 1) rather than an internal urepo failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackFailure {
    /// Why, as one line that names the command and its status.
    pub reason: String,
    /// What the command printed, in the order it printed it.
    pub output: String,
}

/// 1 when the stacks failed to start.
impl Exits for StackUpView {
    fn exit_status(&self) -> ExitStatus {
        if self.failure.is_some() {
            ExitStatus::TaskFailed
        } else {
            ExitStatus::Success
        }
    }
}
