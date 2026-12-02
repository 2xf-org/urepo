//! Git, which the core runs in this folder alone: the files it tracks, the
//! commit checked out, another commit's tree checked out beside the
//! workspace, and the repository's history.
//!
//! Every git process gets the caller's few variables git needs to find its
//! configuration, `LC_ALL=C` and `GIT_TERMINAL_PROMPT=0`, and nothing else.

mod commit_tree;
mod git_error;
mod process;
mod repository;
mod tracked;

// The types the views and the requests carry.
pub use repository::Repository;

// Exported for the suite, which tests these below the commands.
pub use git_error::GitError;
pub use tracked::Tracked;

pub(crate) use commit_tree::{CommitTree, head};
