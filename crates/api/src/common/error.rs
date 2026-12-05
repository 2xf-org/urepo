//! What an extension, or a folder of the core, can answer in place of an
//! answer.

use thiserror::Error;

/// Why an extension, or a folder of the core, cannot answer a question. The
/// message is for a person: it says what is wrong, where, and what corrects
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ExtensionError {
    /// The question has an answer, and it is a failure.
    #[error("{message}")]
    Failed {
        /// What is wrong, with a `fix:` line.
        message: String,
    },
    /// This urepo does not answer the question yet.
    #[error("{what} is not built yet in this urepo\n  fix: use a urepo that has {what}")]
    NotBuilt {
        /// What is not built, as a person reads it, such as `urepo up`.
        what: String,
    },
}

impl ExtensionError {
    /// A failure that says `message`, with its fix.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
        }
    }

    /// The answer of a question that this urepo does not answer yet.
    #[must_use]
    pub fn not_built(what: impl Into<String>) -> Self {
        Self::NotBuilt { what: what.into() }
    }

    /// A [`BoxFuture`](urepo_sys::BoxFuture) that answers
    /// [`not_built`](Self::not_built), for the default method of a question.
    #[must_use]
    pub fn later<'a, T: Send + 'a>(
        what: &'static str,
    ) -> urepo_sys::BoxFuture<'a, Result<T, Self>> {
        Box::pin(async move { Err(Self::not_built(what)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_that_is_not_built_names_the_fix() {
        assert_eq!(
            ExtensionError::not_built("urepo up").to_string(),
            "urepo up is not built yet in this urepo\n  fix: use a urepo that has urepo up"
        );
    }
}
