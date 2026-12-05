//! An extension that is a program: urepo starts it, writes one question to
//! it as JSON, and reads one answer.

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use futures::future::{self, Either};
use serde::de::DeserializeOwned;
use urepo_api::ExtensionError;
use urepo_api::question::{Answered, Asked, Question};
use urepo_sys::{Command, Finished, Input, Kind, Output, Sys, Variables};

/// How many lines of what a program wrote to its standard error a failure
/// shows.
const SHOWN_LINES: usize = 10;

/// Which variables of the caller a program sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Only `PATH` and `HOME`, for a program whose answer urepo keeps.
    Few,
    /// Every variable, for a deploy, which reads the secrets of its
    /// environment.
    All,
}

/// The program of one extension, such as `urepo-lang-go`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Program {
    /// The name of the program, as `[tools]` pins it.
    pub(crate) name: String,
    /// The folder that the program starts in: the root of the repository.
    pub(crate) root: PathBuf,
    /// The variables that it sees.
    pub(crate) seen: Seen,
    /// How long urepo waits for one answer.
    pub(crate) limit: Duration,
}

impl Program {
    /// The path of the program: the first file of its name in a folder of
    /// `PATH`.
    ///
    /// # Errors
    ///
    /// When no folder of `PATH` holds it.
    pub(crate) fn locate(&self, sys: &dyn Sys) -> Result<PathBuf, ExtensionError> {
        let separator = sys.platform().operating_system.path_separator();
        let path = sys.variable("PATH").unwrap_or_default();
        path.split(separator)
            .filter(|folder| !folder.is_empty())
            .map(|folder| Path::new(folder).join(&self.name))
            .find(|program| {
                matches!(
                    sys.metadata(program),
                    Ok(Some(metadata)) if metadata.kind != Kind::Folder
                )
            })
            .ok_or_else(|| {
                ExtensionError::new(format!(
                    "{name} is pinned in [tools], and no program {name} is on PATH\n  fix: urepo install",
                    name = self.name
                ))
            })
    }

    /// Asks `question`, and reads the answer of its version.
    ///
    /// # Errors
    ///
    /// When the program is not on `PATH` or cannot start, when it fails or
    /// does not answer within the limit, and when urepo cannot read its
    /// answer or its version.
    pub(crate) async fn ask<T: DeserializeOwned>(
        &self,
        sys: &dyn Sys,
        question: Question,
    ) -> Result<T, ExtensionError> {
        let ask = asked_name(&question);
        let program = self.locate(sys)?;
        let text = serde_json::to_vec(&Asked::new(question)).map_err(|error| {
            self.wrong(&ask, &format!("urepo cannot write the question: {error}"))
        })?;
        let variables = match self.seen {
            Seen::Few => Variables::only(sys, &["PATH", "HOME"]),
            Seen::All => Variables::all(sys),
        };
        let mut child = sys
            .spawn(Command {
                program: program.to_string_lossy().into_owned(),
                arguments: Vec::new(),
                folder: self.root.clone(),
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
        Answered::<T>::read(&answer).map_err(|error| {
            ExtensionError::new(format!(
                "{name} answered {ask}, and {error}",
                name = self.name
            ))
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
    if seconds >= 60 && seconds % 60 == 0 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}
