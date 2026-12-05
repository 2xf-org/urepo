//! The one way the core starts git.

use std::path::Path;

use thiserror::Error;
use urepo_api::HistoryError;
use urepo_sys::{Command, Input, Output, Sys, Variables};

/// The variables of the caller that git needs to find its configuration.
/// Git gets these, an answer in English, and no prompt, and nothing else, so
/// that no credential reaches it.
const INHERITED: [&str; 6] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "GIT_CONFIG_GLOBAL",
];

/// Why git did not answer.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GitError {
    /// The shell gives no `PATH`, so no program can be found.
    #[error(
        "PATH is not set, so urepo cannot find git\n  fix: set PATH to the folders of your programs, such as PATH=/usr/bin:/bin"
    )]
    NoPath,
    /// The folder is in no git repository.
    #[error("this folder is not in a git repository\n  fix: cd into the repository, or git init")]
    NotARepository,
    /// Git did not start.
    #[error("cannot run git: {reason}\n  fix: install git, and put it on your PATH")]
    NotStarted {
        /// What the system reported.
        reason: String,
    },
    /// Git refused.
    #[error(
        "git {arguments} failed: {reason}\n  fix: run git {arguments}, and correct what git reports"
    )]
    Failed {
        /// The arguments that git refused.
        arguments: String,
        /// What git printed.
        reason: String,
    },
}

impl From<GitError> for HistoryError {
    fn from(error: GitError) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

/// What git printed, and whether it succeeded.
pub(crate) struct Ran {
    /// Whether git exited with status 0.
    pub(crate) succeeded: bool,
    /// What it printed on standard output.
    pub(crate) stdout: String,
    /// The bytes that it printed on standard output, as they are.
    pub(crate) bytes: Vec<u8>,
    /// What it printed on standard error, trimmed.
    pub(crate) stderr: String,
}

/// Runs `git` with `arguments` in `folder` to its end.
///
/// # Errors
///
/// [`GitError::NotStarted`] when git cannot start or is lost, or
/// [`GitError::NoPath`] then when the shell gives no `PATH`. A git that
/// exits with a failure is a [`Ran`], which its caller reads.
pub(crate) async fn run(sys: &dyn Sys, folder: &Path, arguments: &[&str]) -> Result<Ran, GitError> {
    let command = Command {
        program: "git".to_owned(),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        folder: folder.to_path_buf(),
        variables: Variables::only(sys, &INHERITED)
            .with("LC_ALL", "C")
            .with("GIT_TERMINAL_PROMPT", "0")
            .into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let not_started = |error: urepo_sys::Error| {
        if sys.variable("PATH").is_none_or(|path| path.is_empty()) {
            GitError::NoPath
        } else {
            GitError::NotStarted {
                reason: error.to_string(),
            }
        }
    };
    let mut child = sys.spawn(command).map_err(not_started)?;
    let finished = child.finish().await.map_err(not_started)?;
    let bytes = finished.stdout();
    Ok(Ran {
        succeeded: finished.exit.success(),
        stdout: String::from_utf8_lossy(&bytes).into_owned(),
        bytes,
        stderr: String::from_utf8_lossy(&finished.stderr())
            .trim()
            .to_owned(),
    })
}

/// Runs `git` with `arguments` in `folder`, and returns what it printed.
///
/// # Errors
///
/// [`GitError::Failed`] when git exits with a failure, and
/// [`GitError::NotStarted`] when it cannot start.
pub(crate) async fn output(
    sys: &dyn Sys,
    folder: &Path,
    arguments: &[&str],
) -> Result<String, GitError> {
    let ran = run(sys, folder, arguments).await?;
    if ran.succeeded {
        Ok(ran.stdout)
    } else {
        Err(GitError::Failed {
            arguments: arguments.join(" "),
            reason: ran.stderr,
        })
    }
}
