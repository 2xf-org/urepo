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

/// A failure as `--json` prints it: its problems, in the shape of
/// `urepo check --json`.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct FailureView<'a> {
    problems: Vec<ProblemView<'a>>,
}

/// One problem of a failure.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct ProblemView<'a> {
    /// The file that has the problem, such as `urepo.toml`, or `None`.
    file: Option<&'a str>,
    /// Its line, from 1, or `None`.
    line: Option<usize>,
    /// What is wrong.
    problem: String,
    /// What corrects it, or an empty string.
    fix: &'a str,
}

impl<'a> ProblemView<'a> {
    /// The problem that `first`, the first line of it, starts, with the
    /// file and the line when it starts with them, such as `urepo.toml:3: `.
    fn starting(first: &'a str) -> Self {
        let mut view = Self {
            file: None,
            line: None,
            problem: first.to_owned(),
            fix: "",
        };
        let Some((file, rest)) = first.split_once(':') else {
            return view;
        };
        let names_a_file =
            !file.is_empty() && file.contains('.') && !file.contains([' ', '@', '\t']);
        if !names_a_file {
            return view;
        }
        if let Some((line, rest)) = rest.split_once(": ")
            && let Ok(line) = line.parse()
        {
            view.file = Some(file);
            view.line = Some(line);
            view.problem = rest.to_owned();
        } else if let Some(rest) = rest.strip_prefix(' ') {
            view.file = Some(file);
            view.problem = rest.to_owned();
        }
        view
    }
}

impl Failure {
    /// The failure as JSON, `{"problems": [...]}`. A problem ends with its
    /// `fix:` line, so a message of several problems gives several.
    pub(crate) fn json(&self) -> String {
        let mut problems: Vec<ProblemView<'_>> = Vec::new();
        let mut open = false;
        for line in self.message.trim_end().lines() {
            if let Some(fix) = line.strip_prefix("  fix: ")
                && let Some(last) = problems.last_mut()
            {
                last.fix = fix;
                open = false;
            } else if let Some(last) = problems.last_mut().filter(|_| open) {
                last.problem.push('\n');
                last.problem.push_str(line);
            } else {
                problems.push(ProblemView::starting(line));
                open = true;
            }
        }
        let mut text =
            serde_json::to_string_pretty(&FailureView { problems }).expect("a failure is JSON");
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
    /// An error of the machine, with the fix that fits its kind.
    fn from(error: urepo_sys::Error) -> Self {
        let text = error.to_string();
        if text.contains("\n  fix: ") {
            return Self::failed(text);
        }
        let fix = match &error {
            urepo_sys::Error::NotFound { .. } => {
                "run the command in a folder that exists, in the repository".to_owned()
            }
            urepo_sys::Error::File { action, path, .. } => format!(
                "give urepo the right to {action} {}, then run the command again",
                path.display()
            ),
            urepo_sys::Error::Process { program, .. } => {
                format!("put {program} on PATH, then run the command again")
            }
            urepo_sys::Error::Network { .. } => {
                "check the network, then run the command again".to_owned()
            }
            urepo_sys::Error::Host { .. } => {
                "run the command again from a folder that exists".to_owned()
            }
        };
        Self::failed(format!("{text}\n  fix: {fix}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_as_json_is_a_list_of_problems_each_with_its_place_and_fix() {
        let json = |message: &str| -> serde_json::Value {
            serde_json::from_str(&Failure::usage(message).json()).unwrap()
        };
        assert_eq!(
            json("build is not a command\n  fix: urepo help"),
            serde_json::json!({"problems": [
                {"file": null, "line": null, "problem": "build is not a command", "fix": "urepo help"}
            ]})
        );
        assert_eq!(
            json(
                "urepo.toml:3: environments names \"q a\", which is not a name that you can type\n  fix: write each environment with letters, digits, _, and -\nurepo.toml:4: environments names \"x@y\", which is not a name that you can type\n  fix: write each environment with letters, digits, _, and -\n"
            ),
            serde_json::json!({"problems": [
                {"file": "urepo.toml", "line": 3, "problem": "environments names \"q a\", which is not a name that you can type", "fix": "write each environment with letters, digits, _, and -"},
                {"file": "urepo.toml", "line": 4, "problem": "environments names \"x@y\", which is not a name that you can type", "fix": "write each environment with letters, digits, _, and -"}
            ]})
        );
        assert_eq!(
            json(
                "a/urepo.toml: urepo reads only the urepo.toml at the root\n  fix: remove a/urepo.toml"
            ),
            serde_json::json!({"problems": [
                {"file": "a/urepo.toml", "line": null, "problem": "urepo reads only the urepo.toml at the root", "fix": "remove a/urepo.toml"}
            ]})
        );
        assert_eq!(
            json("c@qa failed:\n  [ERROR] no token\nc@qa still runs 8d2c7f0"),
            serde_json::json!({"problems": [
                {"file": null, "line": null, "problem": "c@qa failed:\n  [ERROR] no token\nc@qa still runs 8d2c7f0", "fix": ""}
            ]})
        );
    }

    #[test]
    fn an_error_of_the_machine_gets_the_fix_of_its_kind() {
        let failure = Failure::from(urepo_sys::Error::Process {
            program: "git".to_owned(),
            reason: "not found".to_owned(),
        });
        assert_eq!(
            failure.message,
            "cannot run `git`: not found\n  fix: put git on PATH, then run the command again"
        );
        let failure = Failure::from(urepo_sys::Error::Host {
            reason: "HOME names no folder\n  fix: set HOME".to_owned(),
        });
        assert_eq!(failure.message, "HOME names no folder\n  fix: set HOME");
    }
}
