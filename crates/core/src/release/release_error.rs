//! Why a release cannot be planned, requested or applied.

use std::path::PathBuf;

use thiserror::Error;

use crate::error::{Error, ExitStatus, Fault};
use crate::git::GitError;
use crate::model::{Commit, EnvironmentName, Gate, InstanceName, ProjectName, ReleaseAddress};

/// Why a release cannot be planned, requested or applied. A release held by
/// a gate is not an error: it is a state of the view, which exits 3.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ReleaseError {
    /// The workspace has no environment, so no branch feeds a release.
    #[error("the root file names no environment, so nothing can be released")]
    NoEnvironment,
    /// The caller lacks what a release needs of its machine: a variable
    /// such as `GITHUB_TOKEN`, or a program such as `git`.
    #[error("{reason}")]
    Setup {
        /// What is missing and how to provide it.
        reason: String,
    },
    /// GitHub did not answer, or refused.
    #[error("github: {reason}")]
    GitHub {
        /// What GitHub reported, or why it could not be asked.
        reason: String,
        /// The status GitHub answered with when it refused the request, such
        /// as 403, or `None` when it did not answer or the answer was wrong.
        status: Option<u16>,
    },
    /// The repository's history could not be read.
    #[error("the history of the repository: {reason}")]
    History {
        /// What failed.
        reason: String,
    },
    /// The target commit could not be checked out for the release's steps.
    #[error("the checkout of the commit to release: {reason}")]
    Checkout {
        /// What failed.
        reason: String,
    },
    /// The trusted records could not be looked up.
    #[error("the trusted records: {reason}")]
    Trusted {
        /// What failed.
        reason: String,
    },
    /// The tasks of `prepare` failed in the checkout a plan runs in.
    #[error("the tasks of `prepare` of {address} failed:\n{output}")]
    Prepare {
        /// The release.
        address: ReleaseAddress,
        /// What the failing tasks wrote.
        output: String,
    },
    /// The tasks of `prepare`, `before` or `finally` could not be run at all.
    #[error("the tasks of {address}: {source}")]
    Tasks {
        /// The release whose tasks they are.
        address: ReleaseAddress,
        /// What stopped them, which decides whose fault it is: the
        /// configuration's (2) or urepo's and the world's (4).
        source: Box<Error>,
    },
    /// The file that `instances` names cannot be read as a list of names.
    #[error("{}, the instances of {address}: {reason}", path.display())]
    InstancesFile {
        /// The release whose instances it holds.
        address: ReleaseAddress,
        /// The file, relative to the workspace root.
        path: PathBuf,
        /// Why it cannot be read.
        reason: String,
    },
    /// `rollout` names an instance the release does not have, or leaves one
    /// out without an asterisk.
    #[error("`release.{environment}.rollout` of `{project}`: {reason}")]
    Rollout {
        /// The project.
        project: ProjectName,
        /// The environment.
        environment: EnvironmentName,
        /// What is wrong.
        reason: String,
    },
    /// The release table has neither an `apply` command nor an extension.
    #[error("`release.{environment}` of `{project}` has no `apply` command and no `use`")]
    NoApply {
        /// The project.
        project: ProjectName,
        /// The environment.
        environment: EnvironmentName,
    },
    /// The extension a release table names with `use` does not exist, or
    /// `[workspace] skip` names it.
    #[error(
        "`release.{environment}` of `{project}` uses `{extension}`, which this workspace does not have"
    )]
    UnknownExtension {
        /// The project.
        project: ProjectName,
        /// The environment.
        environment: EnvironmentName,
        /// The extension's name.
        extension: String,
    },
    /// A command of the release table could not be started, or printed what
    /// urepo cannot read.
    #[error("the `{key}` command of {address}: {reason}")]
    Command {
        /// The release.
        address: ReleaseAddress,
        /// `apply`, `current` or `plan`.
        key: &'static str,
        /// What failed.
        reason: String,
    },
    /// A request waives a gate that cannot be waived, or gives no reason.
    #[error("{reason}")]
    Override {
        /// What is wrong with the waiver.
        reason: String,
    },
    /// A gate named in a request does not exist.
    #[error("the gate `{gate}` cannot be waived")]
    Unwaivable {
        /// The gate.
        gate: Gate,
    },
    /// A request or an approval that the release workflow cannot record: its
    /// run does not vouch for it, its approver is not one, or it leaves out a
    /// partner it must move.
    #[error("{reason}")]
    Refused {
        /// Why, and what to do instead.
        reason: String,
    },
    /// The commit of a request is not on the main branch.
    #[error("`{commit}` is not a commit of the branch `{branch}`")]
    NotOnBranch {
        /// The commit.
        commit: Commit,
        /// The main branch.
        branch: String,
    },
    /// No commit can be the target of a release.
    #[error("{address} has no target: {reason}; name one with --commit")]
    NoTarget {
        /// The release.
        address: ReleaseAddress,
        /// Why there is none.
        reason: String,
    },
    /// `--instance` names an instance the release does not have.
    #[error("{address} has no instance `{instance}`")]
    UnknownInstance {
        /// The release.
        address: ReleaseAddress,
        /// The instance.
        instance: InstanceName,
    },
}

impl ReleaseError {
    /// Converts a git failure while reading repository history.
    pub(crate) fn from_git_history(error: GitError) -> Self {
        match error {
            GitError::NotStarted { .. } => Self::Setup {
                reason: error.to_string(),
            },
            GitError::Failed { reason } => Self::History { reason },
        }
    }

    /// Converts a git failure while checking out the commit to release.
    pub(crate) fn from_git_checkout(error: GitError) -> Self {
        match error {
            GitError::NotStarted { .. } => Self::Setup {
                reason: error.to_string(),
            },
            GitError::Failed { reason } => Self::Checkout { reason },
        }
    }

    /// Converts a git failure while reading trusted records.
    pub(crate) fn from_git_trusted(error: GitError) -> Self {
        match error {
            GitError::NotStarted { .. } => Self::Setup {
                reason: error.to_string(),
            },
            GitError::Failed { reason } => Self::Trusted { reason },
        }
    }
}

impl Fault for ReleaseError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::NoEnvironment
            | Self::Setup { .. }
            | Self::InstancesFile { .. }
            | Self::Rollout { .. }
            | Self::NoApply { .. }
            | Self::UnknownExtension { .. }
            | Self::Override { .. }
            | Self::Refused { .. }
            | Self::Unwaivable { .. }
            | Self::NotOnBranch { .. }
            | Self::NoTarget { .. }
            | Self::UnknownInstance { .. } => ExitStatus::Invalid,
            Self::Tasks { source, .. } => source.exit_status(),
            Self::GitHub { .. }
            | Self::History { .. }
            | Self::Trusted { .. }
            | Self::Checkout { .. }
            | Self::Prepare { .. }
            | Self::Command { .. } => ExitStatus::Failed,
        }
    }
}
