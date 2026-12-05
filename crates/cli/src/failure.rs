//! Why a command did not do what it was asked.

use urepo_core::config::ConfigError;
use urepo_core::deploy::DeployError;
use urepo_core::git::GitError;
use urepo_core::project::ProjectError;
use urepo_core::task::TaskError;

/// The exit status of a command that a person typed wrong, or of a
/// repository that urepo cannot read.
pub(crate) const USAGE: u8 = 2;

/// The exit status of a task that failed, or of a deploy that did not
/// happen.
pub(crate) const FAILED: u8 = 1;

/// What the command prints on standard error, and its exit status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    /// What is wrong, and what corrects it.
    pub(crate) message: String,
    /// The exit status.
    pub(crate) status: u8,
}

impl Failure {
    /// A failure of what a person typed.
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: USAGE,
        }
    }

    /// A failure of the work itself.
    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: FAILED,
        }
    }
}

impl From<ConfigError> for Failure {
    fn from(error: ConfigError) -> Self {
        Self::usage(error.to_string())
    }
}

impl From<ProjectError> for Failure {
    fn from(error: ProjectError) -> Self {
        Self::usage(error.to_string())
    }
}

impl From<GitError> for Failure {
    fn from(error: GitError) -> Self {
        Self::failed(error.to_string())
    }
}

impl From<TaskError> for Failure {
    fn from(error: TaskError) -> Self {
        match error {
            TaskError::Machine(_) => Self::failed(error.to_string()),
            TaskError::Ambiguous { .. }
            | TaskError::Unknown { .. }
            | TaskError::NoProject { .. }
            | TaskError::NoTask { .. }
            | TaskError::Circle { .. }
            | TaskError::Unsupported { .. } => Self::usage(error.to_string()),
        }
    }
}

impl From<DeployError> for Failure {
    fn from(error: DeployError) -> Self {
        match error {
            DeployError::Address { .. }
            | DeployError::NoProject { .. }
            | DeployError::NoEnvironment { .. }
            | DeployError::NotDeployed { .. }
            | DeployError::NoExtension { .. }
            | DeployError::Unsupported { .. } => Self::usage(error.to_string()),
            DeployError::NothingToTake { .. }
            | DeployError::NoChange { .. }
            | DeployError::Refused { .. }
            | DeployError::Checkout { .. }
            | DeployError::BuildCommit { .. }
            | DeployError::EmptyBuild { .. }
            | DeployError::NoBuild { .. }
            | DeployError::Busy { .. }
            | DeployError::Lost { .. }
            | DeployError::Build { .. }
            | DeployError::Run { .. }
            | DeployError::Forge(_)
            | DeployError::History(_)
            | DeployError::Machine(_) => Self::failed(error.to_string()),
        }
    }
}

impl From<urepo_sys::Error> for Failure {
    fn from(error: urepo_sys::Error) -> Self {
        Self::failed(error.to_string())
    }
}
