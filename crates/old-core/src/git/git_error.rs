//! Why git did not answer.

use thiserror::Error;

use crate::error::{ExitStatus, Fault};

/// Why git did not answer. Each caller turns it into the error of its
/// concern, which names what it asked git for.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GitError {
    /// git could not be started: the machine lacks it, or it is not on the
    /// `PATH`.
    #[error("git could not be started ({reason}); install git and put it on the PATH")]
    NotStarted {
        /// What the system reported.
        reason: String,
    },
    /// git ran and did not give the answer.
    #[error("{reason}")]
    Failed {
        /// What failed, with what git reported.
        reason: String,
    },
}

impl Fault for GitError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::NotStarted { .. } => ExitStatus::Invalid,
            Self::Failed { .. } => ExitStatus::Failed,
        }
    }
}
