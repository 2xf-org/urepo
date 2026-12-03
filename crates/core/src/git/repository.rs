//! The repository's history, read by running `git` in the workspace root.
//!
//! Every answer is parsed strictly: a line that is not a commit is an error,
//! never skipped. A commit that the clone lacks, which a shallow clone does
//! for every commit before its depth, is reported with what to do about it.

use std::path::{Path, PathBuf};

use urepo_sys::Sys;

use crate::git::commit_tree::{CommitTree, head};
use crate::git::git_error::GitError;
use crate::git::process::{self, Ran};
use crate::model::{Commit, relative_path};

/// What to do when the clone lacks a commit that a release needs.
const FETCH_ALL: &str = "fetch the whole history, with `fetch-depth: 0` in the checkout step or \
                         `git fetch --unshallow`";

/// The git repository that holds a workspace, as releases read its history.
/// [`History`](crate::release::History) is its seam, which the release simulation
/// replaces.
pub struct Repository {
    root: PathBuf,
}

impl Repository {
    /// The repository that holds the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// The address of the remote `origin`, which names the repository on a
    /// laptop that has no `GITHUB_REPOSITORY`.
    ///
    /// # Errors
    ///
    /// When git cannot run, or the repository has no remote `origin`.
    pub async fn origin(&self, sys: &dyn Sys) -> Result<String, GitError> {
        let ran = self.run(sys, &["remote", "get-url", "origin"]).await?;
        if !ran.succeeded() {
            return Err(failed(
                "`git remote get-url origin`",
                &ran.stderr,
                "the repository has no remote named origin",
            ));
        }
        Ok(ran.text()?.trim().to_owned())
    }

    /// The commits after `from` up to and including `to`, newest first, that
    /// change a file under one of `paths`, as
    /// [`History::commits`](crate::release::History::commits) says.
    ///
    /// # Errors
    ///
    /// When git cannot run, the clone lacks a commit, or git prints a line
    /// that is not a commit.
    pub async fn commits(
        &self,
        sys: &dyn Sys,
        from: Option<&Commit>,
        to: &Commit,
        paths: &[PathBuf],
    ) -> Result<Vec<Commit>, GitError> {
        let range = from.map_or_else(|| to.to_string(), |from| format!("{from}..{to}"));
        let mut arguments = vec!["log", "--format=%H", &range];
        let folders: Vec<String> = paths
            .iter()
            .map(|path| relative_path::slashed(path))
            .collect();
        let whole_repository = folders.iter().any(String::is_empty);
        if !whole_repository && !folders.is_empty() {
            arguments.push("--");
            arguments.extend(folders.iter().map(String::as_str));
        }
        let ran = self.run(sys, &arguments).await?;
        if !ran.succeeded() {
            return Err(failed(
                &format!("`git log {range}`"),
                &ran.stderr,
                "git could not list the commits",
            ));
        }
        ran.text()?.lines().map(commit_of).collect()
    }

    /// Whether `commit` is `branch`'s head or one of its ancestors, the
    /// branch read from `origin` first.
    ///
    /// # Errors
    ///
    /// When git cannot run, or the clone has no such branch or lacks the
    /// commit.
    pub async fn is_ancestor(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        branch: &str,
    ) -> Result<bool, GitError> {
        let remote = format!("refs/remotes/origin/{branch}");
        let local = format!("refs/heads/{branch}");
        let mut tip = None;
        for candidate in [&remote, &local] {
            if let Some(found) = self.resolve(sys, candidate).await? {
                tip = Some(found);
                break;
            }
        }
        let Some(tip) = tip else {
            return Err(GitError::Failed {
                reason: format!(
                    "the clone has no branch {branch}, neither local nor origin/{branch}; \
                     {FETCH_ALL}"
                ),
            });
        };
        let ran = self
            .run(
                sys,
                &["merge-base", "--is-ancestor", commit.as_str(), tip.as_str()],
            )
            .await?;
        match ran.status {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed(
                &format!("`git merge-base --is-ancestor {commit} {branch}`"),
                &ran.stderr,
                "git could not compare the commits",
            )),
        }
    }

    /// Every file of the tree of `commit` under one of `folders`, sorted, as
    /// [`History::files`](crate::release::History::files) says.
    ///
    /// # Errors
    ///
    /// When git cannot run or the clone lacks the commit.
    pub async fn files(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        folders: &[PathBuf],
    ) -> Result<Vec<PathBuf>, GitError> {
        let mut arguments = vec!["ls-tree", "-r", "-z", "--name-only", commit.as_str()];
        let folders: Vec<String> = folders
            .iter()
            .map(|path| relative_path::slashed(path))
            .collect();
        let whole_repository = folders.iter().any(String::is_empty);
        if !whole_repository && !folders.is_empty() {
            arguments.push("--");
            arguments.extend(folders.iter().map(String::as_str));
        }
        let ran = self.run(sys, &arguments).await?;
        if !ran.succeeded() {
            return Err(failed(
                &format!("`git ls-tree {commit}`"),
                &ran.stderr,
                "git could not list the files",
            ));
        }
        let mut files: Vec<PathBuf> = ran
            .text()?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect();
        files.sort();
        Ok(files)
    }

    /// The text of the file at `path` as it is at `commit`, or `None` when
    /// the commit has no such file.
    ///
    /// # Errors
    ///
    /// When git cannot run or the clone lacks the commit.
    pub async fn file(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        path: &Path,
    ) -> Result<Option<String>, GitError> {
        let object = format!("{commit}:./{}", relative_path::slashed(path));
        let ran = self.run(sys, &["show", &object]).await?;
        if ran.succeeded() {
            return Ok(Some(ran.text()?.to_owned()));
        }
        let absent = ["does not exist in", "exists on disk, but not in"];
        if absent.iter().any(|phrase| ran.stderr.contains(phrase)) {
            return Ok(None);
        }
        Err(failed(
            &format!("`git show {object}`"),
            &ran.stderr,
            "git could not read the file",
        ))
    }

    /// The workspace root in a tree of `commit` checked out beside the
    /// workspace, or `None` when the workspace is checked out at `commit`.
    ///
    /// # Errors
    ///
    /// When git fails, such as for a commit a shallow clone lacks.
    pub async fn checkout(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
    ) -> Result<Option<PathBuf>, GitError> {
        if head(sys, &self.root)
            .await?
            .as_str()
            .starts_with(commit.as_str())
        {
            return Ok(None);
        }
        let tree = CommitTree::open(sys, &self.root, commit).await?;
        Ok(Some(tree.workspace))
    }

    /// Removes the tree whose workspace root [`checkout`](Self::checkout)
    /// returned as `root`.
    ///
    /// # Errors
    ///
    /// When `root` is not in such a tree, the folder cannot be removed, or
    /// git fails.
    pub async fn close(&self, sys: &dyn Sys, root: &Path) -> Result<(), GitError> {
        let tree = CommitTree::at(&self.root, root).ok_or_else(|| GitError::Failed {
            reason: format!("{} is not a checked-out tree", root.display()),
        })?;
        tree.close(sys, &self.root).await
    }

    /// The commit that `revision` names.
    async fn resolve(&self, sys: &dyn Sys, revision: &str) -> Result<Option<Commit>, GitError> {
        let peeled = format!("{revision}^{{commit}}");
        let ran = self
            .run(sys, &["rev-parse", "--verify", "--quiet", &peeled])
            .await?;
        match ran.status {
            Some(0) => commit_of(ran.text()?.trim()).map(Some),
            Some(1) => Ok(None),
            _ => Err(failed(
                "`git rev-parse`",
                &ran.stderr,
                "git could not read the revision",
            )),
        }
    }

    /// Runs git in the workspace root, every path argument taken literally.
    async fn run(&self, sys: &dyn Sys, arguments: &[&str]) -> Result<Ran, GitError> {
        let mut command_line = vec!["--literal-pathspecs"];
        command_line.extend(arguments);
        process::run(sys, &self.root, &command_line).await
    }
}

fn commit_of(line: &str) -> Result<Commit, GitError> {
    let valid = matches!(line.len(), 40 | 64);
    line.parse::<Commit>()
        .ok()
        .filter(|_| valid)
        .ok_or_else(|| GitError::Failed {
            reason: format!("git printed `{line}` where a commit was expected"),
        })
}

/// An error for a git command that exited with failure. A commit or branch
/// the clone lacks says how to fetch it.
fn failed(command: &str, errors: &str, otherwise: &str) -> GitError {
    let lower = errors.to_lowercase();
    let missing = [
        "bad object",
        "unknown revision",
        "bad revision",
        "invalid revision range",
        "not a valid object name",
        "not a valid commit name",
    ];
    let reason = if missing.iter().any(|phrase| lower.contains(phrase)) {
        format!("{command} found a commit that the clone lacks ({errors}); {FETCH_ALL}")
    } else if errors.is_empty() {
        format!("{command} failed: {otherwise}")
    } else {
        format!("{command} failed: {errors}")
    };
    GitError::Failed { reason }
}
