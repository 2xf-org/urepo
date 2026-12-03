//! Files `urepo config init` writes beside the root file.

use std::path::PathBuf;

use crate::actions::{self, StoreCredentials};
use crate::tool::UREPO_SCRIPT;

/// A file that `urepo config init` writes beside the root file, such as the `urepo`
/// script that pins the version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileToWrite {
    /// The path relative to the workspace root.
    pub path: PathBuf,
    /// The contents.
    pub bytes: Vec<u8>,
    /// Whether the file is executable.
    pub executable: bool,
}

/// The standard scaffold files written by `urepo config init`: the `urepo` wrapper
/// script and the GitHub Actions workflow templates, which reach the store
/// the way `credentials` says.
#[must_use]
pub fn default_files(credentials: StoreCredentials) -> Vec<FileToWrite> {
    let mut files = vec![FileToWrite {
        path: "urepo".into(),
        bytes: UREPO_SCRIPT.as_bytes().to_vec(),
        executable: true,
    }];
    files.extend(
        actions::workflow_files(credentials)
            .into_iter()
            .map(|(path, text)| FileToWrite {
                path: path.into(),
                bytes: text.as_bytes().to_vec(),
                executable: false,
            }),
    );
    files
}
