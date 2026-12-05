//! What can be wrong in a configuration file, with its line.

use std::fmt::{self, Display};
use std::path::PathBuf;

use serde::Serialize;

use crate::model::relative_path;

/// One thing wrong in a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The line it is on, from 1, or `None` when it belongs to the whole file.
    pub line: Option<usize>,
    /// What is wrong.
    #[serde(flatten)]
    pub kind: ProblemKind,
}

impl Problem {
    /// The problem `kind` at `line`.
    #[must_use]
    pub const fn new(line: Option<usize>, kind: ProblemKind) -> Self {
        Self { line, kind }
    }
}

impl Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(formatter)
    }
}

/// What is wrong. Keys are written as dotted paths from the top of the file,
/// such as `environment.prod.after`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProblemKind {
    /// The file is not TOML.
    Syntax {
        /// What the parser reported.
        reason: String,
    },
    /// A key that its table does not have.
    UnknownKey {
        /// The key as written.
        key: String,
        /// The known key of that table nearest to it in spelling.
        nearest: Option<String>,
    },
    /// A key that urepo removed.
    Removed {
        /// The key as written.
        key: String,
        /// What to do in its place.
        instead: &'static str,
    },
    /// A lock file that an older urepo wrote, which this one cannot read.
    OlderLock,
    /// A value of the wrong type.
    WrongType {
        /// The key.
        key: String,
        /// The type the key wants, such as `a list of strings`.
        wants: &'static str,
    },
    /// A required key that is absent.
    Missing {
        /// The key.
        key: String,
    },
    /// A file in a folder of `.urepo` that holds files of another kind.
    Misplaced {
        /// What belongs in the folder.
        belongs: String,
    },
    /// A value of the right type that breaks a rule.
    Invalid {
        /// The key.
        key: String,
        /// The rule it breaks.
        reason: String,
    },
}

impl ProblemKind {
    /// The key the problem is about, or `None` when it is about the whole file.
    #[must_use]
    pub fn key(&self) -> Option<&str> {
        match self {
            Self::Syntax { .. } | Self::Misplaced { .. } | Self::OlderLock => None,
            Self::UnknownKey { key, .. }
            | Self::Removed { key, .. }
            | Self::WrongType { key, .. }
            | Self::Missing { key }
            | Self::Invalid { key, .. } => Some(key),
        }
    }
}

impl Display for ProblemKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { reason } => write!(formatter, "not valid TOML: {reason}"),
            Self::UnknownKey {
                key,
                nearest: Some(nearest),
            } => write!(
                formatter,
                "unknown key `{key}`; the nearest known key is `{nearest}`"
            ),
            Self::UnknownKey { key, nearest: None } => write!(formatter, "unknown key `{key}`"),
            Self::Removed { key, instead } => write!(formatter, "`{key}` was removed: {instead}"),
            Self::OlderLock => {
                formatter.write_str("written by an older urepo; run `urepo tool lock`")
            }
            Self::WrongType { key, wants } => write!(formatter, "`{key}` wants {wants}"),
            Self::Missing { key } => write!(formatter, "`{key}` is required"),
            Self::Misplaced { belongs } => write!(formatter, "only {belongs} belongs here"),
            Self::Invalid { key, reason } => write!(formatter, "`{key}`: {reason}"),
        }
    }
}

/// Every problem of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileProblems {
    /// The file, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// Its problems, in the order they were found.
    pub problems: Vec<Problem>,
}

/// Writes one line per problem, as `path:line: problem`.
impl Display for FileProblems {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, problem) in self.problems.iter().enumerate() {
            if index > 0 {
                formatter.write_str("\n")?;
            }
            match problem.line {
                Some(line) => write!(formatter, "{}:{line}: {problem}", self.path.display())?,
                None => write!(formatter, "{}: {problem}", self.path.display())?,
            }
        }
        Ok(())
    }
}

/// One file and its problems.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileCheck {
    /// The file, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// Its problems, in the order they were found.
    pub problems: Vec<ProblemView>,
}

/// A problem with the sentence its text rendering prints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProblemView {
    /// The line, from 1, when the problem has one.
    pub line: Option<usize>,
    /// The problem as one sentence.
    pub message: String,
    /// The problem's kind and its fields.
    #[serde(flatten)]
    pub kind: ProblemKind,
}

impl From<Problem> for ProblemView {
    fn from(problem: Problem) -> Self {
        Self {
            line: problem.line,
            message: problem.kind.to_string(),
            kind: problem.kind,
        }
    }
}
