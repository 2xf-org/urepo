//! Why the inputs of a key cannot be read.

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::ignore::IgnoreFileError;

/// Why [`InputFiles`](crate::key::InputFiles) cannot hash a task's inputs.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum KeyError {
    /// A pattern of `inputs` is not a glob.
    #[error("the input pattern `{pattern}` of {project} is not a glob: {reason}")]
    Pattern {
        /// The pattern as written.
        pattern: String,
        /// The project folder, relative to the workspace.
        project: String,
        /// What the glob parser reported.
        reason: String,
    },
    /// The world refused to list or read an input.
    #[error(transparent)]
    Sys(#[from] urepo_sys::Error),
}

/// An ignore file that cannot be read is a refusal of the world, as an input
/// that cannot be read is.
impl From<IgnoreFileError> for KeyError {
    fn from(error: IgnoreFileError) -> Self {
        Self::Sys(error.source)
    }
}

impl Fault for KeyError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Pattern { .. } => ExitStatus::Invalid,
            Self::Sys(_) => ExitStatus::Failed,
        }
    }
}
