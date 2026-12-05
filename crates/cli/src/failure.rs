//! Why a command did not do what it was asked. The file of a command
//! turns the errors of its track into a [`Failure`].

use serde::Serialize;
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

/// A failure as `--json` prints it.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct FailureView<'a> {
    error: &'a str,
    fix: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

impl Failure {
    /// The failure as JSON, `{"error": ..., "fix": ...}`, with `file` and
    /// `line` when the message starts with them, such as `urepo.toml:3: `.
    pub(crate) fn json(&self) -> String {
        let (error, fix) = self
            .message
            .split_once("\n  fix: ")
            .unwrap_or((&self.message, ""));
        let mut view = FailureView {
            error,
            fix,
            file: None,
            line: None,
        };
        if let Some((file, rest)) = error.split_once(':')
            && let Some((line, rest)) = rest.split_once(": ")
            && let Ok(line) = line.parse()
            && !file.is_empty()
            && !file.contains(char::is_whitespace)
        {
            view.file = Some(file);
            view.line = Some(line);
            view.error = rest;
        }
        let mut text = serde_json::to_string_pretty(&view).expect("a failure is JSON");
        text.push('\n');
        text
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_as_json_has_its_error_its_fix_and_its_place() {
        let json = |message: &str| -> serde_json::Value {
            serde_json::from_str(&Failure::usage(message).json()).unwrap()
        };
        assert_eq!(
            json("build is not a command\n  fix: urepo help"),
            serde_json::json!({"error": "build is not a command", "fix": "urepo help"})
        );
        assert_eq!(
            json(
                "urepo.toml:3: tools.node is \"24\", which is not an exact version\n  fix: write tools.node = \"24.18.0\""
            ),
            serde_json::json!({
                "error": "tools.node is \"24\", which is not an exact version",
                "fix": "write tools.node = \"24.18.0\"",
                "file": "urepo.toml",
                "line": 3
            })
        );
        assert_eq!(
            json("c@prod cannot take 3e1f0c2: qa never ran it"),
            serde_json::json!({"error": "c@prod cannot take 3e1f0c2: qa never ran it", "fix": ""})
        );
    }
}
