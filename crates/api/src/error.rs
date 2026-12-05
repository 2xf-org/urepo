//! What an extension can answer in place of an answer.

use thiserror::Error;

/// Why an extension cannot answer a question. The message is for a person:
/// it says what is wrong, where, and what corrects it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct ExtensionError {
    /// What is wrong.
    pub message: String,
}

impl ExtensionError {
    /// An error that says `message`.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
