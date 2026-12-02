//! The one way the core starts git.

use std::path::Path;

use urepo_sys::{Command, Input, Output, Sys, Variables};

use crate::git::git_error::GitError;

/// The caller's variables git needs to find its configuration. Git gets
/// these, an answer in English and no prompt, and nothing else, so that no
/// credential reaches it.
const INHERITED: [&str; 6] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "GIT_CONFIG_GLOBAL",
];

/// A git process that ran to its end.
pub(crate) struct Ran {
    /// Its exit status, or `None` when a signal ended it.
    pub(crate) status: Option<i32>,
    /// What it printed on standard output.
    pub(crate) stdout: Vec<u8>,
    /// What it printed on standard error, trimmed.
    pub(crate) stderr: String,
}

impl Ran {
    /// Whether git exited with status 0.
    pub(crate) fn succeeded(&self) -> bool {
        self.status == Some(0)
    }

    /// Standard output as text.
    ///
    /// # Errors
    ///
    /// When git printed bytes that are not UTF-8.
    pub(crate) fn text(&self) -> Result<&str, GitError> {
        std::str::from_utf8(&self.stdout).map_err(|_| GitError::Failed {
            reason: "git printed text that is not UTF-8".to_owned(),
        })
    }
}

/// Runs `git` with `arguments` in `folder` to its end.
///
/// # Errors
///
/// [`GitError::NotStarted`] when git cannot be started, and
/// [`GitError::Failed`] when it is lost while it runs. A git that exits with
/// a failure is a [`Ran`], which its caller reads.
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
    let mut child = sys.spawn(command).map_err(|error| GitError::NotStarted {
        reason: error.to_string(),
    })?;
    let finished = child.finish().await.map_err(|error| GitError::Failed {
        reason: format!("git was lost while it ran: {error}"),
    })?;
    Ok(Ran {
        status: finished.exit.status,
        stdout: finished.stdout(),
        stderr: String::from_utf8_lossy(&finished.stderr())
            .trim()
            .to_owned(),
    })
}
