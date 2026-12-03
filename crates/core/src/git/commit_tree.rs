//! The tree of another commit, checked out beside the workspace so that its
//! own configuration, graph and keys can be computed.
//!
//! The tree is a detached `git worktree` in
//! `.urepo/local/trees/<seconds>-<random>`, which git ignores and the
//! walk and input hashing skip. Each call gets a folder of its own, so two
//! reconcilers in one checkout never share one, and the folder is removed
//! when the answer is known. A process killed before that leaves its folder;
//! the next call removes every folder older than a day, which no running
//! reconciler holds, and `git worktree prune` drops the registrations whose
//! folders are gone. A leftover never changes an answer: its name is never
//! reused, and nothing reads `.urepo/local` as part of the workspace.
//!
//! A worktree costs one checkout, and it is the only way to load a commit's
//! configuration, run its extensions' `discover` and hash its inputs with
//! the same code as a job did; reading each file with `git show` would need
//! a second implementation of all three.

use std::path::{Path, PathBuf};
use std::time::Duration;

use urepo_sys::{Kind, Sys};

use crate::git::git_error::GitError;
use crate::git::process;
use crate::machine_state;
use crate::model::Commit;

/// How old a tree must be before the next call removes it.
const LEFTOVER: Duration = Duration::from_secs(24 * 60 * 60);

/// A commit's tree, checked out until [`close`](Self::close).
pub(crate) struct CommitTree {
    /// The worktree.
    folder: PathBuf,
    /// The workspace root inside it.
    pub(crate) workspace: PathBuf,
}

impl CommitTree {
    /// Checks out `commit` for the workspace at `root`, after removing the
    /// trees that killed processes left.
    ///
    /// # Errors
    ///
    /// When git fails, such as for a commit a shallow clone lacks.
    pub(crate) async fn open(
        sys: &dyn Sys,
        root: &Path,
        commit: &Commit,
    ) -> Result<Self, GitError> {
        let trees = machine_state::commit_trees(root);
        sweep(sys, root, &trees).await?;
        let prefix = git(sys, root, &["rev-parse", "--show-prefix"]).await?;
        let name = format!("{}-{:016x}", sys.wall().unix_seconds(), sys.random());
        let folder = trees.join(name);
        sys.create_folder(&trees).map_err(refused)?;
        let path = folder.to_string_lossy().into_owned();
        git(
            sys,
            root,
            &["worktree", "add", "--detach", &path, commit.as_str()],
        )
        .await
        .map_err(|error| match error {
            GitError::NotStarted { .. } => error,
            GitError::Failed { reason } => GitError::Failed {
                reason: format!(
                    "cannot check out commit {commit} ({reason}); a clone needs the whole history, with `fetch-depth: 0` in the checkout step"
                ),
            },
        })?;
        Ok(Self {
            workspace: folder.join(prefix.trim()),
            folder,
        })
    }

    /// The tree whose workspace root is `workspace`, for the workspace at
    /// `root`, or `None` when `workspace` is not in a tree of it.
    pub(crate) fn at(root: &Path, workspace: &Path) -> Option<Self> {
        let trees = machine_state::commit_trees(root);
        let name = workspace.strip_prefix(&trees).ok()?.components().next()?;
        Some(Self {
            folder: trees.join(name),
            workspace: workspace.to_path_buf(),
        })
    }

    /// Removes the tree.
    ///
    /// # Errors
    ///
    /// When the folder cannot be removed or git fails.
    pub(crate) async fn close(self, sys: &dyn Sys, root: &Path) -> Result<(), GitError> {
        sys.remove(&self.folder).map_err(refused)?;
        git(sys, root, &["worktree", "prune"]).await?;
        Ok(())
    }
}

/// The commit checked out at `root`.
///
/// # Errors
///
/// When git fails or names something that is not a commit.
pub(crate) async fn head(sys: &dyn Sys, root: &Path) -> Result<Commit, GitError> {
    let text = git(sys, root, &["rev-parse", "HEAD"]).await?;
    text.trim().parse().map_err(|error| GitError::Failed {
        reason: format!(
            "git names the checked-out commit `{}`: {error}",
            text.trim()
        ),
    })
}

/// Removes every tree in `trees` older than [`LEFTOVER`], then the
/// registrations of trees that are gone.
async fn sweep(sys: &dyn Sys, root: &Path, trees: &Path) -> Result<(), GitError> {
    if sys.metadata(trees).map_err(refused)?.is_none() {
        return Ok(());
    }
    let now = sys.wall().unix_seconds();
    let entries = sys.list(trees).map_err(refused)?;
    let mut removed = false;
    for entry in entries.iter().filter(|entry| entry.kind == Kind::Folder) {
        let created = entry
            .name
            .split_once('-')
            .and_then(|(seconds, _)| seconds.parse::<u64>().ok());
        if created.is_some_and(|created| now.saturating_sub(created) >= LEFTOVER.as_secs()) {
            sys.remove(&trees.join(&entry.name)).map_err(refused)?;
            removed = true;
        }
    }
    if removed {
        git(sys, root, &["worktree", "prune"]).await?;
    }
    Ok(())
}

/// Runs git in `folder` and returns its standard output, or its standard
/// error as the reason it failed.
async fn git(sys: &dyn Sys, folder: &Path, arguments: &[&str]) -> Result<String, GitError> {
    let ran = process::run(sys, folder, arguments).await?;
    if !ran.succeeded() {
        return Err(GitError::Failed {
            reason: format!("`git {}` failed: {}", arguments.join(" "), ran.stderr),
        });
    }
    Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
}

/// The error of a tree the world refuses to make or remove.
fn refused(error: urepo_sys::Error) -> GitError {
    GitError::Failed {
        reason: error.to_string(),
    }
}
