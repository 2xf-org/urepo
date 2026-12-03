//! Why `urepo-import mise` writes nothing.

use std::path::PathBuf;

use thiserror::Error;

use urepo_core::config::Problem;
use urepo_core::{ExitStatus, Fault};

/// Why `urepo-import mise` refused or failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ImportError {
    /// A folder to import has no `mise.toml`.
    #[error("{} does not exist", path.display())]
    NoMise {
        /// The file.
        path: PathBuf,
    },
    /// A `mise.toml` is not TOML.
    #[error("{} is not valid TOML: {reason}", path.display())]
    NotToml {
        /// The file.
        path: PathBuf,
        /// What the parser reported.
        reason: String,
    },
    /// An import would leave a file that urepo cannot read, so nothing is
    /// written.
    #[error("importing would leave {} with {} problems: {}", path.display(), problems.len(), summary(problems))]
    Invalid {
        /// The file.
        path: PathBuf,
        /// Its problems.
        problems: Vec<Problem>,
    },
    /// The world refused to read or write a file.
    #[error("cannot read or write {}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What the world reported.
        source: urepo_sys::Error,
    },
    /// The workspace, its graph or its tool catalog cannot be loaded.
    #[error(transparent)]
    Workspace(#[from] urepo_core::Error),
}

/// The problems on one line each.
fn summary(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

impl Fault for ImportError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::NoMise { .. } | Self::NotToml { .. } | Self::Invalid { .. } => {
                ExitStatus::Invalid
            }
            Self::Io { .. } => ExitStatus::Failed,
            Self::Workspace(error) => error.exit_status(),
        }
    }
}
