//! A worktree's identity and the compose project it gives its stacks.

use std::path::PathBuf;

use serde::Serialize;

use crate::model::{Workspace, WorkspaceName};

/// One checkout of the workspace, which owns one compose project for all
/// its stacks and a block of ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Worktree {
    /// The workspace's name.
    pub workspace: WorkspaceName,
    /// The absolute folder that holds the root file.
    pub folder: PathBuf,
    /// The first eight hexadecimal characters of the BLAKE3 hash of the
    /// absolute path.
    pub identifier: String,
    /// The compose project of every stack of the worktree:
    /// `urepo-<workspace>-<identifier>`, in lower case with `.` as `_`, as
    /// compose accepts it.
    pub compose_project: String,
}

impl Worktree {
    /// The worktree whose root file is in `workspace.folder`.
    #[must_use]
    pub fn of(workspace: &Workspace) -> Self {
        let hash = blake3::hash(workspace.folder.to_string_lossy().as_bytes()).to_hex();
        let identifier = hash.as_str()[..8].to_owned();
        let name = workspace
            .name
            .as_str()
            .to_ascii_lowercase()
            .replace('.', "_");
        Self {
            workspace: workspace.name.clone(),
            folder: workspace.folder.clone(),
            compose_project: format!("urepo-{name}-{identifier}"),
            identifier,
        }
    }
}
