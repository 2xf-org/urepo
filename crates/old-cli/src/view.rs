//! How a view reaches the terminal: as one JSON document or as text.

use std::fmt::{self, Display, Formatter};

use serde::Serialize;
use urepo_old_core::{Error, Exits, Fault as _};
use urepo_old_ext::WorkflowError;

use crate::exit::Exit;

/// A view of the core, which every command prints. The JSON is the view's
/// own serialization; the text and the exit status are what its group adds.
pub(crate) trait View: Serialize + Exits {
    /// The view as text for a person, without a trailing line break.
    fn text(&self) -> String;
}

/// What a command prints on standard output, and how it ends.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Report {
    /// The text or the JSON document, without a trailing line break.
    pub(crate) body: String,
    /// The status the command ends with.
    pub(crate) exit: Exit,
    /// Whether the body was already printed, as `urepo stack up` prints it
    /// before it follows the stacks.
    pub(crate) silent: bool,
}

/// Why a command stopped: nobody confirmed a destructive action.
#[derive(Debug)]
pub(crate) enum Refused {
    /// There is no terminal to ask on and `--yes` was not given.
    NoTerminal {
        /// What would have been asked, without its full stop.
        question: String,
    },
    /// The person answered something other than `yes`.
    Declined,
}

impl Display for Refused {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTerminal { question } => write!(
                formatter,
                "{question}; there is no terminal to ask on, so pass --yes to confirm"
            ),
            Self::Declined => formatter.write_str("not confirmed, so nothing was done"),
        }
    }
}

impl std::error::Error for Refused {}

/// What `error` says, then each cause it does not already state. urepo's
/// errors write their cause into their own message.
pub(crate) fn message(error: &anyhow::Error) -> String {
    let mut message = error.to_string();
    for cause in error.chain().skip(1) {
        let cause = cause.to_string();
        if !message.contains(&cause) {
            message.push_str(": ");
            message.push_str(&cause);
        }
    }
    message
}

/// The document `--json` prints when a command fails.
#[derive(Debug, Serialize)]
pub(crate) struct FailureView {
    v: u32,
    error: String,
}

impl FailureView {
    /// The failure of `error`, as [`message`] writes it.
    pub(crate) fn new(error: &anyhow::Error) -> Self {
        Self::of(message(error))
    }

    /// A failure that says `error`.
    pub(crate) const fn of(error: String) -> Self {
        Self { v: 1, error }
    }
}

/// The exit status an error leads to: what the core says for its own errors,
/// 2 for a confirmation that was refused or a file of the repository that no
/// workflow can hold, and 4 for anything else.
pub(crate) fn exit_of(error: &anyhow::Error) -> Exit {
    let unreadable = matches!(
        error.downcast_ref::<WorkflowError>(),
        Some(WorkflowError::Read { .. })
    );
    if error.is::<Refused>() || (error.is::<WorkflowError>() && !unreadable) {
        return Exit::INVALID;
    }
    error
        .downcast_ref::<Error>()
        .map_or(Exit::FAILED, |error| Exit::from(error.exit_status()))
}

#[cfg(test)]
mod tests {
    use urepo_old_core::config::ConfigError;

    use super::*;

    #[test]
    fn a_cause_the_message_already_states_is_written_once() {
        let path = std::path::PathBuf::from("/work/.git/info/exclude");
        let source = urepo_sys::Error::File {
            action: "read",
            path: path.clone(),
            reason: "Not a directory".to_owned(),
        };
        let error = anyhow::Error::from(urepo_old_core::graph::GraphError::Read { path, source });
        assert_eq!(
            message(&error),
            "cannot read /work/.git/info/exclude: Not a directory"
        );
    }

    #[test]
    fn a_failure_document_starts_with_its_version() {
        let error = anyhow::anyhow!("no workspace");
        let text = serde_json::to_string(&FailureView::new(&error)).unwrap();
        assert_eq!(text, r#"{"v":1,"error":"no workspace"}"#);
    }

    #[test]
    fn a_core_error_exits_by_its_fault_and_any_other_error_exits_4() {
        let wrong = anyhow::Error::from(Error::from(ConfigError::NoWorkspace {
            start: "/work".into(),
        }));
        assert_eq!(exit_of(&wrong), Exit::INVALID);
        assert_eq!(exit_of(&anyhow::anyhow!("broken pipe")), Exit::FAILED);
    }
}
