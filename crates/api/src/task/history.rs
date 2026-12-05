//! The seam between `git/` and the folders that read the commits of `main`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urepo_sys::BoxFuture;

use crate::Commit;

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

    /// The files of the checkout at this moment, from the root, with `/`
    /// between names: the files that git tracks, and the new files that it
    /// does not ignore. A submodule, or a repository inside this one, is
    /// its folder.
    fn files<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, HistoryError>> {
        Box::pin(async {
            Err(HistoryError {
                message: "the files of this checkout cannot be listed\n  fix: run urepo in a git repository".to_owned(),
            })
        })
    }

    /// Writes the files of `commit` in `folder`, a new folder, as a clone
    /// of its own that shares the commits of this repository, and returns
    /// the root of the repository in it. The folder of the repository does
    /// not change. The caller removes `folder`.
    fn tree<'a>(
        &'a self,
        _commit: &'a Commit,
        _folder: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, HistoryError>> {
        Box::pin(async {
            Err(HistoryError {
                message: "the files of another commit cannot be written here\n  fix: run urepo in a git repository".to_owned(),
            })
        })
    }

    /// The whole commits of the repository whose id starts with `digits`:
    /// none, one, or more when the digits are too few to tell.
    fn commits<'a>(&'a self, _digits: &'a str) -> BoxFuture<'a, Result<Vec<Commit>, HistoryError>> {
        Box::pin(async {
            Err(HistoryError {
                message: "the commits of this history cannot be listed\n  fix: run urepo in a git repository".to_owned(),
            })
        })
    }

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
