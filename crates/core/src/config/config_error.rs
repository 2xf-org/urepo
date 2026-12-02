//! Why the configuration cannot be loaded.

use std::fmt::Write as _;
use std::path::PathBuf;

use thiserror::Error;

use crate::config::problem::{FileProblems, Problem};
use crate::error::{ExitStatus, Fault};

/// Why the configuration of a workspace cannot be loaded.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ConfigError {
    /// No folder from the start up to the root of the file system holds a
    /// `.urepo/urepo.toml` with a `[workspace]` table.
    #[error("no .urepo/urepo.toml with a [workspace] table in {} or any folder above it", start.display())]
    NoWorkspace {
        /// The folder the search started in.
        start: PathBuf,
    },
    /// A folder on the way up holds a root file where the root file used to
    /// live: a `urepo.toml` with a `[workspace]` table, or any
    /// `urepo.toml` beside the root file.
    #[error("{} is in the old place of the root file: the root file of a workspace is .urepo/urepo.toml and its lock file .urepo/urepo.lock, so move both there", path.display())]
    OldLayout {
        /// The file in the old place.
        path: PathBuf,
    },
    /// A file exists and cannot be read.
    #[error("{source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// What the world reported.
        source: urepo_sys::Error,
    },
    /// Files have problems; every problem of every file is here.
    #[error("{}", describe(files))]
    Problems {
        /// The files with problems, each with at least one.
        files: Vec<FileProblems>,
    },
}

impl ConfigError {
    /// A configuration error carrying problems from one file.
    pub(crate) fn single_file(path: PathBuf, problems: Vec<Problem>) -> Self {
        Self::Problems {
            files: vec![FileProblems { path, problems }],
        }
    }
}

impl Fault for ConfigError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::NoWorkspace { .. } | Self::OldLayout { .. } | Self::Problems { .. } => {
                ExitStatus::Invalid
            }
            Self::Read { .. } => ExitStatus::Failed,
        }
    }
}

/// One problem alone, or a count and then one problem per line.
fn describe(files: &[FileProblems]) -> String {
    let count: usize = files.iter().map(|file| file.problems.len()).sum();
    let lines = files
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    if count == 1 {
        return lines;
    }
    let mut text = format!("the configuration has {count} problems:");
    for line in lines.lines() {
        let _ = write!(text, "\n  - {line}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::problem::ProblemKind;

    fn missing(key: &str) -> Problem {
        Problem::new(
            Some(1),
            ProblemKind::Missing {
                key: key.to_owned(),
            },
        )
    }

    #[test]
    fn one_problem_stands_alone_and_several_follow_a_count() {
        let one =
            ConfigError::single_file(PathBuf::from("urepo.toml"), vec![missing("workspace.name")]);
        assert_eq!(
            one.to_string(),
            "urepo.toml:1: `workspace.name` is required"
        );
        let two = ConfigError::single_file(
            PathBuf::from("urepo.toml"),
            vec![missing("workspace.name"), missing("workspace.urepo")],
        );
        assert_eq!(
            two.to_string(),
            "the configuration has 2 problems:\n  - urepo.toml:1: `workspace.name` is required\n  - urepo.toml:1: `workspace.urepo` is required"
        );
    }
}
