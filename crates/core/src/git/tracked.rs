//! Which files git tracks, so that outputs never include one.

use std::collections::BTreeSet;
use std::path::Path;

use urepo_sys::Sys;

use crate::git::git_error::GitError;
use crate::git::process;

/// The files git tracks in a project folder, relative to it and written
/// with `/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracked {
    paths: BTreeSet<String>,
}

impl Tracked {
    /// The files `paths`, as a caller that already knows them gives them.
    pub fn from_paths(paths: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            paths: paths.into_iter().map(Into::into).collect(),
        }
    }

    /// Asks `git ls-files -z` in `folder`. A folder outside any git
    /// repository tracks nothing.
    ///
    /// # Errors
    ///
    /// [`GitError::NotStarted`] when git cannot be started, and
    /// [`GitError::Failed`] when it fails for another reason.
    pub async fn ask_git(sys: &dyn Sys, folder: &Path) -> Result<Self, GitError> {
        let ran = process::run(sys, folder, &["ls-files", "-z"]).await?;
        if !ran.succeeded() {
            if ran.stderr.contains("not a git repository") {
                return Ok(Self::default());
            }
            return Err(GitError::Failed { reason: ran.stderr });
        }
        let paths = ran
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned());
        Ok(Self::from_paths(paths))
    }

    /// Whether git tracks the file at `path`, relative to the project folder.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.paths.contains(path)
    }
}
