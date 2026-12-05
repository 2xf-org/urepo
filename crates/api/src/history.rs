//! The seam between `git/` and the folders that read the commits of `main`.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urepo_sys::BoxFuture;

use crate::commit::Commit;

/// The commits of the repository.
pub trait History: Send + Sync {
    /// The commit that the folder of the repository holds.
    fn checkout<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>>;

    /// The newest commit of `main`.
    fn main<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>>;

    /// The commits of `main` after `since`, or from the first commit when
    /// `since` is `None`, up to and with `until`, oldest first, each with the
    /// files that it changed.
    fn changes<'a>(
        &'a self,
        since: Option<&'a Commit>,
        until: &'a Commit,
    ) -> BoxFuture<'a, Result<Vec<Change>, HistoryError>>;

    /// Whether `commit` is on `main`.
    fn on_main<'a>(&'a self, commit: &'a Commit) -> BoxFuture<'a, Result<bool, HistoryError>>;

    /// The bytes of the file `path`, from the root, at `commit`, or `None`
    /// when the commit has no such file.
    fn read<'a>(
        &'a self,
        commit: &'a Commit,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, HistoryError>>;
}

/// One commit, and the files that it changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// A commit of `main`.
    pub commit: Commit,
    /// The commit before it on `main`, or `None` for the first commit.
    pub parent: Option<Commit>,
    /// The files that it added, changed, or removed, from the root of the
    /// repository.
    pub files: Vec<String>,
}

/// Why the commits cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct HistoryError {
    /// What is wrong, and what corrects it.
    pub message: String,
}
