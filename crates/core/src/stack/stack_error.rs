//! Why a stack cannot be started, stopped, or inspected.

use std::path::PathBuf;

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::model::ProjectName;
use crate::stack::stack_driver::DriverError;

/// Why a stack command refused or failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StackError {
    /// The root file does not enable the extension that drives stacks.
    #[error(
        "stacks need the compose extension; add `compose` to `extensions` in .urepo/urepo.toml"
    )]
    ComposeNotEnabled,
    /// A target selects projects, and none of them or of the projects they
    /// require has a stack.
    #[error("no project in `{target}` or among the projects it requires has a [stack] table")]
    NoStack {
        /// The target as given, or `.` for the current folder.
        target: String,
    },
    /// Projects require each other in a cycle.
    #[error("projects require each other in a cycle: {}", cycle.iter().map(ToString::to_string).collect::<Vec<_>>().join(" -> "))]
    RequiresCycle {
        /// The cycle, which ends with the project it starts with.
        cycle: Vec<ProjectName>,
    },
    /// The stacks of the workspace name more ports than a block holds.
    #[error("the stacks name {count} ports, and a worktree has a block of {limit}")]
    TooManyPorts {
        /// How many port names the stacks declare.
        count: usize,
        /// How many ports a block holds.
        limit: usize,
    },
    /// Two port names export one variable.
    #[error("port `{first}` and port `{second}` both export {variable}; rename one of them")]
    VariableCollision {
        /// The variable.
        variable: String,
        /// One port, as `project:port`.
        first: String,
        /// The other.
        second: String,
    },
    /// Every block of the machine is leased.
    #[error("every block of host ports is leased{}", stale_advice(stale))]
    NoFreeBlock {
        /// Lease files that name a worktree that no longer exists.
        stale: Vec<PathBuf>,
    },
    /// `.urepo/local/ports.toml` cannot be read.
    #[error("cannot read {}: {reason}", path.display())]
    PortsFile {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The driver could not do one step of one stack: the world refused, as
    /// when Docker is not installed, compose refused to stop a stack or list
    /// its services, or its answer could not be read. A stack that fails to
    /// come up is a state of [`StackUpView`](crate::stack::StackUpView) instead.
    #[error("the stack of `{project}` failed to {step}: {source}")]
    Driver {
        /// The project whose stack failed.
        project: ProjectName,
        /// What was being done: `create its network`, `start`, `stop`,
        /// `list its services`, or `follow its output`.
        step: &'static str,
        /// Why, with what compose printed.
        source: Box<DriverError>,
    },
    /// The world refused a call.
    #[error(transparent)]
    Sys(#[from] urepo_sys::Error),
}

impl Fault for StackError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::ComposeNotEnabled
            | Self::NoStack { .. }
            | Self::RequiresCycle { .. }
            | Self::TooManyPorts { .. }
            | Self::VariableCollision { .. } => ExitStatus::Invalid,
            Self::NoFreeBlock { .. }
            | Self::PortsFile { .. }
            | Self::Driver { .. }
            | Self::Sys(_) => ExitStatus::Failed,
        }
    }
}

/// The remedy for a full machine, when some leases are stale.
fn stale_advice(stale: &[PathBuf]) -> String {
    if stale.is_empty() {
        return String::new();
    }
    let files: Vec<String> = stale
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    format!(
        "; these leases name worktrees that no longer exist, and removing their files frees the blocks: {}",
        files.join(", ")
    )
}
