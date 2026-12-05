//! Why `urepo config init` writes nothing.

use std::path::PathBuf;

use thiserror::Error;

use crate::error::{ExitStatus, Fault};

/// Why `urepo config init` refused or failed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InitError {
    /// The folder already holds a root file.
    #[error("{} already has a .urepo/urepo.toml with a [workspace] table; init does not overwrite it", folder.display())]
    AlreadyWorkspace {
        /// The folder.
        folder: PathBuf,
    },
    /// A folder above holds a root file, so this folder is a project's.
    #[error("{} is inside the workspace at {}; run init at its root or leave it as a project", folder.display(), root.display())]
    InsideWorkspace {
        /// The folder.
        folder: PathBuf,
        /// The workspace above it.
        root: PathBuf,
    },
    /// The folder holds a project file, and a workspace root holds none.
    #[error("{} is a urepo.toml without a [workspace] table, and the root of a workspace holds no urepo.toml; init does not touch it", path.display())]
    ProjectFile {
        /// The file.
        path: PathBuf,
    },
    /// The workspace has no valid name.
    #[error("`{name}` is not a valid workspace name: {reason}; pass a name")]
    Name {
        /// The folder's name, or the name passed.
        name: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The world refused to write or to look at a file.
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file or folder.
        path: PathBuf,
        /// What the world reported.
        source: urepo_sys::Error,
    },
}

impl Fault for InitError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::AlreadyWorkspace { .. }
            | Self::InsideWorkspace { .. }
            | Self::ProjectFile { .. }
            | Self::Name { .. } => ExitStatus::Invalid,
            Self::Write { .. } => ExitStatus::Failed,
        }
    }
}
