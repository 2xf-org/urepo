//! Files an extension generates from the configuration.

use std::path::PathBuf;

/// A file that an extension generates from the configuration, such as a
/// workflow. `urepo config init` writes it beside the root file, `urepo
/// config workflows` writes it again, and `urepo config check` compares it
/// with the file in the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileToWrite {
    /// The path relative to the workspace root.
    pub path: PathBuf,
    /// The contents.
    pub bytes: Vec<u8>,
}
