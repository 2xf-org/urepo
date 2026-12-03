//! Files `urepo config init` writes beside the root file.

use std::path::PathBuf;

use crate::actions::{self, StoreCredentials};

/// A file that `urepo config init` writes beside the root file, such as a
/// workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileToWrite {
    /// The path relative to the workspace root.
    pub path: PathBuf,
    /// The contents.
    pub bytes: Vec<u8>,
}

/// The standard scaffold files written by `urepo config init`: the GitHub
/// Actions workflow templates, which reach the store the way `credentials`
/// says.
#[must_use]
pub fn default_files(credentials: StoreCredentials) -> Vec<FileToWrite> {
    actions::workflow_files(credentials)
        .into_iter()
        .map(|(path, text)| FileToWrite {
            path: path.into(),
            bytes: text.as_bytes().to_vec(),
        })
        .collect()
}
