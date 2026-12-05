//! Why a command did not do what it was asked. The file of a command
//! turns the errors of its track into a [`Failure`].

use urepo_core::git::GitError;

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

impl From<GitError> for Failure {
    fn from(error: GitError) -> Self {
        Self::failed(error.to_string())
    }
}

impl From<urepo_sys::Error> for Failure {
    fn from(error: urepo_sys::Error) -> Self {
        Self::failed(error.to_string())
    }
}
