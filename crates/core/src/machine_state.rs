//! Where urepo keeps the state of this machine, which no configuration
//! names and git never tracks: `.urepo/local` in each worktree, and
//! `.urepo` in the home folder.

use std::path::{Path, PathBuf};

use urepo_sys::Sys;

/// The folder of a worktree's machine state, relative to its root. The
/// `.urepo/.gitignore` that `urepo config init` writes ignores it.
pub(crate) const LOCAL: &str = ".urepo/local";

/// `.urepo/local` in the worktree at `root`.
pub(crate) fn local(root: &Path) -> PathBuf {
    root.join(LOCAL)
}

/// The extensions' last answers.
pub(crate) fn discovery_cache(root: &Path) -> PathBuf {
    local(root).join("graph.json")
}

/// The key documents this machine last saw, one file per task.
pub(crate) fn last_keys(root: &Path) -> PathBuf {
    local(root).join("keys")
}

/// The ports assigned to the worktree's stacks.
pub(crate) fn port_assignments(root: &Path) -> PathBuf {
    local(root).join("ports.toml")
}

/// The check workflow's trail when no remote store is in use, which a
/// workflow carries between its jobs as an artifact.
pub(crate) fn trail(root: &Path) -> PathBuf {
    local(root).join("trail")
}

/// The trees of other commits, checked out beside the workspace.
pub(crate) fn commit_trees(root: &Path) -> PathBuf {
    local(root).join("trees")
}

/// Whether the relative `path` lies in a `.urepo/local` folder at any
/// depth, which holds machine state and is never an input.
pub(crate) fn is_local(path: &str) -> bool {
    path.match_indices(LOCAL).any(|(start, _)| {
        let end = start + LOCAL.len();
        (start == 0 || path[..start].ends_with('/'))
            && (end == path.len() || path[end..].starts_with('/'))
    })
}

/// `~/.urepo`, which every worktree of this machine shares.
///
/// # Errors
///
/// When the machine has no home folder.
fn home(sys: &dyn Sys) -> urepo_sys::Result<PathBuf> {
    Ok(sys.home_folder()?.join(".urepo"))
}

/// The local store.
///
/// # Errors
///
/// When the machine has no home folder.
pub(crate) fn store(sys: &dyn Sys) -> urepo_sys::Result<PathBuf> {
    Ok(home(sys)?.join("store"))
}

/// The installed tools.
///
/// # Errors
///
/// When the machine has no home folder.
pub(crate) fn tools(sys: &dyn Sys) -> urepo_sys::Result<PathBuf> {
    Ok(home(sys)?.join("tools"))
}

/// The releases of `urepo` that workspaces pin, one folder per version.
///
/// # Errors
///
/// When the machine has no home folder.
pub(crate) fn versions(sys: &dyn Sys) -> urepo_sys::Result<PathBuf> {
    Ok(home(sys)?.join("versions"))
}

/// The leases of port blocks, one file per block.
///
/// # Errors
///
/// When the machine has no home folder.
pub(crate) fn port_leases(sys: &dyn Sys) -> urepo_sys::Result<PathBuf> {
    Ok(home(sys)?.join("ports"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_state_is_local_at_any_depth_and_nowhere_else() {
        assert!(is_local(".urepo/local/graph.json"));
        assert!(is_local("apps/hub/.urepo/local/image-hub.digest"));
        assert!(!is_local(".urepo/extensions/cmake.toml"));
        assert!(!is_local("local/.urepo"));
        assert!(!is_local("x.urepo/local/a"));
        assert!(!is_local(".urepo/locale/a"));
        assert!(is_local("a/.urepo/local"));
    }
}
