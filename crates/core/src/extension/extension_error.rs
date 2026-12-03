//! Why an extension did not answer.

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::extension::message::Question;
use crate::model::ExtensionName;

/// Why an extension did not answer a question, or cannot be enabled.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ExtensionError {
    /// The root file enables an extension that neither `urepo` nor
    /// `.urepo/extensions` has.
    #[error("the extension `{name}` is enabled, but neither urepo nor .urepo/extensions has it")]
    Unavailable {
        /// The name the root file enables.
        name: ExtensionName,
    },
    /// The extension tried and failed, such as a program it runs that exited
    /// with a nonzero status.
    #[error("the extension `{extension}` failed to answer `{question}`: {reason}")]
    Failed {
        /// The extension.
        extension: ExtensionName,
        /// The question it was asked.
        question: Question,
        /// What it reported, such as a command's standard error.
        reason: String,
    },
}

impl Fault for ExtensionError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Unavailable { .. } => ExitStatus::Invalid,
            Self::Failed { .. } => ExitStatus::Failed,
        }
    }
}
