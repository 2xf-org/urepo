//! An extension that is a program: urepo starts it, writes one question to
//! it as JSON, and reads one answer.

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::future::{self, Either};
use serde::de::DeserializeOwned;
use urepo_api::ExtensionError;
use urepo_api::question::{Answered, Asked, Question};
use urepo_sys::{Command, Finished, Input, Output, Sys, Variables};

use crate::extension::PinnedPrograms;

/// How many lines of what a program wrote to its standard error a failure
/// shows.
const SHOWN_LINES: usize = 10;

/// The program of one extension, such as `urepo-lang-go`.
#[derive(Clone)]
pub(crate) struct Program {
    /// The name of the program, as `[tools]` pins it.
    pub(crate) name: String,
    /// The folder that the program starts in when the question names no
    /// other: the root of the repository.
    pub(crate) root: PathBuf,
    /// How long urepo waits for one answer.
    pub(crate) limit: Duration,
    /// Where the pinned tools are.
    pub(crate) pinned: Arc<dyn PinnedPrograms>,
}

impl Program {
    /// The path of the program, from the pinned tool of its name.
    ///
    /// # Errors
    ///
    /// When the tool cannot be installed, or has no such program.
    pub(crate) async fn locate(&self, sys: &dyn Sys) -> Result<PathBuf, ExtensionError> {
        self.pinned.program(sys, &self.name).await
    }

    /// Asks `question` in the root of the repository, with `PATH` and
    /// `HOME` and no other variable, and reads the answer of its version.
    ///
    /// # Errors
    ///
    /// As [`ask_in`](Self::ask_in).
    pub(crate) async fn ask<T: DeserializeOwned>(
        &self,
        sys: &dyn Sys,
        question: Question,
    ) -> Result<T, ExtensionError> {
        self.ask_in(sys, question, &self.root, &[]).await
    }

    /// Asks `question` in `folder`, with `PATH`, `HOME`, and the variables
    /// that `secrets` names, and no other variable, and reads the answer of
    /// its version.
    ///
    /// # Errors
    ///
    /// When the pinned tool of the program cannot be installed, when the
    /// program cannot start, when it fails or
    /// does not answer within the limit, and when urepo cannot read its
    /// answer or its version.
    pub(crate) async fn ask_in<T: DeserializeOwned>(
        &self,
        sys: &dyn Sys,
        question: Question,
        folder: &Path,
        secrets: &[&str],
    ) -> Result<T, ExtensionError> {
        let ask = asked_name(&question);
        let program = self.locate(sys).await?;
        let text = serde_json::to_vec(&Asked::new(question)).map_err(|error| {
            self.wrong(&ask, &format!("urepo cannot write the question: {error}"))
        })?;
        let variables = Variables::only(sys, &["PATH", "HOME"]).with_caller(sys, secrets);
        let mut child = sys
            .spawn(Command {
                program: program.to_string_lossy().into_owned(),
                arguments: Vec::new(),
                folder: folder.to_path_buf(),
                variables: variables.into(),
                input: Input::Bytes(text),
                output: Output::Captured,
            })
            .map_err(|error| {
                ExtensionError::new(format!(
                    "{name} cannot start: {error}\n  fix: make {path} a program that can run",
                    name = self.name,
                    path = program.display()
                ))
            })?;
        let finished = {
            let finish = pin!(child.finish());
            let limit = sys.sleep(self.limit);
            match future::select(finish, limit).await {
                Either::Left((finished, _)) => Some(finished),
                Either::Right(_) => None,
            }
        };
        let Some(finished) = finished else {
            let _ = child.stop();
            return Err(self.wrong(&ask, &format!("it did not answer in {}", shown(self.limit))));
        };
        let finished = finished.map_err(|error| self.wrong(&ask, &error.to_string()))?;
        if !finished.exit.success() {
            return Err(self.wrong(&ask, &format!("it {}{}", finished.exit, tail(&finished))));
        }
        let answer = String::from_utf8_lossy(&finished.stdout()).into_owned();
        Answered::<T>::read(&answer).map_err(|source| {
            ExtensionError::new(format!("{name} answered {ask}: {source}", name = self.name))
        })
    }

    /// A failure of the program on the question `ask`, for `reason`.
    pub(crate) fn wrong(&self, ask: &str, reason: &str) -> ExtensionError {
        ExtensionError::new(format!(
            "{name} cannot answer {ask}: {reason}\n  fix: correct {name}, or pin a version of it that answers",
            name = self.name
        ))
    }
}

/// The name of `question`, as `ask` writes it.
fn asked_name(question: &Question) -> String {
    match question {
        Question::Find(_) => "find",
        Question::Tasks(_) => "tasks",
        Question::Build(_) => "build",
        Question::Run(_) => "run",
        Question::Verify(_) => "verify",
    }
    .to_owned()
}

/// The end of what a program wrote to its standard error, on lines of their
/// own, or nothing when it wrote nothing there.
fn tail(finished: &Finished) -> String {
    let error = String::from_utf8_lossy(&finished.stderr()).into_owned();
    let lines: Vec<&str> = error
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(SHOWN_LINES);
    lines[start..]
        .iter()
        .map(|line| format!("\n    {line}"))
        .collect()
}

/// `duration` as a person reads it, such as `5m` or `30s`.
fn shown(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 60 && seconds.is_multiple_of(60) {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}
