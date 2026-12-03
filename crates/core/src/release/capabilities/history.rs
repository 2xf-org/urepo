//! The repository's history, as releases read it.

use std::path::{Path, PathBuf};

use urepo_sys::Sys;

use crate::git::Repository;
use crate::model::Commit;
use crate::release::capabilities::github::Answer;
use crate::release::release_error::ReleaseError;

/// The history of the repository, which [`Repository`] reads with git and
/// the release simulation fakes. A method that fails returns
/// [`ReleaseError::History`], or [`ReleaseError::Checkout`] for a checkout,
/// or [`ReleaseError::Setup`] when git cannot be started.
pub trait History: Send + Sync {
    /// The commits after `from` up to and including `to`, newest first, that
    /// change a file under one of `paths` (relative to the workspace root;
    /// the empty path is the whole repository). With `from` `None`, every
    /// such commit up to `to`. A commit of `from` that is not an ancestor of
    /// `to` excludes only what the two share, as `git log from..to` does.
    fn commits<'call>(
        &'call self,
        sys: &'call dyn Sys,
        from: Option<&'call Commit>,
        to: &'call Commit,
        paths: &'call [PathBuf],
    ) -> Answer<'call, Vec<Commit>>;

    /// Whether `commit` is `branch`'s head or one of its ancestors.
    fn is_ancestor<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        branch: &'call str,
    ) -> Answer<'call, bool>;

    /// Every file of the tree of `commit` under one of `folders` (relative to
    /// the workspace root; the empty path is the whole repository), as paths
    /// relative to the workspace root, sorted. A contract hash lists the
    /// files its globs can match with it.
    fn files<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        folders: &'call [PathBuf],
    ) -> Answer<'call, Vec<PathBuf>>;

    /// The text of the file at `path`, relative to the workspace root, as it
    /// is at `commit`, or `None` when the commit has no such file.
    fn file<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        path: &'call Path,
    ) -> Answer<'call, Option<String>>;

    /// A folder that holds the tree of `commit`, with the workspace root at
    /// the place it has in the repository, for a release's `plan` and
    /// `apply` to run in: `None` when the workspace is checked out at
    /// `commit`, so they run in the workspace itself. The folder stays until
    /// [`close`](Self::close).
    fn checkout<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
    ) -> Answer<'call, Option<PathBuf>>;

    /// Removes the folder of a tree, the workspace root that
    /// [`checkout`](Self::checkout) returned.
    fn close<'call>(&'call self, sys: &'call dyn Sys, root: &'call Path) -> Answer<'call, ()>;
}

impl History for Repository {
    fn commits<'call>(
        &'call self,
        sys: &'call dyn Sys,
        from: Option<&'call Commit>,
        to: &'call Commit,
        paths: &'call [PathBuf],
    ) -> Answer<'call, Vec<Commit>> {
        Box::pin(async move {
            Repository::commits(self, sys, from, to, paths)
                .await
                .map_err(ReleaseError::from_git_history)
        })
    }

    fn is_ancestor<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        branch: &'call str,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            Repository::is_ancestor(self, sys, commit, branch)
                .await
                .map_err(ReleaseError::from_git_history)
        })
    }

    fn files<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        folders: &'call [PathBuf],
    ) -> Answer<'call, Vec<PathBuf>> {
        Box::pin(async move {
            Repository::files(self, sys, commit, folders)
                .await
                .map_err(ReleaseError::from_git_history)
        })
    }

    fn file<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        path: &'call Path,
    ) -> Answer<'call, Option<String>> {
        Box::pin(async move {
            Repository::file(self, sys, commit, path)
                .await
                .map_err(ReleaseError::from_git_history)
        })
    }

    fn checkout<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
    ) -> Answer<'call, Option<PathBuf>> {
        Box::pin(async move {
            Repository::checkout(self, sys, commit)
                .await
                .map_err(ReleaseError::from_git_checkout)
        })
    }

    fn close<'call>(&'call self, sys: &'call dyn Sys, root: &'call Path) -> Answer<'call, ()> {
        Box::pin(async move {
            Repository::close(self, sys, root)
                .await
                .map_err(ReleaseError::from_git_checkout)
        })
    }
}
