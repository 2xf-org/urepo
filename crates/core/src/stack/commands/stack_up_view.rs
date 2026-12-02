//! The view of `urepo stack up`.

use serde::Serialize;

use crate::error::{ExitStatus, Exits};
use crate::model::{DryRun, ProjectName};
use crate::stack::commands::stack_commands::StackCommands;
use crate::stack::ports::port_assignment::{PortAssignment, PortBlock};
use crate::stack::worktree::Worktree;

/// The command that follows the output of one selected stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FollowStep {
    /// The selected project.
    pub project: ProjectName,
    /// The command, as its program followed by its arguments.
    pub command: Vec<String>,
}

/// The commands that make sure the worktree's network exists, each as its
/// program followed by its arguments.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkSteps {
    /// The command that finds the network.
    pub find: Vec<String>,
    /// The command that creates it, run only when `find` finds none.
    pub create: Vec<String>,
}

/// The stacks that `urepo stack up` started, in the order it started them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackUpView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether nothing was started.
    pub dry_run: DryRun,
    /// The worktree the stacks belong to.
    pub worktree: Worktree,
    /// The worktree's block of host ports; `None` in a dry run, and when no
    /// stack names a port.
    pub block: Option<PortBlock>,
    /// Each port name with its port; empty in a dry run.
    pub ports: Vec<PortAssignment>,
    /// What runs once for the worktree before the first stack: the
    /// network is looked for, and created only when it is missing.
    pub network: NetworkSteps,
    /// The stacks, each after the stacks it requires.
    pub stacks: Vec<StackCommands>,
    /// The stacks that came up, in the order they did; empty in a dry run.
    pub started: Vec<ProjectName>,
    /// The stack that failed to come up, which ended the sequence: the
    /// command exits 1, and the stacks of `started` stay up.
    pub failure: Option<StackFailure>,
    /// What following the selected stacks runs, which `Stacks::follow` does;
    /// empty when a stack failed.
    pub follow: Vec<FollowStep>,
}

/// A stack that the driver refused to bring up. Its compose file and
/// services belong to the workspace, so this counts as a task-level failure
/// (exit status 1) rather than an internal urepo failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StackFailure {
    /// The project whose stack failed.
    pub project: ProjectName,
    /// What was being done: `create its network` or `start`.
    pub step: String,
    /// Why, as one line that names the command and its status.
    pub reason: String,
    /// What the command printed, in the order it printed it.
    pub output: String,
}

impl StackUpView {
    /// The projects whose output `Stacks::follow` follows: the ones the
    /// target selected, without the ones they only require.
    #[must_use]
    pub fn followed(&self) -> Vec<ProjectName> {
        self.follow
            .iter()
            .map(|step| step.project.clone())
            .collect()
    }
}

/// 1 when a stack failed to start.
impl Exits for StackUpView {
    fn exit_status(&self) -> ExitStatus {
        if self.failure.is_some() {
            ExitStatus::TaskFailed
        } else {
            ExitStatus::Success
        }
    }
}
