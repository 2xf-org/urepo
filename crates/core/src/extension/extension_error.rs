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
    /// The extension tried and failed, such as a command that exited with a
    /// nonzero status.
    #[error("the extension `{extension}` failed to answer `{question}`: {reason}")]
    Failed {
        /// The extension.
        extension: ExtensionName,
        /// The question it was asked.
        question: Question,
        /// What it reported, such as a command's standard error.
        reason: String,
    },
    /// The command a local extension's file names for a question could not
    /// start: the shell found no such program or may not execute it (its
    /// status 127 or 126). The file is wrong, not urepo.
    #[error(
        "the extension `{extension}` cannot start its command for `{question}`, `{command}`: \
         {reason}; its extension file names this command, so make the program it runs exist and \
         be executable (`chmod +x`)"
    )]
    Unstartable {
        /// The extension.
        extension: ExtensionName,
        /// The question it was asked.
        question: Question,
        /// The command as the extension file writes it.
        command: String,
        /// What the shell reported.
        reason: String,
    },
    /// The answer does not match the extension message schema, or has an unknown version.
    #[error(
        "the extension `{extension}` answered `{question}` with a message urepo cannot read: {reason}"
    )]
    Malformed {
        /// The extension.
        extension: ExtensionName,
        /// The question it was asked.
        question: Question,
        /// Why the message was refused.
        reason: String,
    },
}

impl Fault for ExtensionError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Unavailable { .. } | Self::Unstartable { .. } => ExitStatus::Invalid,
            Self::Failed { .. } | Self::Malformed { .. } => ExitStatus::Failed,
        }
    }
}
