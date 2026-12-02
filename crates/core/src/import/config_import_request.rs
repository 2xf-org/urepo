//! What `urepo config import mise` is asked to do.

use crate::model::DryRun;
use crate::model::ToolName;

/// The arguments of [`mise`](crate::import::mise).
pub struct ConfigImportRequest<'call> {
    /// The folders of the workspace's projects, relative to the workspace
    /// root and written with `/`. The command takes them from the graph.
    pub projects: &'call [String],
    /// The folders of projects whose own `mise.toml` is imported too,
    /// relative to the workspace root. The workspace's `mise.toml` is always
    /// imported.
    pub folders: &'call [String],
    /// The tools of urepo's catalog.
    pub known_tools: &'call [ToolName],
    /// Whether to write.
    pub dry_run: DryRun,
}
