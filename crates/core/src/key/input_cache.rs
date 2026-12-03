//! Short-lived cache of workspace tree walks and file hashes shared across key
//! computations while no task modifies the workspace.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::model::Hash;

/// Workspace tree listings and file content hashes reused across tasks within
/// one survey or one quiescent wave of a run.
///
/// The cache never persists across runs and never caches errors. A caller that
/// executes a task or restores outputs clears it before computing later keys.
#[derive(Debug, Default)]
pub(crate) struct InputCache {
    /// Sorted workspace-relative files of each walked project folder.
    pub(crate) trees: BTreeMap<PathBuf, Vec<String>>,
    /// Sorted workspace-relative files under each folder a pattern from the
    /// workspace root walked, nested projects' files included.
    pub(crate) whole_trees: BTreeMap<PathBuf, Vec<String>>,
    /// Executable bit and BLAKE3 hash of each read file, or `None` when the
    /// path is absent or is a link that does not resolve to a readable file.
    pub(crate) files: BTreeMap<String, Option<(bool, Hash)>>,
}

impl InputCache {
    /// Drops all cached trees and file hashes after the workspace may have
    /// changed.
    pub(crate) fn clear(&mut self) {
        self.trees.clear();
        self.whole_trees.clear();
        self.files.clear();
    }
}
