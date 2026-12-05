//! The check side of the Forge extension point: what runs the checks, and
//! the marks that the check of a commit on `main` leaves.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys};

use crate::{Commit, Config, ExtensionError, Project};

/// The check side of a forge, such as `urepo-forge-github`: `checks` and
/// `marks`. The forge keeps task results between runs in the workflows that
/// `checks` writes.
pub trait ForgeChecks: Send + Sync {
    /// `checks`: the files that run the checks on the forge, and the deploys
    /// that follow them, for `config` and its `projects`. The check has one
    /// job for each workspace that has work, so the projects come with their
    /// workspaces.
    ///
    /// # Errors
    ///
    /// When the file cannot be written as workflows of the forge.
    fn checks(
        &self,
        sys: &dyn Sys,
        config: &Config,
        projects: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError>;

    /// The marks that the check of `commit` on `main` left, or `None` when
    /// no check of it on `main` left marks.
    fn marks<'a>(
        &'a self,
        sys: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>>;
}

/// A file that a forge reads, such as a workflow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeFile {
    /// The path, from the root of the repository.
    pub path: String,
    /// The whole text of the file.
    pub text: String,
}

/// What the check of one commit on `main` says of each project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// The mark of each project, by name.
    pub projects: BTreeMap<String, Mark>,
}

/// Whether the checks of a project passed at a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// Every check task of the project passed.
    Passed,
    /// A check task of the project failed, or did not run.
    Failed,
}
