//! What can be wrong in `urepo.toml`, with its line and its fix.

use std::fmt::{self, Display};

use thiserror::Error;

/// One thing wrong in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The line, from 1, or `None` when it belongs to the whole file.
    pub line: Option<usize>,
    /// What is wrong.
    pub message: String,
    /// What corrects it.
    pub fix: String,
}

/// Why `urepo.toml` cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ConfigError {
    /// No `urepo.toml` is in the folder or above it.
    #[error("no urepo.toml is in this folder or above it\n  fix: urepo init")]
    Missing,
    /// The file cannot be read.
    #[error(
        "cannot read urepo.toml: {reason}\n  fix: make urepo.toml a UTF-8 text file that urepo can read"
    )]
    Unreadable {
        /// What the system reported.
        reason: String,
    },
    /// A `urepo.toml` is below the root.
    #[error(
        "{path}: urepo reads only the urepo.toml at the root\n  fix: move what it holds into {}, and remove {path}",
        project.as_ref().map_or_else(|| "urepo.toml".to_owned(), |project| format!("[project.{project}] of urepo.toml"))
    )]
    Nested {
        /// Its path from the root.
        path: String,
        /// The project whose folder holds it, or `None`.
        project: Option<String>,
    },
    /// The file has problems.
    #[error("{}", lines(problems))]
    Problems {
        /// Every problem, in the order of the file.
        problems: Vec<Problem>,
    },
}

/// Writes each problem as `urepo.toml:<line>: <message>` with its fix below.
fn lines(problems: &[Problem]) -> String {
    let mut text = String::new();
    for (index, problem) in problems.iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&problem.to_string());
    }
    text
}

impl Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "urepo.toml:{line}: {}", self.message)?,
            None => write!(formatter, "urepo.toml: {}", self.message)?,
        }
        write!(formatter, "\n  fix: {}", self.fix)
    }
}
